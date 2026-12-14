import unittest

from natprobe import stun, stunserver


class StunServerTest(unittest.TestCase):
    def test_a_client_reads_its_own_address_from_the_answer(self):
        txid, request = stun.build_request()
        reply = stunserver.answer(request, ("203.0.113.9", 40000))
        self.assertEqual(stun.parse_response(reply), (txid, ("203.0.113.9", 40000)))

    def test_only_requests_are_answered(self):
        _, request = stun.build_request()
        reply = stunserver.answer(request, ("203.0.113.9", 40000))
        self.assertIsNone(stunserver.answer(reply, ("203.0.113.9", 40000)))
        self.assertIsNone(stunserver.answer(b"not stun", ("203.0.113.9", 40000)))


if __name__ == "__main__":
    unittest.main()
