"""Reliable, ordered delivery over a path that drops and reorders packets.

A Stream numbers its packets, acknowledges them cumulatively plus a bitmap
of later arrivals, and resends on a gap in the acknowledgements, on silence
after the last packet of a burst, or on a timeout. How fast it may send is
decided by pacer.py.
"""
import collections
import threading
import time

from .pacer import Pacer
from .receiver import RECEIVE_WINDOW, Receiver

DATA, ACK, FIN, RST = 1, 2, 3, 4
REORDER = 3  # later arrivals needed before a gap counts as a loss
MIN_RTO, MAX_RTO = 0.1, 2.0
GIVE_UP = 30.0  # seconds without an acknowledgement before aborting


class StreamClosed(Exception):
    pass


class _Sent:
    __slots__ = ("kind", "payload", "at", "sends", "lost", "delivered", "limited")

    def __init__(self, kind, payload, at, delivered, limited):
        self.kind, self.payload, self.at, self.sends, self.lost = kind, payload, at, 1, False
        self.delivered, self.limited = delivered, limited  # read by the pacer


class Stream:
    def __init__(self, emit, clock):
        """``emit(kind, seq, ack, window, payload)`` puts one packet on the wire."""
        self._emit, self._clock = emit, clock
        self._cond = threading.Condition()
        self._pacer = Pacer(clock())
        self._unacked = {}  # seq -> _Sent, in ascending seq order
        self._resend = collections.deque()  # seqs marked lost by a timeout
        self._next_seq = self._pipe = 0  # pipe: packets believed in flight
        self._peer_window = RECEIVE_WINDOW
        self._srtt = self._rttvar = None
        self._rto = 0.3
        self._progress = self._last_send = clock()
        self._probed = False  # the newest packet was already resent as a probe
        self._rx = Receiver()
        self._advertised = RECEIVE_WINDOW
        self.reset = self.fin_sent = self.ended = False
        self.counters = {"sent": 0, "resent": 0, "timeouts": 0, "duplicates": 0}

    # ---- used by the owner's threads -------------------------------------

    def send(self, payload, kind=DATA):
        """Queue one packet; blocks until the pacer and the windows allow it."""
        waited = self._pace()
        with self._cond:
            while not self.reset and (self._resend or not self._may_send()):
                waited = True
                self._cond.wait(0.5)
            if self.reset:
                raise StreamClosed()
            now = self._clock()
            if not self._unacked:
                self._progress = now
            seq, self._next_seq = self._next_seq, self._next_seq + 1
            self._unacked[seq] = _Sent(kind, payload, now, self._pacer.delivered, not waited)
            self._pipe += 1
            self._last_send, self._probed = now, False
            self.counters["sent"] += 1
            self.fin_sent = self.fin_sent or kind == FIN
            self._put(kind, seq, payload)

    def read(self):
        """Everything deliverable right now, or None at the end; blocks."""
        with self._cond:
            while not self._rx.pending() and not self.reset:
                self._cond.wait(0.5)
            if self.reset:
                raise StreamClosed()
            data = self._rx.take()
            if data is None:
                self.ended = True
            elif self._advertised < RECEIVE_WINDOW // 4:
                self._send_ack()  # tell a stalled sender there is room again
            return data

    def on_packet(self, kind, seq, ack, window, payload):
        now = self._clock()
        with self._cond:
            if self.reset:
                return
            if kind == RST:
                self.abort()
                return
            self._peer_window = window
            self._acknowledge(ack, payload if kind == ACK else b"", now)
            if kind in (DATA, FIN):
                self.counters["duplicates"] += self._rx.accept(seq, payload, kind == FIN)
                self._send_ack()
            self._drain_resend(now)
            self._cond.notify_all()

    def tick(self):
        """Timeout handling; call every few milliseconds."""
        now = self._clock()
        with self._cond:
            if self.reset or not self._unacked:
                return
            if now - self._progress > GIVE_UP:
                self.abort()
                return
            oldest = next(iter(self._unacked.values()))
            if not oldest.lost and now - oldest.at > self._rto:
                self.counters["timeouts"] += 1
                self._rto = min(self._rto * 2, MAX_RTO)
                for entry in self._unacked.values():
                    entry.lost = True
                self._resend = collections.deque(self._unacked)  # oldest first
                self._pipe = 0
            elif not self._probed and now - self._last_send > self._patience():
                # Nothing followed the newest packet, so a loss at the end of a
                # burst would show no gap: resend it to draw an acknowledgement.
                seq = next(reversed(self._unacked))
                self._probed = True
                if not self._unacked[seq].lost:
                    self._pacer.charge(now)
                    self._again(seq, self._unacked[seq], now)
            self._drain_resend(now)
            self._cond.notify_all()

    def abort(self):
        with self._cond:
            self.reset = True
            for store in (self._unacked, self._resend, self._rx):
                store.clear()
            self._cond.notify_all()

    @property
    def finished(self):
        return self.reset or (self.ended and self.fin_sent and not self._unacked)

    def snapshot(self):
        srtt = None if self._srtt is None else round(self._srtt * 1000, 1)
        return dict(self.counters, srtt_ms=srtt, in_flight=self._pipe,
                    rate_pps=round(self._pacer.rate), cap=round(self._pacer.inflight_cap()))

    # ---- internals (caller holds the lock, except _pace) -----------------

    def _pace(self):
        """Wait for sending credit; returns whether there was a wait."""
        waited = False
        while True:
            with self._cond:
                delay = 0.0 if self.reset else self._pacer.delay(self._clock())
            if not delay:
                return waited
            waited, deadline = True, self._clock() + delay
            while self._clock() < deadline:
                time.sleep(0)  # yield-spin: sleeps this short are far too coarse

    def _patience(self):
        """How long to wait for an acknowledgement before suspecting a loss."""
        return max(0.02, 2 * self._srtt) if self._srtt else 0.2

    def _may_send(self):
        if not self._unacked:
            return True  # also the probe that reopens a closed window
        span = self._next_seq - next(iter(self._unacked))
        return self._pipe < self._pacer.inflight_cap() and span < self._peer_window

    def _put(self, kind, seq, payload):
        self._advertised = self._rx.window()
        self._emit(kind, seq, self._rx.expect, self._advertised, payload)

    def _send_ack(self):
        self._put(ACK, 0, self._rx.bitmap())

    def _acknowledge(self, ack, bitmap, now):
        gone = []
        for seq in self._unacked:
            if seq >= ack:
                break
            gone.append(seq)
        high, bits, seq = ack - 1, int.from_bytes(bitmap, "little"), ack + 1
        while bits:
            if bits & 1:
                high = seq
                if seq in self._unacked:
                    gone.append(seq)
            bits, seq = bits >> 1, seq + 1
        for seq in gone:
            entry = self._unacked.pop(seq)
            if not entry.lost:
                self._pipe -= 1
            rtt = now - entry.at if entry.sends == 1 else None
            if rtt is not None:
                self._sample(rtt)
            self._pacer.on_ack(entry, now, rtt)
        if gone:
            self._progress, self._probed = now, False
        patience = self._patience()
        for seq, entry in self._unacked.items():  # gaps below what has arrived
            if seq > high - REORDER:
                break
            if entry.lost or (entry.sends > 1 and now - entry.at < patience):
                continue  # queued already, or its resent copy may still arrive
            self._pacer.on_loss(now)
            self._again(seq, entry, now)

    def _again(self, seq, entry, now):
        entry.at, entry.sends = now, entry.sends + 1
        self._last_send = now
        self.counters["resent"] += 1
        self._put(entry.kind, seq, entry.payload)

    def _drain_resend(self, now):
        while self._resend and self._pipe < self._pacer.inflight_cap():
            entry = self._unacked.get(self._resend[0])
            if entry is None or not entry.lost:
                self._resend.popleft()
            elif self._pacer.delay(now):
                break  # out of credit; the next tick or acknowledgement goes on
            else:
                entry.lost = False
                self._pipe += 1
                self._again(self._resend.popleft(), entry, now)

    def _sample(self, rtt):
        if self._srtt is None:
            self._srtt, self._rttvar = rtt, rtt / 2
        else:
            self._rttvar += 0.25 * (abs(self._srtt - rtt) - self._rttvar)
            self._srtt += 0.125 * (rtt - self._srtt)
        self._rto = min(MAX_RTO, max(MIN_RTO, self._srtt + 4 * self._rttvar))
