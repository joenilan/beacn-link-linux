"""Match the GPU clock to each new Wayland layer and reject partial traces."""
import unittest

from startup import MARKS, PREFIX, add_timings, warm_medians


class Startup(unittest.TestCase):
    def setUp(self):
        self.records = [dict(generation=i) for i in (4, 5)]
        self.events = [(base+offset, gen, "L", kind)
                       for gen, base in ((4, 100), (5, 200))
                       for offset, kind in ((0, "create"), (25, "buffer"), (75, "destroy"))]
        self.lines = [PREFIX + " ".join(str(begin+i) for i in range(len(MARKS)+1))
                      for begin in (1, 102, 202)]

    def test_server_and_present_return_have_distinct_endpoints(self):
        add_timings(self.lines, self.events, self.records)
        self.assertEqual(self.records[0]["startup_ns"]["configured"], 2)
        self.assertEqual(self.records[0]["startup_ns"]["server"], 25)
        self.assertEqual(self.records[1]["present_call_ns"], 1)
        self.records[1]["startup_ns"]["server"] += 1_000_000
        self.records[1]["startup_ns"] = dict(reversed(self.records[1]["startup_ns"].items()))
        self.assertEqual(warm_medians(self.records)["server"], 1.0)

    def test_missing_extra_or_reordered_traces(self):
        for lines in (self.lines[:-1], self.lines+["LINX_OPEN_V1 1"],
                      self.lines[:1]+self.lines[:0:-1], self.lines[:2]+[PREFIX+"1 3 2"]):
            with self.assertRaises(ValueError):
                add_timings(lines, self.events, self.records)

    def test_wrong_lifetime(self):
        self.events[1] = (110, 4, "L", "buffer")
        with self.assertRaisesRegex(ValueError, "lifetime"):
            add_timings(self.lines, self.events, self.records)
