"""Acceptance gates for offline comparisons, without windows or a GPU."""
import unittest

from PIL import Image

from measure import (compare_fixture, count_resumes, latencies, presentation_samples, summarize, thread_costs,
                     validate_offsets, validate_fixture, verify_ink, verify_raster)


class Fixtures(unittest.TestCase):
    def test_level_probe_requires_all_meters_and_unchanged_layout(self):
        blank = Image.new("RGB", (1280, 800))
        full = blank.copy()
        for x in (195, 507, 818, 1130):
            for pt in ((x, 305), (x+11, 305), (x, 737)):
                full.putpixel(pt, (88, 92, 232))
        verify_ink(full, blank)
        blank.putpixel((195, 300), (64, 64, 64))
        with self.assertRaisesRegex(RuntimeError, "ink still visible"):
            verify_ink(full, blank)
        blank.putpixel((195, 300), (0, 0, 0))
        full.putpixel((13, 42), (0, 0, 1))
        with self.assertRaisesRegex(RuntimeError, "outside Level"):
            verify_ink(full, blank)
        full.putpixel((13, 42), (0, 0, 0))
        full.putpixel((195, 737), (0, 0, 0))
        with self.assertRaisesRegex(RuntimeError, "missing return"):
            verify_ink(full, blank)

    def test_raster_rejects_idle_or_incomplete_measurements(self):
        run = dict(submissions=151, ticks=273, thread_cpu_ms={"llvmpipe": 8000}, unmatched_threads=0)
        for defect in [dict(submissions=0), dict(ticks=0), dict(unmatched_threads=1),
                       dict(thread_cpu_ms={"llvmpipe": 0})]:
            with self.assertRaisesRegex(RuntimeError, "redraw clock|thread accounting"):
                verify_raster([{**run, **defect}])

    def test_thread_cost_weighted_by_submissions(self):
        common = dict(scene="mixer-active", client="blood", seconds=5, cpu_ms=20, pss_kib=1024,
                      pointer_to_submit_ms=[], unmatched_threads=0)
        trials = [dict(**common, submissions=n, thread_cpu_ms={"llvmpipe": ms})
                  for n, ms in ((1, 8), (3, 12))]
        self.assertEqual(summarize(trials)[0]["thread_ms_per_submit"]["llvmpipe"], 5.)

    def test_meter_checks_all_holds(self):
        rows = ["BENCH_METER [-1800,-2100,-2200,-2500,-900,-1100]"] * 32
        left = validate_fixture("blood", "mixer-active", rows + ["BENCH_DONE ticks=273"])
        right = validate_fixture("blood", "mixer-active", rows + ["BENCH_DONE ticks=273"])
        right["meters_cdb"][-1][-1] += 1
        compare_fixture(left, right)
        right["meters_cdb"][-1][-1] += 2
        with self.assertRaisesRegex(RuntimeError, "meters_cdb mismatch"):
            compare_fixture(left, right)
        with self.assertRaisesRegex(RuntimeError, "invalid mixer checkpoints"):
            validate_fixture("blood", "mixer-active", rows[:-1] + ["BENCH_DONE ticks=273"])

    def test_missing_or_reordered_picker_row(self):
        order = sorted(range(32), key=lambda i: (i % 5 == 0, i))
        rows = [f"BENCH_ROW {i % 5} Benchmark Application {i:02}" for i in order]
        movement = [f"BENCH_OFFSET {10 - abs(i-10)}" for i in range(21)]
        tail = movement + ["BENCH_DONE ticks=0"]
        validate_fixture("blood", "picker-scroll", rows + tail)
        for bad in (rows[:-1], rows[1:] + rows[:1]):
            with self.assertRaisesRegex(RuntimeError, "wrong picker inventory"):
                validate_fixture("blood", "picker-scroll", bad + tail)

    def test_offsets_must_reverse_once_and_return(self):
        offsets = [-38 * (10 - abs(i-10)) for i in range(21)]
        validate_offsets("rust", offsets)
        for bad in (offsets[:-1], offsets[:-1] + [-2], offsets[:9] + [-304] + offsets[10:]):
            with self.assertRaisesRegex(RuntimeError, "traverse and return"):
                validate_offsets("rust", bad)

    def test_matching_thread_counters_excludes_recycled_ids(self):
        start = {(9, "1"): ("main", 20), (10, "1"): ("llvmpipe-0", 0),
                 (11, "2"): ("aux", 40), (12, "1"): ("aux", 100)}
        end = {(9, "1"): ("main", 2_000_020), (10, "1"): ("llvmpipe-0", 3_000_000),
               (11, "2"): ("aux", 1_000_040), (12, "5"): ("aux", 40_000_000)}
        costs = thread_costs(9, start, end)
        self.assertEqual(costs["thread_cpu_ms"], {"main": 2., "llvmpipe": 3., "other": 1.})
        self.assertEqual(costs["unmatched_threads"], 2)

    def test_unambiguous_input_submissions(self):
        self.assertEqual(latencies([0, 10000], [3000, 14000], 20000), [.003, .004])
        for bad in ([1000], [10000, 13000], [-1, 15000], [100, 1000, 11000]):
            with self.assertRaises(RuntimeError):
                latencies([0, 10000], bad, 20000)

    def test_scheduler_counts_returns_in_window_and_separates_preemption(self):
        out, preempt = 1 << 13, 1 << 14
        events = [(14, flag, 16, ts) for ts, flag in (
            (10, 0), (90, out), (100, 0), (110, out | preempt), (120, 0),
            (130, out), (150, 0), (180, out), (200, 0))]
        counts = count_resumes(events, 100, 200)
        self.assertEqual(counts, dict(main_resumes=2, main_after_preemption=1))
        self.assertEqual(count_resumes(events, 181, 200)["main_resumes"], 0)
        trial = dict(client="blood", scene="map-idle", seconds=5, cpu_ms=0, pss_kib=1024,
                     submissions=0, pointer_to_submit_ms=[], **counts)
        self.assertEqual(summarize([trial, trial])[0]["main_resumes_per_s"], .4)

    def test_scheduler_rejects_unknown_transitions_and_incomplete_records(self):
        out = (14, 1 << 13, 16, 80)
        for rows in ([], [out, out], [(14, 0, 16, 120)], [(2, 0, 16, 90)],
                     [(14, 0, 32, 110)], [out, (14, 0, 16, 70)]):
            with self.subTest(rows=rows), self.assertRaises(RuntimeError):
                count_resumes(rows, 100, 200)

    def test_wayland_feedback_uses_surface_submission_ids(self):
        # Call 2 presents before its Vulkan return. Its callback arrives last.
        rows = [(1, 20, 40, 0), (1, 0, 0, -1), (2, 2000, 4000, 0), (3, 12000, 14000, 0),
                (3, 0, 16000, 0), (2, 0, 3000, 1)]
        stamp, timing = presentation_samples(rows, [1000, 11000], 500, 20000)
        self.assertEqual(stamp, [4000, 14000])
        self.assertEqual(timing, dict(presented_ns=[2500, 15500], presentation_flags=[1, 0],
                                      pointer_to_present_ms=[.002, .005]))
        trial = dict(client="rust", scene="map-drag", seconds=5, cpu_ms=20, pss_kib=1024,
                     submissions=2, pointer_to_submit_ms=[.003, .003], **timing)
        summary = summarize([trial])[0]
        self.assertEqual((summary["p95_ms"], summary["present_p95_ms"]), (.003, .005))

    def test_ambiguous_missing_or_discarded_feedback_rejects_trial(self):
        call, reply = (1, 2000, 4000, 0), (1, 0, 6000, 0)
        for bad in ([call], [call, (1, 0, 0, -1)], [call, reply, reply],
                    [call, (2, 0, 6000, 0)], [call, (1, 0, 1700, 1)],
                    [call, (1, 0, 9000, 0)], [(1, 990, 4000, 0), reply],
                    [(1, 2000, 4000, -1), reply], [call, reply, (2, 7000, 8000, 0)],
                    [(1, 1, 2, 0), (1, 0, 800, 0), (2, 2000, 4000, 0), (2, 0, 6000, 1)]):
            with self.subTest(rows=bad), self.assertRaises(RuntimeError):
                presentation_samples(bad, [1000], 500, 9000)

    def test_alternating_probe_control_keeps_every_call_and_rejects_stray_feedback(self):
        rows = [(1, 100, 1100, 0), (1, 0, 1200, 0), (2, 5000, 7000, 0),
                (3, 10000, 14000, 0), (4, 15000, 18000, 0), (4, 0, 19000, 0)]
        times = [100, 5000, 10000, 15000]
        stamps, flags = presentation_samples(rows, times, 90, 20000, True)
        self.assertEqual(flags["feedback_requested"], [True, False, False, True])
        trial = dict(client="blood", scene="map-drag", seconds=5, cpu_ms=10, pss_kib=1024,
                     submissions=4, pointer_to_submit_ms=latencies(times, stamps, 20000), **flags)
        result = summarize([trial])[0]
        self.assertEqual((result["with_feedback_median_ms"], result["without_feedback_median_ms"]),
                         (.002, .003))
        self.assertNotIn("present_median_ms", result)
        with self.assertRaisesRegex(RuntimeError, "unexpected control"):
            presentation_samples(rows + [(2, 0, 8000, 0)], times, 90, 20000, True)
        with self.assertRaisesRegex(RuntimeError, "missing presentation"):
            presentation_samples(rows, times, 90, 20000)


if __name__ == "__main__":
    unittest.main()
