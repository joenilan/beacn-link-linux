"""Lifecycle checks using synthetic server events, without a display."""
import unittest

from PIL import Image

from reopen import MS, check_blood_alpha, check_cycle, check_devices, check_fb_intervals, summary
from renderer import check_hint, gpu_samples
from reuse import check_runs


class Reopen(unittest.TestCase):
    def setUp(self):
        self.events = [
            (1*MS, 1, "M", "buffer"),
            (5*MS, 2, "L", "create"),
            (40*MS, 2, "L", "buffer"),
            (600*MS, 2, "L", "buffer"),
            (700*MS, 2, "L", "buffer"),
            (1200*MS, 2, "L", "destroy"),
            (1210*MS, 1, "M", "buffer"),
            (1250*MS, 1, "M", "buffer"),
        ]

    def test_tint_preserves_mixer_details(self):
        mixer = Image.new("L", (1280, 800), 39)
        mixer.paste(243, (965, 119, 1007, 133))
        flat = Image.new("L", mixer.size, 28)
        tinted = flat.copy()
        tinted.paste(88, (965, 119, 1007, 133))
        check_blood_alpha(mixer, tinted)
        wrong = flat.copy()
        wrong.paste(88, (1007, 119, 1049, 133))
        for bad in (flat, mixer, wrong):
            with self.assertRaises(RuntimeError):
                check_blood_alpha(mixer, bad)

    def test_shared_comparison_rejects_extra_requests_and_profiled_controls(self):
        rows = [dict(client=name, run=i, cycles=[dict(generation=n) for n in range(2)],
                     hint_markers=int(name == "blood"), shared_openings=2 if name == "blood" else 0)
                for name, i in (("rust", 1), ("blood", 1), ("blood", 2), ("rust", 2))]
        check_runs(dict(runs=rows), "reuse", 2)
        for change in (dict(hint_markers=2), dict(shared_openings=1), dict(run=1),
                       dict(cycles=[dict(generation=1)]*2),
                       dict(cycles=[dict(generation=n, startup_ns={}) for n in range(2)])):
            with self.assertRaises(RuntimeError):
                check_runs(dict(runs=rows[:2]+[dict(rows[2], **change), rows[3]]), "reuse", 2)

    def check(self, events):
        return check_cycle(events, 1, 0, 1000*MS, 1500*MS)

    def test_first_buffer_excludes_empty_setup_commit(self):
        result = self.check(self.events)
        self.assertEqual(result["first_buffer_ms"], 40)
        self.assertEqual(result["destroy_ms"], 200)
        self.assertEqual(result["resumed_ms"], 210)
        self.assertEqual(result["steady_buffers"], 2)

    def test_gpu_samples_cover_visible_map_and_restored_mixer(self):
        def reading(a, b):
            return dict(begin_ns=a*MS, end_ns=b*MS, fb=30)

        def validate(overlay, mixer):
            check_fb_intervals(self.events, 10*MS, 1000*MS, overlay, mixer)

        shown, restored = reading(400, 500), reading(1400, 1500)
        validate(shown, restored)
        for pair in ((reading(0, 100), restored), (reading(950, 990), restored),
                     (shown, reading(1199, 1500)), (restored, shown)):
            with self.assertRaisesRegex(RuntimeError, "visible window"):
                validate(*pair)
        rows = gpu_samples(["# gpu pid type fb ccpm command", "0 1 G 100 0 other",
                            "0 23 G 31 0 blood"], {"ui": (23, None)}, "ui", minimum=1)
        self.assertEqual(rows["ui"], [dict(sm=None, mem=None, fb=31)])

    def test_hints_must_come_from_the_requested_renderer(self):
        marker = "LINX_WGPU_HINT memory"
        self.assertEqual(check_hint("blood", [marker]*2, "memory"), 2)
        self.assertEqual(check_hint("rust", [], "default"), 0)
        for args in (("blood", [], "default"), ("blood", [marker], "default"),
                     ("rust", [marker], "memory"), ("blood", [marker], None),
                     ("blood", [marker, "LINX_WGPU_HINT default"], "memory")):
            with self.assertRaisesRegex(RuntimeError, "memory hint"):
                check_hint(*args)

    def test_each_overlay_requires_the_right_device_path(self):
        hint = "LINX_WGPU_HINT memory"
        mark = "LINX_MAP_SHARED"
        for reuse, lines, result in ((True, [hint, mark, mark], (1, 2)), (False, [hint]*3, (3, 0))):
            self.assertEqual(check_devices("blood", lines, 2, reuse, "memory"), result)
            for bad in (lines[:-1], lines+[hint], lines+["ui wgpu error (1): invalid buffer"]):
                with self.assertRaises(RuntimeError):
                    check_devices("blood", bad, 2, reuse, "memory")
        with self.assertRaises(RuntimeError):
            check_devices("blood", [hint, hint, mark], 2, True, "memory")
        self.assertEqual(check_devices("rust", [], 2, True, "memory"), (0, 0))

    def test_missing_or_stale_surface(self):
        for bad in (self.events[:1], self.events[2:], self.events[:-2],
                    self.events[:5] + self.events[6:], self.events[:3] + self.events[5:],
                    self.events + [(1300*MS, 3, "M", "create")],
                    self.events + [(1300*MS, 1, "M", "destroy")],
                    self.events + [(1300*MS, 3, "L", "create")]):
            with self.assertRaises(RuntimeError):
                self.check(bad)

    def test_first_and_subsequent_opens_are_separate(self):
        cycle = dict(fds=10, pss_kib=1024, **self.check(self.events))
        row = dict(client="blood", seconds=4, cpu_ms=500,
                   cycles=[cycle, dict(cycle, first_buffer_ms=10, fds=12)])
        stats = summary([row])
        self.assertEqual(stats["first_open_ms"], 40)
        self.assertEqual(stats["reopen_ms"], 10)
        self.assertEqual(stats["fd_delta_after_first"], [2])


if __name__ == "__main__":
    unittest.main()
