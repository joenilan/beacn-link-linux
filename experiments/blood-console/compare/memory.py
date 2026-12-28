"""Compare finished allocation, timing and Orbit trials of one renderer build."""
import argparse
import hashlib
import json
from pathlib import Path
import statistics

from PIL import Image, ImageChops

from measure import require
from worker import summarize


def identity(report):
    binaries = report["executables"]
    return dict(gpui=binaries.get("gpui") or binaries.get("rust"), blood=binaries["blood"],
                library=report["wgpu_sha256"], driver=report["nvidia_driver"])


def load(directory, hint):
    require(not (directory / "incomplete.json").exists(), f"interrupted trial in {directory}")
    raw = (directory / "results.json").read_bytes()
    report = json.loads(raw)
    require(report["memory_hint"] == hint, "wrong hint")
    require(all(identity(report).values()), "missing renderer identity")
    require(all((r["hint_markers"] > 0) == (r["client"] == "blood") for r in report["runs"]),
            "unverified device configuration")
    return report, hashlib.sha256(raw).hexdigest()


def reservations(trace):
    # A staging block can be replaced and freed before the first sample.
    # Reconstruct the high-water mark separately from steady reservations.
    events = []
    for block in trace["blocks"]:
        if block["flags"] & 1:
            events.append((block["allocated_ns"], block["bytes"]))
            if "freed_ns" in block:
                events.append((block["freed_ns"], -block["bytes"]))
    peak = live = at_start = 0
    for stamp, delta in sorted(events):
        live += delta
        peak = max(peak, live)
        if stamp <= 0:
            at_start = live
    require(at_start == trace["local_start_bytes"], "inconsistent device-local trace")
    return dict(start=at_start, end=trace["local_end_bytes"], peak=peak)


def worker_results(report, traced):
    results = {}
    for client, owner in (("blood", "child"), ("rust", "gpui")):
        for scene in ("worker-active", "worker-idle"):
            trials = [r for r in report["runs"] if r["client"] == client and r["scene"] == scene]
            require(trials and all(bool(r["buffer_ns"]) == (scene == "worker-active") for r in trials),
                    "wrong mixer activity")
            roles = [r["processes"][owner] for r in trials]
            require(all(("vulkan" in p) == traced for p in roles), "wrong tracing mode")
            fb = [point["fb"] for p in roles for point in p["nvidia"]]
            values = dict(runs=len(trials), fb_mb=[min(fb), max(fb)], median_fb_mb=statistics.median(fb),
                          unmatched_threads=sum(p["unmatched_threads"] for r in trials
                                                for p in r["processes"].values()))
            if traced:
                values["local_bytes"] = [reservations(p["vulkan"]) for p in roles]
            else:
                row = summarize(trials, report["hz"])
                values.update(row["costs"]["tree"], buffers_per_s=row["buffers_per_s"])
            results[f"{client}-{scene}"] = values
    return results


def map_results(report):
    results = {}
    for client in ("blood", "rust"):
        runs = [r for r in report["runs"] if r["client"] == client]
        cycles = [c for r in runs for c in r["cycles"]]
        require(runs and all(len(r["cycles"]) >= 2 for r in runs), "missing warm reopens")
        warm = [c for r in runs for c in r["cycles"][1:]]
        row = dict(cycles=len(cycles), warm_cycles=len(warm),
                   warm_create_ms=statistics.median(c["create_ms"] for c in warm),
                   warm_after_create_ms=round(statistics.median(
                       c["first_buffer_ms"]-c["create_ms"] for c in warm), 3),
                   warm_open_ms=statistics.median(c["first_buffer_ms"] for c in warm))
        for field in ("map_fb", "mixer_fb"):
            fb = [c[field]["fb"] for c in cycles]
            row[field + "_mb"] = [min(fb), max(fb)]
        results[client] = row
    return results


def compare(root, suffix):
    result = {}
    reference = None
    for hint in ("default", "memory"):
        arm = result[hint] = {}
        for suite, kind in (("worker", "timing"), ("worker", "allocations"), ("reopen", "orbit")):
            prefix = f"{suite}-comparison-nvidia" + ("-allocations" if kind == "allocations" else "")
            directory = root / f"{prefix}-{hint}{suffix}"
            report, digest = load(directory, hint)
            reference = reference or identity(report)
            require(identity(report) == reference, f"mismatched builds or driver in {directory}")
            rows = map_results(report) if kind == "orbit" else worker_results(report, kind == "allocations")
            arm[kind] = dict(sha256=digest, results=rows)
            if kind == "timing":
                with Image.open(directory / "blood-worker-idle.png") as image:
                    require(image.size == (1280, 800), "unexpected idle geometry")
                    pixels = image.convert("RGB")
                if hint == "default":
                    control = pixels
                else:
                    require(not ImageChops.difference(control, pixels).getbbox(), "idle mixer pixels changed")
    for kind, count in (("timing", "runs"), ("allocations", "runs"),
                        ("orbit", "cycles"), ("orbit", "warm_cycles")):
        for key, row in result["default"][kind]["results"].items():
            require(result["memory"][kind]["results"][key][count] == row[count], "mismatched sample count")
    return dict(identity=reference, identical_idle_pixels=True, **result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", default="")
    args = parser.parse_args()
    directory = Path(__file__).resolve().parents[1] / "build"
    print(json.dumps(compare(directory, "-" + args.tag if args.tag else ""), indent=2))
