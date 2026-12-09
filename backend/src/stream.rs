//! Binary WebSocket telemetry streaming with per-client rate negotiation
//! (`10 / 30 / 60 Hz`), `FullSnapshot`-first synchronization, and bounded
//! drop-oldest queues (`OPS-STREAM`, `OPS-QUEUE`).

use crate::{
    engine::{
        unix_ms,
        wire::{encode_frame, FrameMeta, FrameType},
        Engine,
    },
    lease::LeaseManager,
};
use axum::extract::ws::{Message, WebSocket};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{
    sync::{watch, Notify},
    time::{interval, MissedTickBehavior},
};

pub const DEFAULT_HZ: u16 = 30;
pub const DEFAULT_QUEUE_CAP: usize = 16;
pub const MIN_QUEUE_CAP: usize = 2;
pub const MAX_QUEUE_CAP: usize = 256;

pub fn is_valid_hz(hz: u16) -> bool {
    matches!(hz, 10 | 30 | 60)
}

pub fn period_for_hz(hz: u16) -> Duration {
    match hz {
        10 => Duration::from_millis(100),
        60 => Duration::from_micros(16_667),
        _ => Duration::from_micros(33_333),
    }
}

pub fn validate_queue_cap(cap: Option<usize>) -> Result<usize, String> {
    let default_cap = std::env::var("PLC_TESTER_WS_QUEUE_CAP")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| (MIN_QUEUE_CAP..=MAX_QUEUE_CAP).contains(v))
        .unwrap_or(DEFAULT_QUEUE_CAP);
    let cap = cap.unwrap_or(default_cap);
    if !(MIN_QUEUE_CAP..=MAX_QUEUE_CAP).contains(&cap) {
        return Err(format!(
            "송신 큐 상한(queue_cap)은 {MIN_QUEUE_CAP}~{MAX_QUEUE_CAP} 범위여야 합니다."
        ));
    }
    Ok(cap)
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct QueueMetrics {
    pub capacity: u32,
    pub depth: u32,
    pub peak: u32,
    pub dropped: u64,
}

struct QueueInner {
    capacity: usize,
    items: VecDeque<Vec<u8>>,
    peak: u32,
    dropped: u64,
    needs_full_snapshot: bool,
    closed: bool,
}

/// Bounded drop-oldest telemetry queue for one WebSocket consumer.
#[derive(Clone)]
pub struct BoundedFrameQueue {
    inner: Arc<Mutex<QueueInner>>,
    notify: Arc<Notify>,
}

