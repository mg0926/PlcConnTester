//! Control only the peer and clock, not the code that decides outcomes. No wall
//! clock waits, background schedulers, mock verdicts or platform socket buffering.
use super::*;
use std::{
    future::{ready, Future},
    pin::Pin,
    task::{Context, Poll, Waker},
};
use tokio::{
    io::{duplex, DuplexStream},
    time::advance,
};

const TICK_MS: u64 = 10;

fn poll_once<F: Future>(f: Pin<&mut F>) -> Poll<F::Output> {
    f.poll(&mut Context::from_waker(Waker::noop()))
}

// Do not let a regression (e.g. sending B down the stale connection) leave
// the peer waiting indefinitely, or let Tokio auto-advance past this tick.
fn ready_this_tick<F: Future>(f: F) -> F::Output {
    match poll_once(std::pin::pin!(f)) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
    .expect("해당 논리 틱에 결과가 준비되어야 합니다.")
}

async fn at(start: Instant, tick: u64) {
    let target = start + Duration::from_millis(tick * TICK_MS);
    assert!(Instant::now() <= target);
    advance(target - Instant::now()).await;
    assert_eq!(Instant::now(), target);
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Sent(u16, u64), // request ID, expiry tick
    Success(u16, u16),
    Timeout(u16),
    Discarded(u16),
}
type Trace = Vec<(u64, Event)>;

fn log(trace: &mut Trace, start: Instant, event: Event) {
    let ms = session::millis(start.elapsed());
    assert_eq!(ms % TICK_MS, 0);
    trace.push((ms / TICK_MS, event));
}

fn request(wire: Wire, id: u16) -> Box<dyn Frame> {
    let mut cfg = config(wire);
    cfg.address = id;
    cfg.count = 1;
    match wire {
        Wire::Modbus => Box::new(modbus::Request::read(id, &cfg)),
        Wire::Mc3e => Box::new(mc::Request::words(cfg.address, 1, 50)),
    }
}

// MC 3E has no wire transaction ID. Use distinct D addresses to identify
// requests in the trace, *not* a made-up request ID in the response.
fn received_id(peer: &mut DuplexStream, wire: Wire) -> u16 {
    match wire {
        Wire::Modbus => {
            let mut r = [0; 12];
            ready_this_tick(peer.read_exact(&mut r)).unwrap();
            assert_eq!(r[7], 3);
            assert_eq!(r[..2], r[8..10]);
            u16::from_be_bytes([r[0], r[1]])
        }
        Wire::Mc3e => {
            let mut r = [0; 21];
            ready_this_tick(peer.read_exact(&mut r)).unwrap();
            assert_eq!(r[11..15], [1, 4, 0, 0]);
            assert_eq!(r[17..21], [0, 0xA8, 1, 0]);
            u16::from_le_bytes([r[15], r[16]])
        }
    }
}

fn reply(wire: Wire, id: u16, value: u16) -> Vec<u8> {
    match wire {
        Wire::Mc3e => {
            let [lo, hi] = value.to_le_bytes();
            mc_response(&[0, 0, lo, hi])
        }
        Wire::Modbus => {
            let [hi, lo] = value.to_be_bytes();
            mb_response(id, &[3, 2, hi, lo])
        }
    }
}

fn terminal(trace: &mut Trace, start: Instant, id: u16, result: PlcReadResult) {
    assert!(result.connected);
    let event = if result.read_succeeded {
        assert!(result.protocol_responded && result.error.is_none());
        assert_eq!(result.values.len(), 1);
        Event::Success(id, result.values[0])
    } else {
        assert!(result
            .error
            .as_deref()
            .is_some_and(|s| s.contains("타임아웃")));
        assert!(
            !result.protocol_responded
                && result.exception_code.is_none()
                && result.values.is_empty()
        );
        assert_eq!(result.elapsed_ms, 5 * TICK_MS);
        Event::Timeout(id)
    };
    log(trace, start, event);
}

