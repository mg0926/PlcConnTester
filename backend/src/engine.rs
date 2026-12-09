//! A registry of independent, single-owner polling sessions. Workers never
//! acquire the registry lock; an unresponsive device cannot hold up its peers.
pub(crate) mod wire;

use crate::{
    config::PlcTestConfig,
    plc::{Driver, PlcReadResult},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{watch, Mutex as AsyncMutex},
    task::JoinHandle,
    time::{sleep_until, Instant},
};

const LOG_LIMIT: usize = 64;
const RETRY_MS: [u64; 3] = [500, 1000, 3000];

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Starting,
    Polling,
    Backoff,
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Quality {
    Init,
    Good,
    DisconnectedStale,
    DeviceError,
    Stopped,
}

#[derive(Clone, Serialize)]
pub(crate) struct Event {
    pub(crate) at_ms: u64,
    pub(crate) request_id: u64,
    pub(crate) message: String,
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) protocol: String,
    pub(crate) running: bool,
    pub(crate) phase: Phase,
    pub(crate) quality: Quality,
    pub(crate) revision: u64,
    pub(crate) poll_interval_ms: u64,
    pub(crate) request_id: u64,
    pub(crate) in_flight: bool,
    pub(crate) successes: u64,
    pub(crate) failures: u64,
    pub(crate) backoff_ms: u64,
    pub(crate) last: Option<PlcReadResult>,
    pub(crate) last_values: Vec<u16>,
    pub(crate) last_success_ms: Option<u64>,
    pub(crate) logs: VecDeque<Event>,
    pub(crate) logs_dropped: u64,
}

pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

impl Snapshot {
    fn new(id: String, cfg: &PlcTestConfig) -> Self {
        let mut state = Self {
            id,
            name: cfg.name.clone(),
            protocol: cfg.protocol.clone(),
            running: true,
            phase: Phase::Starting,
            quality: Quality::Init,
            revision: 1,
            poll_interval_ms: cfg.poll_interval_ms,
            request_id: 0,
            in_flight: false,
            successes: 0,
            failures: 0,
            backoff_ms: 0,
            last: None,
            last_values: vec![],
            last_success_ms: None,
            logs: VecDeque::with_capacity(LOG_LIMIT),
            logs_dropped: 0,
        };
        state.log(unix_ms(), "통신 시작".into());
        state
    }

    fn log(&mut self, at_ms: u64, message: String) {
        if self.logs.len() == LOG_LIMIT {
            self.logs.pop_front();
            self.logs_dropped += 1;
        }
        self.logs.push_back(Event {
            at_ms,
            request_id: self.request_id,
            message,
        });
    }

    fn finish_read(&mut self, result: PlcReadResult, retry_ms: u64) {
        let now = unix_ms();
        self.revision = self.revision.saturating_add(1);
        self.in_flight = false;
        self.backoff_ms = retry_ms;
        self.phase = if retry_ms == 0 {
            Phase::Polling
        } else {
            Phase::Backoff
        };
        self.quality = if result.read_succeeded {
            Quality::Good
        } else if result.protocol_responded {
            Quality::DeviceError
        } else {
            Quality::DisconnectedStale
        };
        let message = if result.read_succeeded {
            self.successes += 1;
            self.last_values.clone_from(&result.values);
            self.last_success_ms = Some(now);
            format!(
                "블록 읽기 성공 · {}개 · {}ms",
                result.values.len(),
                result.elapsed_ms
            )
        } else {
            self.failures += 1;
            let reason = result.error.as_deref().unwrap_or("읽기 실패");
            let retry = if retry_ms != 0 {
                format!(" · {retry_ms}ms 후 재접속")
            } else {
                String::new()
            };
            format!("{reason} · {}ms{retry}", result.elapsed_ms)
        };
        // Retain the three independent verdicts for older attempts too, not
        // only in the latest snapshot. Never label an internal session TCP.
        let transport = if self.protocol == "Seeded simulator" {
            "가상 연결"
        } else {
            "TCP"
        };
        self.log(
            now,
            format!(
                "{transport} {} / 프로토콜 {} / 읽기 {} · {message}",
                if result.connected {
                    "성립"
                } else {
                    "미성립"
                },
                if result.protocol_responded {
                    "응답"
                } else {
                    "미응답"
                },
                if result.read_succeeded {
                    "성공"
                } else {
                    "실패"
                },
            ),
        );
        self.last = Some(result);
    }
}

type View = Arc<Mutex<Snapshot>>;
fn lock(view: &View) -> MutexGuard<'_, Snapshot> {
    view.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// Captured before spawn, so even cancellation before the first poll records a stop.
struct Lifetime(View);
impl Drop for Lifetime {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.revision = state.revision.saturating_add(1);
        state.running = false;
        state.in_flight = false;
        state.phase = Phase::Stopped;
        state.quality = Quality::Stopped;
        state.backoff_ms = 0;
        state.log(unix_ms(), "통신 중지".into());
    }
}

async fn run(life: Lifetime, cfg: Arc<PlcTestConfig>, mut driver: Driver) {
    let period = Duration::from_millis(cfg.poll_interval_ms);
    let mut retries = 0usize;
    loop {
        let started = Instant::now();
        {
            let mut state = lock(&life.0);
            state.revision = state.revision.saturating_add(1);
            state.request_id += 1;
            state.in_flight = true;
        }
        let result = driver.read(&cfg).await;
        // A PLC exception is a valid reply, not a transport outage. A bad or
        // missing reply retires the stream inside the driver before we retry.
        let retry = if !result.protocol_responded {
            let delay = RETRY_MS[retries];
            retries = (retries + 1).min(RETRY_MS.len() - 1);
            delay
        } else {
            retries = 0;
            0
        };
        lock(&life.0).finish_read(result, retry);
        let now = Instant::now();
        let next = if retry > 0 {
            now + Duration::from_millis(retry)
        } else if started + period <= now {
            now + period // Skip missed ticks; never accumulate a backlog of reads.
        } else {
            started + period
        };
        sleep_until(next).await;
    }
}

