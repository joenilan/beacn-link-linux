"""The two renderer configurations must have comparable, complete evidence."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from PIL import Image

from memory import compare, load, reservations, worker_results


def fixture(hint, traced=False):
    runs = []
    for client, owner in (("blood", "child"), ("rust", "gpui")):
        for scene in ("worker-active", "worker-idle"):
            process = dict(cpu_ticks=2, pss_kib=[1024]*3, nvidia=[dict(fb=50)]*5, unmatched_threads=0)
            if traced:
                process["vulkan"] = dict(local_start_bytes=1024, local_end_bytes=1024,
                                         blocks=[dict(allocated_ns=-1, bytes=1024, flags=1)])
            runs.append(dict(scene=scene, client=client, hint_markers=int(client == "blood"),
                             seconds=5, buffer_ns=[1, 2] if scene.endswith("active") else [],
                             processes={owner: process}))
    return dict(memory_hint=hint, executables=dict(gpui="rust", blood="blood"),
                wgpu_sha256="same", nvidia_driver="driver", hz=100, runs=runs)


class Memory(unittest.TestCase):
    def test_incomplete_or_wrong_hint(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = fixture("memory")
            (root / "results.json").write_text(json.dumps(report))
            with self.assertRaisesRegex(RuntimeError, "wrong hint"):
                load(root, "default")
            report["runs"][0]["hint_markers"] = 0
            (root / "results.json").write_text(json.dumps(report))
            with self.assertRaisesRegex(RuntimeError, "unverified"):
                load(root, "memory")
            (root / "incomplete.json").touch()
            with self.assertRaisesRegex(RuntimeError, "interrupted"):
                load(root, "memory")

    def test_trace_is_excluded_from_cpu_results(self):
        report = fixture("memory", traced=True)
        with self.assertRaisesRegex(RuntimeError, "tracing mode"):
            worker_results(report, False)
        traced = worker_results(report, True)["blood-worker-active"]
        self.assertEqual(traced["local_bytes"], [dict(start=1024, end=1024, peak=1024)])
        self.assertNotIn("cpu_cores", traced)

    def test_preserve_variable_fb_and_thread_turnover_in_timing(self):
        report = fixture("default")
        child = report["runs"][1]["processes"]["child"]
        child["nvidia"][-1] = dict(fb=20)
        child["unmatched_threads"] = 1
        idle = worker_results(report, False)["blood-worker-idle"]
        self.assertEqual(idle["fb_mb"], [20, 50])
        self.assertEqual(idle["median_fb_mb"], 50)
        self.assertEqual(idle["unmatched_threads"], 1)
        self.assertEqual(idle["cpu_cores"], .004)

    def test_startup_peak_excludes_nonlocal_and_released_blocks_at_sample_start(self):
        trace = dict(local_start_bytes=16, local_end_bytes=16, blocks=[
            dict(allocated_ns=-8, bytes=8, flags=1),
            dict(allocated_ns=-7, bytes=4, flags=7, freed_ns=-2),
            dict(allocated_ns=-6, bytes=64, flags=2),
            dict(allocated_ns=-3, bytes=8, flags=7)])
        self.assertEqual(reservations(trace), dict(start=16, end=16, peak=20))
        with self.assertRaisesRegex(RuntimeError, "device-local"):
            reservations(dict(trace, local_start_bytes=20))

    def test_comparison_checks_library_and_pixels(self):
        def read(directory, hint):
            report = fixture(hint, "allocations" in directory.name)
            if directory.name.startswith("reopen"):
                report["executables"]["rust"] = report["executables"].pop("gpui")
                cycle = dict(map_fb=dict(fb=80), mixer_fb=dict(fb=40), create_ms=1, first_buffer_ms=5)
                for row in report["runs"]:
                    row["cycles"] = [cycle, cycle]
            if hint == "memory":
                report["wgpu_sha256"] = library
            return report, "digest"

        with patch("memory.load", side_effect=read), patch("memory.Image.open") as images:
            def frame(color):
                return Image.new("RGB", (1280, 800), color)
            library = "other"
            images.side_effect = [frame("black")]
            with self.assertRaisesRegex(RuntimeError, "mismatched builds"):
                compare(Path("."), "")
            library = "same"
            images.side_effect = [frame("black"), frame("gray")]
            with self.assertRaisesRegex(RuntimeError, "pixels"):
                compare(Path("."), "")
            images.side_effect = [frame("black"), frame("black")]
            self.assertTrue(compare(Path("."), "")["identical_idle_pixels"])