async fn scenario(wire: Wire, arrive_a: u64, send_b: bool, seed: u16) -> Trace {
    let mut trace = Vec::new();
    let mut session = Session::new();
    let start = Instant::now();
    let timeout = Duration::from_millis(5 * TICK_MS);
    let (a, mut old_peer) = duplex(512);
    let ra = request(wire, 1);
    let mut a = Box::pin(session.poll(&*ra, start, timeout, ready(Ok(a))));
    assert!(poll_once(a.as_mut()).is_pending());
    let aid = received_id(&mut old_peer, wire);
    log(&mut trace, start, Event::Sent(aid, 5));

    at(start, arrive_a.min(5)).await;
    let payload = reply(wire, aid, seed);
    if arrive_a <= 5 {
        // At the tie the COMPLETE frame is already in the receive buffer before
        // we poll the client. A timeout-only path with no attempted reply fails.
        old_peer.write_all(&payload).await.unwrap();
    }
    terminal(&mut trace, start, aid, ready_this_tick(a));
    if arrive_a == 5 {
        assert_eq!(ready_this_tick(old_peer.read(&mut [0])).unwrap(), 0); // session closed despite ready frame
        log(&mut trace, start, Event::Discarded(aid));
    }
    if send_b {
        at(start, 6).await;
        let rb = request(wire, 2);
        let (b, mut fresh_peer) = duplex(512);
        let mut b = Box::pin(session.poll(&*rb, Instant::now(), timeout, ready(Ok(b))));
        assert!(poll_once(b.as_mut()).is_pending());
        let bid = received_id(&mut fresh_peer, wire);
        log(&mut trace, start, Event::Sent(bid, 11));
        at(start, 7).await;
        let stale = old_peer.write_all(&payload).await.unwrap_err();
        assert_eq!(stale.kind(), std::io::ErrorKind::BrokenPipe);
        log(&mut trace, start, Event::Discarded(aid));
        assert!(poll_once(b.as_mut()).is_pending()); // actually tried A; B is still waiting
        at(start, 8).await;
        fresh_peer
            .write_all(&reply(wire, bid, !seed))
            .await
            .unwrap();
        terminal(&mut trace, start, bid, ready_this_tick(b));
    } else if arrive_a == 7 {
        at(start, 7).await;
        let stale = old_peer.write_all(&payload).await.unwrap_err();
        assert_eq!(stale.kind(), std::io::ErrorKind::BrokenPipe);
        log(&mut trace, start, Event::Discarded(aid));
    }
    at(start, 11).await;
    trace
}

#[tokio::test(start_paused = true)]
async fn comm_01_to_03_and_sim_01_exact_logical_traces() {
    use Event::*;
    for wire in [Wire::Modbus, Wire::Mc3e] {
        for seed in [42, 0x5EED] {
            for (arrival, with_b, expected) in [
                (4, false, vec![(0, Sent(1, 5)), (4, Success(1, seed))]),
                (
                    5,
                    false,
                    vec![(0, Sent(1, 5)), (5, Timeout(1)), (5, Discarded(1))],
                ),
                (
                    7,
                    false,
                    vec![(0, Sent(1, 5)), (5, Timeout(1)), (7, Discarded(1))],
                ),
                (
                    7,
                    true,
                    vec![
                        (0, Sent(1, 5)),
                        (5, Timeout(1)),
                        (6, Sent(2, 11)),
                        (7, Discarded(1)),
                        (8, Success(2, !seed)),
                    ],
                ),
            ] {
                let first = scenario(wire, arrival, with_b, seed).await;
                let replay = scenario(wire, arrival, with_b, seed).await;
                assert_eq!(first, expected);
                assert_eq!(replay, first);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn connection_header_and_body_share_one_budget() {
    let mut session = Session::new();
    let start = Instant::now();
    let (client, mut peer) = duplex(512);
    let request = request(Wire::Mc3e, 1);
    let open = async {
        tokio::time::sleep_until(start + Duration::from_millis(2 * TICK_MS)).await;
        Ok(client)
    };
    let mut poll =
        Box::pin(session.poll(&*request, start, Duration::from_millis(5 * TICK_MS), open));
    assert!(poll_once(poll.as_mut()).is_pending());
    at(start, 2).await;
    assert!(poll_once(poll.as_mut()).is_pending());
    assert_eq!(received_id(&mut peer, Wire::Mc3e), 1);
    at(start, 4).await;
    let full = reply(Wire::Mc3e, 1, 0x1234);
    peer.write_all(&full[..11]).await.unwrap(); // complete header and partial body
    assert!(poll_once(poll.as_mut()).is_pending());
    at(start, 5).await;
    peer.write_all(&full[11..]).await.unwrap();
    let r = ready_this_tick(poll);
    assert!(r.connected && !r.protocol_responded && !r.read_succeeded);
    assert_eq!(r.elapsed_ms, 5 * TICK_MS);
    assert!(r.error.unwrap().contains("타임아웃"));
}