impl BoundedFrameQueue {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(QueueInner {
                capacity: cap,
                items: VecDeque::with_capacity(cap),
                peak: 0,
                dropped: 0,
                needs_full_snapshot: false,
                closed: false,
            })),
            notify: Arc::new(Notify::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, QueueInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Push a newly encoded frame. If full, evict the oldest telemetry sample
    /// and flag a `FullSnapshot` resync so no consumer drifts on dropped deltas.
    pub fn push(&self, frame: Vec<u8>) -> QueueMetrics {
        let metrics = {
            let mut q = self.lock();
            if q.closed {
                return QueueMetrics {
                    capacity: u32::try_from(q.capacity).unwrap_or(u32::MAX),
                    depth: u32::try_from(q.items.len()).unwrap_or(u32::MAX),
                    peak: q.peak,
                    dropped: q.dropped,
                };
            }
            if q.items.len() >= q.capacity {
                let _ = q.items.pop_front();
                q.dropped = q.dropped.saturating_add(1);
                q.needs_full_snapshot = true;
            }
            q.items.push_back(frame);
            let depth = u32::try_from(q.items.len()).unwrap_or(u32::MAX);
            if depth > q.peak {
                q.peak = depth;
            }
            QueueMetrics {
                capacity: u32::try_from(q.capacity).unwrap_or(u32::MAX),
                depth,
                peak: q.peak,
                dropped: q.dropped,
            }
        };
        self.notify.notify_one();
        metrics
    }

    pub fn metrics(&self) -> QueueMetrics {
        let q = self.lock();
        QueueMetrics {
            capacity: u32::try_from(q.capacity).unwrap_or(u32::MAX),
            depth: u32::try_from(q.items.len()).unwrap_or(u32::MAX),
            peak: q.peak,
            dropped: q.dropped,
        }
    }

    pub fn take_needs_full_snapshot(&self) -> bool {
        let mut q = self.lock();
        let flag = q.needs_full_snapshot;
        q.needs_full_snapshot = false;
        flag
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.notify.notify_waiters();
    }

    pub async fn pop(&self) -> Option<Vec<u8>> {
        loop {
            let notified = self.notify.notified();
            {
                let mut q = self.lock();
                if let Some(frame) = q.items.pop_front() {
                    return Some(frame);
                }
                if q.closed {
                    return None;
                }
            }
            notified.await;
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClientStreamStats {
    pub session_id: u64,
    pub client_id: String,
    pub negotiated_hz: u16,
    pub frames_sent: u64,
    pub queue: QueueMetrics,
}

#[derive(Debug, Clone, Serialize)]
pub struct StreamHubStats {
    pub active_clients: usize,
    pub total_connections: u64,
    pub total_frames_dropped: u64,
    pub clients: Vec<ClientStreamStats>,
}

struct ClientHandle {
    client_id: String,
    hz: Arc<AtomicU16>,
    frames_sent: Arc<AtomicU64>,
    queue: BoundedFrameQueue,
}

struct HubInner {
    next_id: u64,
    total_connections: u64,
    retired_dropped: u64,
    clients: BTreeMap<u64, ClientHandle>,
}

impl Default for HubInner {
    fn default() -> Self {
        Self {
            next_id: 1,
            total_connections: 0,
            retired_dropped: 0,
            clients: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct StreamHub(Arc<Mutex<HubInner>>);

impl StreamHub {
    fn lock(&self) -> MutexGuard<'_, HubInner> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn register(
        &self,
        client_id: String,
        hz: Arc<AtomicU16>,
        frames_sent: Arc<AtomicU64>,
        queue: BoundedFrameQueue,
    ) -> u64 {
        let mut inner = self.lock();
        let id = inner.next_id;
        inner.next_id = inner.next_id.saturating_add(1);
        inner.total_connections = inner.total_connections.saturating_add(1);
        inner.clients.insert(
            id,
            ClientHandle {
                client_id,
                hz,
                frames_sent,
                queue,
            },
        );
        id
    }

    fn unregister(&self, id: u64) {
        let mut inner = self.lock();
        if let Some(handle) = inner.clients.remove(&id) {
            inner.retired_dropped = inner
                .retired_dropped
                .saturating_add(handle.queue.metrics().dropped);
        }
    }

    pub fn stats(&self) -> StreamHubStats {
        let inner = self.lock();
        let mut active_dropped = 0u64;
        let clients: Vec<ClientStreamStats> = inner
            .clients
            .iter()
            .map(|(&session_id, h)| {
                let queue = h.queue.metrics();
                active_dropped = active_dropped.saturating_add(queue.dropped);
                ClientStreamStats {
                    session_id,
                    client_id: h.client_id.clone(),
                    negotiated_hz: h.hz.load(Ordering::Relaxed),
                    frames_sent: h.frames_sent.load(Ordering::Relaxed),
                    queue,
                }
            })
            .collect();
        StreamHubStats {
            active_clients: clients.len(),
            total_connections: inner.total_connections,
            total_frames_dropped: inner.retired_dropped.saturating_add(active_dropped),
            clients,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientCommand {
    SetHz { hz: u16 },
    RequestSnapshot,
}

struct SessionGuard {
    hub: StreamHub,
    session_id: u64,
    queue: BoundedFrameQueue,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.queue.close();
        self.hub.unregister(self.session_id);
    }
}

/// Drive a single WebSocket streaming session with independent producer and writer tasks.
pub async fn serve_ws(
    mut socket: WebSocket,
    engine: Engine,
    lease: LeaseManager,
    hub: StreamHub,
    initial_hz: u16,
    queue_cap: usize,
    client_id: String,
) {
    let queue = BoundedFrameQueue::new(queue_cap);
    let hz_atomic = Arc::new(AtomicU16::new(initial_hz));
    let frames_sent = Arc::new(AtomicU64::new(0));
    let force_full = Arc::new(AtomicBool::new(true));
    let (hz_tx, mut hz_rx) = watch::channel(initial_hz);

    let session_id = hub.register(
        client_id.clone(),
        hz_atomic.clone(),
        frames_sent.clone(),
        queue.clone(),
    );
    let _guard = SessionGuard {
        hub,
        session_id,
        queue: queue.clone(),
    };

    let mut shutdown_prod = engine.subscribe_shutdown();
    let mut shutdown_sock = engine.subscribe_shutdown();
    let prod_queue = queue.clone();
    let prod_force_full = force_full.clone();
    let prod_hz = hz_atomic.clone();

    // Producer task: samples central engine state at this client's negotiated Hz,
    // independent of PLC poll intervals and unaffected by slow socket writes.
    let producer = tokio::spawn(async move {
        let mut current_hz = initial_hz;
        let mut ticker = interval(period_for_hz(current_hz));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

        let mut seq = 0u64;
        let mut last_sent: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();

        loop {
            tokio::select! {
                biased;
                _ = shutdown_prod.changed() => {
                    if *shutdown_prod.borrow() {
                        break;
                    }
                }
                changed = hz_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let next_hz = *hz_rx.borrow_and_update();
                    if next_hz != current_hz && is_valid_hz(next_hz) {
                        current_hz = next_hz;
                        prod_hz.store(current_hz, Ordering::Relaxed);
                        ticker = interval(period_for_hz(current_hz));
                        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
                    }
                }
                _ = ticker.tick() => {
                    let state = engine.wire_state().await;
                    let send_full = prod_force_full.swap(false, Ordering::AcqRel)
                        || prod_queue.take_needs_full_snapshot()
                        || seq == 0;

                    let (frame_type, records): (FrameType, Vec<Arc<[u8]>>) = if send_full {
                        let recs = state.values().cloned().collect();
                        last_sent = state;
                        (FrameType::FullSnapshot, recs)
                    } else {
                        let mut changed = Vec::new();
                        for (id, rec) in &state {
                            let same = last_sent
                                .get(id)
                                .is_some_and(|prev| Arc::ptr_eq(prev, rec));
                            if !same {
                                changed.push(rec.clone());
                            }
                        }
                        last_sent = state;
                        (FrameType::Delta, changed)
                    };

                    seq = seq.saturating_add(1);
                    let qm = prod_queue.metrics();
                    let meta = FrameMeta {
                        frame_type,
                        lease_active: lease.is_active(),
                        negotiated_hz: current_hz,
                        seq,
                        server_ts_ms: unix_ms(),
                        queue_capacity: qm.capacity,
                        queue_peak: qm.peak,
                        queue_dropped: qm.dropped,
                    };
                    let bytes = encode_frame(meta, &records);
                    let _ = prod_queue.push(bytes);
                }
            }
        }
        prod_queue.close();
    });

    // Writer + control receiver loop on the WebSocket.
    loop {
        tokio::select! {
            biased;
            _ = shutdown_sock.changed() => {
                if *shutdown_sock.borrow() {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(cmd) = serde_json::from_str::<ClientCommand>(text.as_str()) {
                            match cmd {
                                ClientCommand::SetHz { hz } if is_valid_hz(hz) => {
                                    let _ = hz_tx.send(hz);
                                }
                                ClientCommand::RequestSnapshot => {
                                    force_full.store(true, Ordering::Release);
                                }
                                ClientCommand::SetHz { .. } => {}
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            next = queue.pop() => {
                let Some(frame) = next else {
                    break;
                };
                let send_res = tokio::select! {
                    biased;
                    _ = shutdown_sock.changed() => break,
                    res = socket.send(Message::binary(frame)) => res,
                };
                if send_res.is_err() {
                    break;
                }
                frames_sent.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    queue.close();
    producer.abort();
    let _ = producer.await;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn bounded_queue_drops_oldest_and_flags_full_snapshot_resync() {
        let q = BoundedFrameQueue::new(3);
        for i in 1u8..=6 {
            let m = q.push(vec![i]);
            assert!(m.peak <= 3);
        }
        let metrics = q.metrics();
        assert_eq!(metrics.capacity, 3);
        assert_eq!(metrics.depth, 3);
        assert_eq!(metrics.peak, 3);
        assert_eq!(metrics.dropped, 3);
        assert!(q.take_needs_full_snapshot());
        assert!(!q.take_needs_full_snapshot());

        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let drained = rt.block_on(async {
            vec![
                q.pop().await.unwrap(),
                q.pop().await.unwrap(),
                q.pop().await.unwrap(),
            ]
        });
        assert_eq!(drained, vec![vec![4], vec![5], vec![6]]);
    }
}