struct Slot {
    cfg: Arc<PlcTestConfig>,
    view: View,
    encoded: Cache,
    task: JoinHandle<()>,
}

// Each request has exactly two transitions (begin / complete), then possibly stop.
// Reset replaces the entire slot and cache, even when reusing the device ID.
type Stamp = (u64, bool, Phase);
type Cache = Arc<Mutex<Option<(Stamp, Arc<[u8]>)>>>;

impl Slot {
    fn spawn(id: String, cfg: Arc<PlcTestConfig>, driver: Driver) -> (Self, Snapshot) {
        let initial = Snapshot::new(id, &cfg);
        let view = Arc::new(Mutex::new(initial.clone()));
        let task = tokio::spawn(run(Lifetime(view.clone()), cfg.clone(), driver));
        (Self { cfg, view, encoded: Cache::default(), task }, initial)
    }

    async fn halt(&mut self) {
        if !self.task.is_finished() {
            self.task.abort();
            let _ = (&mut self.task).await;
        }
    }
}

#[derive(Default)]
struct Registry {
    slots: BTreeMap<String, Slot>,
    closing: bool,
}

#[derive(Clone)]
pub struct Engine(Arc<AsyncMutex<Registry>>, watch::Sender<bool>);

impl Default for Engine {
    fn default() -> Self {
        Self(Default::default(), watch::channel(false).0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("장비 ID는 영문, 숫자, '-', '_'로 이루어진 1~64자여야 합니다.")]
    InvalidId,
    #[error("{0}")]
    Unsupported(String),
    #[error("같은 ID의 다른 설정이 운전 중입니다. 먼저 중지하세요.")]
    Conflict,
    #[error("등록되지 않은 장비 ID입니다.")]
    Unknown,
    #[error("서비스 종료 중입니다.")]
    Closing,
}

impl Engine {
    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.1.subscribe()
    }

    /// WS clients share immutable device records. Neither a slow socket nor
    /// record encoding holds a lock needed to complete a PLC request.
    pub async fn wire_state(&self) -> BTreeMap<String, Arc<[u8]>> {
        let slots: Vec<_> = self.0.lock().await.slots.iter()
            .map(|(id, s)| (id.clone(), s.view.clone(), s.encoded.clone()))
            .collect();
        slots.into_iter().map(|(id, view, cache)| {
            let mut cached = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let snapshot = lock(&view);
            let stamp = (snapshot.request_id, snapshot.in_flight, snapshot.phase);
            if let Some((old, bytes)) = cached.as_ref() {
                if *old == stamp { return (id, bytes.clone()); }
            }
            let data = snapshot.clone();
            drop(snapshot);
            let bytes: Arc<[u8]> = wire::record(&data).into();
            *cached = Some((stamp, bytes.clone()));
            (id, bytes)
        }).collect()
    }

    pub async fn list(&self) -> Vec<Snapshot> {
        let views: Vec<_> = self
            .0
            .lock()
            .await
            .slots
            .values()
            .map(|s| s.view.clone())
            .collect();
        views.iter().map(|v| lock(v).clone()).collect()
    }

    pub async fn start(&self, id: String, cfg: PlcTestConfig) -> Result<Snapshot, ControlError> {
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(ControlError::InvalidId);
        }
        let driver = Driver::new(&cfg).map_err(ControlError::Unsupported)?;
        let mut registry = self.0.lock().await;
        if registry.closing {
            return Err(ControlError::Closing);
        }
        if let Some(slot) = registry.slots.get(&id) {
            if !slot.task.is_finished() {
                return if *slot.cfg == cfg {
                    Ok(lock(&slot.view).clone())
                } else {
                    Err(ControlError::Conflict)
                };
            }
        }
        let (slot, initial) = Slot::spawn(id.clone(), Arc::new(cfg), driver);
        registry.slots.insert(id, slot);
        Ok(initial)
    }

    /// Restart the software session with its registered profile. Serializing
    /// stop/join/replace prevents either generation from polling concurrently.
    pub async fn reset(&self, id: &str) -> Result<Snapshot, ControlError> {
        let mut registry = self.0.lock().await;
        if registry.closing {
            return Err(ControlError::Closing);
        }
        let slot = registry.slots.get_mut(id).ok_or(ControlError::Unknown)?;
        let cfg = slot.cfg.clone();
        let driver = Driver::new(&cfg).map_err(ControlError::Unsupported)?;
        slot.halt().await;
        let (next, initial) = Slot::spawn(id.to_owned(), cfg, driver);
        *slot = next;
        Ok(initial)
    }

    pub async fn stop(&self, id: &str) -> Result<Snapshot, ControlError> {
        let mut registry = self.0.lock().await;
        let slot = registry.slots.get_mut(id).ok_or(ControlError::Unknown)?;
        // No worker acquires this control lock. Abort drops an in-flight read
        // and its socket; the acknowledgement is sent only after that drop.
        slot.halt().await;
        let snapshot = lock(&slot.view).clone();
        Ok(snapshot)
    }

    pub async fn shutdown(&self) {
        self.1.send_replace(true);
        let slots = {
            let mut registry = self.0.lock().await;
            registry.closing = true;
            std::mem::take(&mut registry.slots)
        };
        for slot in slots.values() {
            slot.task.abort();
        }
        for (_, slot) in slots {
            if !slot.task.is_finished() {
                let _ = slot.task.await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
