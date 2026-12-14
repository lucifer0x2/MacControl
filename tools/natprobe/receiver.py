"""The receiving half of a Stream: reordering, delivery order, what to acknowledge."""
import collections

RECEIVE_WINDOW = 2048  # packets the receiver is willing to hold
SACK_BITS = 512


class Receiver:
    def __init__(self):
        self.expect = 0  # next seq to deliver in order
        self._early = {}  # seq -> (last, payload), arrived ahead of a gap
        self._ready = collections.deque()  # in-order chunks; None marks the end

    def accept(self, seq, payload, last):
        """Take one packet; returns True if it had been received before."""
        if seq < self.expect or seq in self._early:
            return True
        if seq - self.expect < self.window():
            self._early[seq] = (last, payload)
            while self.expect in self._early:
                last, payload = self._early.pop(self.expect)
                self.expect += 1
                if last:
                    self._ready.append(None)
                elif payload:
                    self._ready.append(payload)
        return False

    def window(self):
        """How many packets past ``expect`` can still be taken."""
        return max(0, RECEIVE_WINDOW - len(self._ready))

    def bitmap(self):
        """Arrivals past the gap: bit i set means packet expect + 1 + i is here."""
        bits = 0
        for seq in self._early:
            offset = seq - self.expect - 1
            if offset < SACK_BITS:
                bits |= 1 << offset
        return bits.to_bytes((bits.bit_length() + 7) // 8, "little")

    def pending(self):
        return bool(self._ready)

    def take(self):
        """Everything deliverable right now, or None at the end of the stream."""
        if self._ready[0] is None:
            self._ready.popleft()
            return None
        chunks = []
        while self._ready and self._ready[0] is not None:
            chunks.append(self._ready.popleft())
        return b"".join(chunks)

    def clear(self):
        self._early.clear()
        self._ready.clear()
