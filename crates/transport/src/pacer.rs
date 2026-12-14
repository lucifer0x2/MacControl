//! The socket QUIC sends through: every packet leaves on its own, spaced by
//! the time it takes at the current pacing rate.
//!
//! QUIC's own pacer releases at least ten packets at a time and waits on an
//! ordinary timer in between; on macOS those timers run late and the credit
//! for the lost time is gone, so it both bursts and falls behind. Here QUIC
//! hands packets to a short queue and one thread with precise timing (see
//! `realtime`) puts them on the wire. A full queue pushes back on QUIC.

mod testloss;
mod trace;

use crate::realtime::Clock;
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, Runtime, TokioRuntime, UdpPoller};
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, IoSliceMut};
use std::net::{SocketAddr, UdpSocket};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use testloss::TestLoss;
use trace::Trace;

/// Packets waiting for their turn. At 50 Mbps this is 7 ms of sending, which
/// is the most the queue can add to what QUIC measures as round-trip time.
const QUEUE_PACKETS: usize = 32;
/// QUIC is told there is room again once the queue is down to this.
const REFILL_AT: usize = QUEUE_PACKETS / 2;

#[derive(Default)]
struct State {
    queue: VecDeque<(SocketAddr, Vec<u8>)>,
    waiting: Vec<Waker>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
    /// Bits per second; changed by the congestion controller.
    rate_bps: Arc<AtomicU64>,
}

pub struct PacedSocket {
    /// Receives, and answers questions about the socket.
    inner: Arc<dyn AsyncUdpSocket>,
    shared: Arc<Shared>,
    /// Set for measurements only.
    test_loss: Option<TestLoss>,
}

impl PacedSocket {
    /// Must be called inside the tokio runtime that will drive the endpoint.
    pub fn new(socket: UdpSocket, rate_bps: Arc<AtomicU64>) -> io::Result<Arc<PacedSocket>> {
        let sender = socket.try_clone()?;
        let inner = TokioRuntime.wrap_udp_socket(socket)?;
        let shared = Arc::new(Shared { state: Mutex::default(), work: Condvar::new(), rate_bps });
        let for_thread = shared.clone();
        std::thread::Builder::new().name("pacer".into()).spawn(move || send_loop(&sender, &for_thread))?;
        Ok(Arc::new(PacedSocket { inner, shared, test_loss: TestLoss::from_environment() }))
    }
}

impl Drop for PacedSocket {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().closed = true;
        self.shared.work.notify_all();
    }
}

fn send_loop(socket: &UdpSocket, shared: &Shared) {
    let clock = Clock::new();
    let mut trace = Trace::new(&clock, clock.make_current_thread_precise());
    let mut next_slot = clock.now();
    loop {
        let (destination, packet, queued, wake) = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.closed {
                    return;
                }
                if let Some((destination, packet)) = state.queue.pop_front() {
                    let queued = state.queue.len();
                    let wake = if queued <= REFILL_AT { std::mem::take(&mut state.waiting) } else { vec![] };
                    break (destination, packet, queued, wake);
                }
                trace.idle();
                state = shared.work.wait(state).unwrap();
            }
        };
        wake.into_iter().for_each(Waker::wake);
        // The socket is non-blocking; a packet it cannot take now is a lost
        // packet, which QUIC repairs.
        let failed = socket.send_to(&packet, destination).is_err();
        // No credit for idle time: after a pause the first packet goes at
        // once and the following ones are spaced again.
        let rate_bps = shared.rate_bps.load(Relaxed);
        next_slot = next_slot.max(clock.now()) + clock.ticks(time_on_wire(packet.len(), rate_bps));
        clock.wait_until(next_slot);
        trace.packet(&clock, rate_bps, queued, failed, clock.now().saturating_sub(next_slot));
    }
}

/// How long a packet occupies the path at this rate.
fn time_on_wire(bytes: usize, rate_bps: u64) -> Duration {
    Duration::from_nanos(bytes as u64 * 8 * 1_000_000_000 / rate_bps.max(1))
}

impl AsyncUdpSocket for PacedSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(RoomInQueue(self.shared.clone()))
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        let mut state = self.shared.state.lock().unwrap();
        if state.queue.len() >= QUEUE_PACKETS {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        state.queue.push_back((transmit.destination, transmit.contents.to_vec()));
        self.shared.work.notify_one();
        Ok(())
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let polled = self.inner.poll_recv(cx, bufs, meta);
        if let (Some(loss), Poll::Ready(Ok(count))) = (&self.test_loss, &polled) {
            // An empty packet is one QUIC never sees.
            meta.iter_mut().take(*count).filter(|_| loss.drops()).for_each(|packet| packet.len = 0);
        }
        polled
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    /// One packet per transmit, so that each can be spaced.
    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        self.inner.max_receive_segments()
    }

    fn may_fragment(&self) -> bool {
        self.inner.may_fragment()
    }
}

impl fmt::Debug for PacedSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PacedSocket").field("rate_bps", &self.shared.rate_bps.load(Relaxed)).finish()
    }
}

struct RoomInQueue(Arc<Shared>);

impl UdpPoller for RoomInQueue {
    fn poll_writable(self: Pin<&mut Self>, cx: &mut Context) -> Poll<io::Result<()>> {
        let mut state = self.0.state.lock().unwrap();
        if state.queue.len() < QUEUE_PACKETS {
            return Poll::Ready(Ok(()));
        }
        if !state.waiting.iter().any(|waker| waker.will_wake(cx.waker())) {
            state.waiting.push(cx.waker().clone());
        }
        Poll::Pending
    }
}

impl fmt::Debug for RoomInQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RoomInQueue")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_takes_its_size_over_the_rate() {
        // 1250 bytes are 10 000 bits: 200 us at 50 Mbps, 1 ms at 10 Mbps.
        assert_eq!(time_on_wire(1250, 50_000_000), Duration::from_micros(200));
        assert_eq!(time_on_wire(1250, 10_000_000), Duration::from_millis(1));
    }
}
