"""Check the three private NVIDIA MemoryUsage runs before reporting reuse."""
import json
from pathlib import Path

from PIL import Image

from measure import require
from memory import identity, load, map_results
from reopen import check_blood_alpha
from startup import MARKS, warm_medians


def check_runs(report, mode, size):
    order = [("rust", 1), ("blood", 1)]
    if mode != "startup":
        order += [("blood", 2), ("rust", 2)]
    runs = report["runs"]
    require([(r["client"], r["run"]) for r in runs] == order, "wrong run order")
    for run in runs:
        cycles = run["cycles"]
        require(len(cycles) == size and len({c["generation"] for c in cycles}) == size,
                "different opening count or repeated layer")
        blood = run["client"] == "blood"
        shared = size if blood and mode == "reuse" else 0
        require(run.get("shared_openings", 0) == shared and
                run["hint_markers"] == (size + 1 - shared if blood else 0),
                "unexpected number of device requests or shared openings")
        for cycle in cycles:
            phases = cycle.get("startup_ns")
            require((phases is not None) == (blood and mode == "startup"),
                    "unexpected profiling mode")
            if phases is not None:
                stamps = [phases[key] for key in (*MARKS, "server")]
                require(stamps == sorted(stamps) and stamps[0] >= 0 and
                        abs(stamps[-1]/1e6 - (cycle["first_buffer_ms"]-cycle["create_ms"])) <= .0011,
                        "phase timing differs from the server interval")


def compare(root):
    result = {}
    builds = set()
    reference = None
    for mode in ("startup", "control", "reuse"):
        path = root / f"reopen-comparison-nvidia-memory-{mode}"
        report, digest = load(path, "memory")
        ids = identity(report)
        binary = ids.pop("blood")
        if reference is None:
            reference = ids
            size = len(report["runs"][0]["cycles"])
        require(reference == ids, "GPUI, driver or library changed")
        require(binary not in builds, "expected three different Blood builds")
        builds.add(binary)
        check_runs(report, mode, size)
        with Image.open(path / "blood-mixer.png") as mixer, Image.open(path / "blood-orbit.png") as orbit:
            check_blood_alpha(mixer, orbit)
        row = dict(sha256=digest, blood_sha256=binary, clients=map_results(report))
        if mode == "startup":
            row["warm_phases_ms"] = warm_medians(report["runs"][1]["cycles"])
        result[mode] = row
    independent = result["control"]["clients"]["blood"]["warm_open_ms"]
    shared = result["reuse"]["clients"]["blood"]["warm_open_ms"]
    return dict(renderer=reference, runs=result, saved_ms=round(independent-shared, 3),
                reduction_pct=round(100*(1-shared/independent), 2))


if __name__ == "__main__":
    print(json.dumps(compare(Path(__file__).resolve().parents[1] / "build"), indent=2))
