"""How fast a Stream may send.

The rate follows what the path has recently been seen to deliver, not packet
loss. On the paths this was written for, loss comes from bursts overflowing a
small queue rather than from a full link, and backing off on every loss only
starves the stream. So packets are spread out at a little above the measured
delivery rate, and the amount in flight is capped at about two round trips'
worth. (The idea is BBR's, much simplified.)
"""

STARTUP_GAIN, CRUISE_GAIN = 1.5, 1.1  # how far above the estimate to send
GROWING = 1.25  # an estimate rising this much per window is still in startup
INFLIGHT_GAIN = 2.0
MIN_INFLIGHT = 16
MIN_RATE = 400.0  # packets per second; also the rate before anything is measured
RATE_WINDOW = 1.0  # the estimate is the peak of this window and the one before
RTT_WINDOW = 5.0
BUCKET_SECONDS = 0.004  # how much sending credit may pile up
LOSS_ROUND = 0.1  # seconds over which loss is judged
LOSS_TOLERATED = 0.05  # a busy round losing more than this lowers the ceiling
BACKOFF, RECOVERY = 0.8, 1.02  # ceiling: cut after such a round, then eased per round


class Pacer:
    def __init__(self, now):
        self.delivered = 0  # packets acknowledged so far
        self._peaks, self._peaks_at = [0.0, 0.0], now  # delivery rate: previous, current
        self._rtts, self._rtts_at = [None, None], now  # lowest RTT: previous, current
        self._tokens, self._stamp = 4.0, now
        self._gain = STARTUP_GAIN
        self._ceiling = None  # pacing rate the path has shown it cannot take
        self._round_at, self._round_sent, self._round_lost = now, 0, 0
        self._sent_before = 0  # packets sent in the round before this one

    @property
    def rate(self):
        """Estimated delivery rate of the path in packets per second (0: unknown)."""
        return max(self._peaks)

    def pacing_rate(self):
        rate = self._gain * self.rate
        if self._ceiling is not None:
            rate = min(rate, self._ceiling)
        return max(MIN_RATE, rate)

    def inflight_cap(self):
        rtts = [rtt for rtt in self._rtts if rtt is not None]
        if not rtts:
            return MIN_INFLIGHT
        return max(MIN_INFLIGHT, INFLIGHT_GAIN * self.rate * min(rtts))

    def delay(self, now):
        """Seconds until one more packet may go; 0 means go now, and counts it."""
        rate = self._refill(now)
        if self._tokens >= 1.0:
            self._tokens -= 1.0
            self._round_sent += 1
            return 0.0
        return (1.0 - self._tokens) / rate

    def charge(self, now):
        """Account for a packet that could not wait for its turn."""
        self._refill(now)
        self._tokens -= 1.0

    def on_loss(self, now):
        """A packet was found missing and is being resent at once."""
        self._round_lost += 1
        self.charge(now)

    def on_ack(self, entry, now, rtt):
        """``entry`` was acknowledged; ``rtt`` is None if it had been resent."""
        self.delivered += 1
        if rtt is None:
            return  # no telling which copy arrived, so no measurement
        if now - self._rtts_at > RTT_WINDOW:
            self._rtts, self._rtts_at = [self._rtts[1], rtt], now
        elif self._rtts[1] is None or rtt < self._rtts[1]:
            self._rtts[1] = rtt
        sample = (self.delivered - entry.delivered) / max(rtt, 1e-4)
        if entry.limited:
            # Sent with nothing queued behind it: this shows what the sender
            # offered, not what the path can do, so it may only raise the estimate.
            if sample > self.rate:
                self._peaks[1] = sample
            return
        if now - self._peaks_at > RATE_WINDOW:
            if self._peaks[0] and self._peaks[1] < GROWING * self._peaks[0]:
                self._gain = CRUISE_GAIN  # the estimate has levelled off
            self._peaks, self._peaks_at = [self._peaks[1], 0.0], now
        if sample > self._peaks[1]:
            self._peaks[1] = sample

    def _judge_round(self, now):
        """Lower the ceiling after a round of heavy loss, ease it otherwise."""
        sent = self._round_sent + self._sent_before  # losses surface a round trip late
        if sent >= 50 and self._round_lost > LOSS_TOLERATED * sent:
            self._ceiling = BACKOFF * self.pacing_rate()
        elif self._ceiling is not None:
            self._ceiling *= RECOVERY
            if self._ceiling >= self._gain * self.rate:
                self._ceiling = None
        self._sent_before = self._round_sent
        self._round_at, self._round_sent, self._round_lost = now, 0, 0

    def _refill(self, now):
        if now - self._round_at > LOSS_ROUND:
            self._judge_round(now)
        rate = self.pacing_rate()
        limit = max(4.0, rate * BUCKET_SECONDS)
        self._tokens = max(-limit, min(limit, self._tokens + (now - self._stamp) * rate))
        self._stamp = now
        return rate
