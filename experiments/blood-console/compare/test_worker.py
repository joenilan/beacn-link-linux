"""The full-process sampler must reject fallback, PID reuse and stale input."""
import struct
import unittest

from PIL import Image

from worker import (SECOND, Process, allocation_trace, check_mixer, check_source, check_tree,
                    commits, descendants, gpu_samples, identify, parse_stat, startup_times, summarize)


class Worker(unittest.TestCase):
    def setUp(self):
        self.parent = Process(1, 20, "S", 33, 0)
        self.child = Process(5, 25, "R", 14, 0)
        self.tree = {5: self.parent, 8: self.child}

    def test_parsing_and_recursive_inventory(self):
        fields = "R 5 0 0 0 0 0 0 0 0 0 11 3 0 0 0 0 0 0 25"
        self.assertEqual(parse_stat("8 (some ) thread) " + fields), self.child)
        table = {**self.tree, 1: self.parent, 3: self.parent, 9: self.child._replace(parent=8)}
        self.assertEqual(set(descendants(table, 5)), {5, 8, 9})

    def test_refuses_fallback_extra_helpers_and_reused_pids(self):
        paths = {5: "/gpui", 8: "/blood"}
        ids = identify(self.tree, 5, "blood", paths.get)
        self.assertEqual(ids, {"parent": (5, 20), "child": (8, 25)})
        check_tree(self.tree, ids)
        for tree in ({5: self.parent}, {**self.tree, 9: self.child}):
            with self.assertRaises(RuntimeError):
                identify(tree, 5, "blood", paths.get)
        with self.assertRaises(RuntimeError):
            identify(self.tree, 5, "rust", paths.get)
        with self.assertRaises(RuntimeError):
            identify(self.tree, 5, "blood", lambda pid: "/gpui")
        for change in (dict(birth=40), dict(state="Z")):
            with self.assertRaises(RuntimeError):
                check_tree({5: self.parent, 8: self.child._replace(**change)}, ids)

    def test_source_must_advance_all_eight_slots_or_stay_empty(self):
        data = dict(blood=True, active=True, owns_console=True, apps=4, outputs=3,
                    elapsed_ms=9001, published=280, tick=280, sequences=[560] * 8)
        check_source(data, "blood", True)
        for change in (dict(owns_console=False), dict(outputs=2), dict(published=241),
                       dict(sequences=[560]*7+[558])):
            with self.assertRaises(RuntimeError):
                check_source({**data, **change}, "blood", True)
        idle = dict(data, active=False, published=0, tick=0, sequences=[None]*8)
        check_source(idle, "blood", False)
        with self.assertRaises(RuntimeError):
            check_source(dict(idle, sequences=[0]*8), "blood", False)

    def test_ready_observation_and_compositor_commit_are_independent(self):
        events = [(102, 7, "M", "create"), (110, 7, "M", "buffer")]
        for ready in (101, 115):
            self.assertEqual(startup_times(events, 100, ready, 120),
                             dict(create_ns=2, first_buffer_ns=10, ready_observed_ns=ready-100))
        for launch, ready, start in ((104, 115, 120), (100, 99, 120), (100, 115, 115),
                                     (100, 105, 110)):
            with self.assertRaises(RuntimeError):
                startup_times(events, launch, ready, start)

    def test_buffers_need_one_lifetime_and_activity_in_every_second(self):
        initial = [(1, 2, "M", "create"), (2, 2, "M", "buffer")]
        final = [(7*SECOND, 2, "M", "destroy")]
        moving = [(i*SECOND, 2, "M", "buffer") for i in range(1, 6)]
        self.assertEqual(commits(initial+final, SECOND, 6*SECOND, False), [])
        self.assertEqual(len(commits(initial+moving+final, SECOND, 6*SECOND, True)), 5)
        for middle, active in ((moving, False), (moving[1:], True),
                               (moving+[(6*SECOND, 3, "M", "buffer")], True)):
            with self.assertRaises(RuntimeError):
                commits(initial+middle+final, SECOND, 6*SECOND, active)

    def test_mixer_requires_enabled_rails_and_both_meter_banks(self):
        before = Image.new("RGB", (1280, 800))
        for x in (172, 484, 795, 1107):
            before.putpixel((x, 560), (99, 223, 194))
        after = before.copy()
        for x in (195, 507, 818, 1130):
            after.putpixel((x, 300), (205, 255, 50))
            after.putpixel((x, 737), (205, 255, 50))
        check_mixer("blood", True, before, after)
        after.putpixel((818, 737), (0, 0, 0))
        with self.assertRaisesRegex(RuntimeError, "stationary return"):
            check_mixer("blood", True, before, after)
        after.putpixel((484, 560), (17, 20, 24))
        with self.assertRaisesRegex(RuntimeError, "inactive Studio"):
            check_mixer("blood", True, before, after)

    def test_sum_pss_before_median_and_exclude_idle_division(self):
        roles = {"parent": dict(pss_kib=[1024, 4096, 4096], cpu_ticks=50),
                 "child": dict(pss_kib=[4096, 1024, 4096], cpu_ticks=150)}
        row = dict(client="blood", scene="worker-active", seconds=5, buffer_ns=[0]*100, processes=roles)
        costs = summarize([row], 100)["costs"]
        self.assertEqual(costs["tree"], dict(cpu_cores=.4, pss_mib=5., cpu_ms_per_buffer=20.))
        self.assertEqual(costs["parent"]["cpu_cores"], .1)
        self.assertNotIn("cpu_ms_per_buffer", summarize([dict(row, buffer_ns=[])], 100)["costs"]["tree"])

    def test_gpu_accounting_filters_pids_and_preserves_unavailable_readings(self):
        lines = ["# gpu pid type sm mem enc dec jpg ofa fb ccpm command",
                 "0 17 G 98 13 - - - - 1100 0 ignored"] + ["0 8 G - 0 - - - - 28 0 blood"]*4
        ids = {"parent": (5, 30), "child": (8, 32)}
        rows = gpu_samples(lines, ids, "child")
        self.assertEqual(rows["parent"], [])
        self.assertEqual(rows["child"], [dict(sm=None, mem=0, fb=28)]*4)
        with self.assertRaisesRegex(RuntimeError, "framebuffer"):
            gpu_samples(lines, ids, "parent")

    def test_local_allocations_handle_reuse_and_host_visible_memory(self):
        def record(t, handle, size=0, flags=0):
            return struct.pack("=5Q", t, handle, size, 0, flags)

        initial = record(1, 12, 8, 1) + record(1, 20, 64, 2) + record(2, 11, 32, 3)
        raw = initial + record(5, 11) + record(6, 11, 16, 1) + record(9, 12)
        trace = allocation_trace(raw, 3, 8)
        self.assertEqual((trace["local_start_bytes"], trace["local_end_bytes"]), (40, 24))
        self.assertEqual(trace["blocks"][2]["freed_ns"], 2)
        self.assertNotIn("handle", trace["blocks"][2])
        for invalid in (b"", raw[:-1], raw + record(9, 12), initial*2,
                        record(1, 12, 16, 2), initial + record(1, 11)):
            with self.assertRaises(RuntimeError):
                allocation_trace(invalid, 3, 8)
