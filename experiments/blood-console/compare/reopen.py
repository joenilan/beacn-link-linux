"""Repeated openings of the real Sound Map over the active, offline mixer."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import time

from PIL import ImageChops

from measure import (OUT, ROOT, SECOND, cmd, grab, pss, require, require_sandbox,
                     send, sleep_until, snapshot, start_compositor)
from renderer import HINT, NVIDIA, check_gpu, check_hint, framebuffer, renderer_info

MS = 1_000_000
PERIOD = 2 * SECOND
# Between the left drop zone and the first studio channel in both layouts.
BACKGROUND = "220 410"


def surface_events(pid):
    rows = []
    for line in (ROOT / "layers").read_text().splitlines():
        stamp, owner, generation, role, event = line.split()
        if int(owner) == pid:
            rows.append((int(stamp), int(generation), role, event))
    return rows


def check_cycle(events, mixer, opened, closed, end):
    # The first commit to the layer often sets up its size with no buffer.
    # Only commits carrying a new buffer count towards these timings.
    layer = [(ts, gen, what) for ts, gen, role, what in events if role == "L"]
    require(len(layer) >= 3 and layer[0][2] == "create" and layer[-1][2] == "destroy"
            and len({gen for _, gen, _ in layer}) == 1
            and all(what == "buffer" for _, _, what in layer[1:-1]),
            f"expected one complete layer lifetime: {layer[:2]} ... {layer[-2:]}")
    created, first, destroyed = layer[0][0], layer[1][0], layer[-1][0]
    require(opened <= created <= first < closed < destroyed < end, "layer outside click interval")
    flowing = sum(opened + 450*MS <= ts < closed - 120*MS for ts, _, _ in layer[1:-1])
    require(flowing >= 2, "no sustained Orbit drawing after fade")
    parent = [(ts, gen, what) for ts, gen, role, what in events if role == "M"]
    require(all(gen == mixer and what == "buffer" for _, gen, what in parent),
            "mixer replaced or secondary window created")
    resumed = [ts for ts, _, _ in parent if ts > destroyed]
    require(len(resumed) >= 2, "parent did not resume drawing")
    return dict(generation=layer[0][1], layer_buffers=len(layer)-2, steady_buffers=flowing,
                create_ms=round((created-opened)/MS, 3), first_buffer_ms=round((first-opened)/MS, 3),
                destroy_ms=round((destroyed-closed)/MS, 3), resumed_ms=round((resumed[0]-closed)/MS, 3))


def check_fb_intervals(events, start, closed, overlay, restored):
    first = next(t for t, _, role, kind in events if role == "L" and kind == "buffer")
    destroyed = next(t for t, _, role, kind in events if role == "L" and kind == "destroy")
    resumed = next(t for t, _, role, kind in events if role == "M" and kind == "buffer" and t > destroyed)
    require(first <= start+overlay["begin_ns"] < start+overlay["end_ns"] < closed and
            resumed <= start+restored["begin_ns"] < start+restored["end_ns"],
            "GPU samples outside visible window intervals")


def check_blood_alpha(mixer, overlay):
    # The fixed 1280x800 Orbit fixture leaves the 'Link 4 Out' heading
    # unobstructed. Its glyphs should remain visible through a dark tint.
    box = (965, 119, 1049, 133)
    a, b = (frame.crop(box).convert("L").tobytes() for frame in (mixer, overlay))
    contrast = max(a) - min(a)
    require(contrast > 150 and 0.1 < (max(b)-min(b))/contrast < 0.7
            and statistics.correlation(a, b) > 0.97, "mixer missing through Sound Map")


def mixer_id(pid):
    def walk(node):
        if node.get("pid") == pid:
            yield node
        for key in ("nodes", "floating_nodes"):
            for child in node[key]:
                yield from walk(child)
    windows = list(walk(json.loads(cmd("swaymsg", "-r", "-t", "get_tree"))))
    require(len(windows) == 1 and windows[0]["rect"] == dict(x=0, y=0, width=1280, height=800),
            f"wrong mixer geometry or count for {pid}")
    return windows[0]["id"]


def click(pointer, pos, deadline):
    sleep_until(deadline - 90*MS)
    send(pointer, pos)
    sleep_until(deadline - 35*MS)
    send(pointer, "down")
    sleep_until(deadline)
    stamp = send(pointer, "up")
    require(abs(stamp-deadline) < 30*MS, "late input")
    return stamp


def resources(pid):
    return dict(pss_kib=pss(pid), fds=len(list(Path(f"/proc/{pid}/fd").iterdir())))


def check_devices(client, lines, count, reuse, hint):
    devices = check_hint(client, lines, hint)
    shared = lines.count("LINX_MAP_SHARED")
    expected = count if reuse and client == "blood" else 0
    require(shared == expected, "wrong number of shared Sound Map devices")
    if hint and client == "blood":
        require(devices == count+1-shared, "unexpected number of device requests")
    require(not any("ui wgpu error" in line for line in lines), "wgpu validation error")
    return devices, shared


def run_client(client, run, count, background):
    home = ROOT / f"{client}-{run}"
    home.mkdir()
    env = dict(os.environ, HOME=str(home))
    for key in ("XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CONFIG_HOME"):
        env[key] = str(home / key)
        Path(env[key]).mkdir()
    args = ["/blood"] if client == "blood" else [
        "/gpui", "--benchmark", "--scene", "map-reopen", "--apps", "4",
        "--seconds", str(count*2+1)]
    log = OUT / f"{client}-{run}.log"
    with log.open("w") as output:
        proc = subprocess.Popen(args, env=env, stdout=output, stderr=subprocess.STDOUT)
    pointer = subprocess.Popen(["/probe/pointer"], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, text=True)
    try:
        require(pointer.stdout.readline().strip() == "ready", "private pointer initialization")
        send(pointer, BACKGROUND)
        for _ in range(200):
            require(proc.poll() is None, f"{client} startup failed")
            if any(role == "M" and kind == "buffer" for _, _, role, kind in surface_events(proc.pid)):
                break
            time.sleep(.02)
        else:
            raise TimeoutError("no mixer buffer")
        time.sleep(2.2)
        con = mixer_id(proc.pid)
        before = grab(OUT / f"{client}-mixer.png")
        require(ImageChops.difference(before, background).getbbox(), "empty mixer")
        events = surface_events(proc.pid)
        require(events[0][2:] == ("M", "create") and all(e[2:] == ("M", "buffer") for e in events[1:])
                and len(events) >= 10, "expected one active mixer")
        mixer = events[0][1]
        baseline = resources(proc.pid)
        if NVIDIA:
            check_gpu(proc.pid)
        records = []
        start, ticks, _ = snapshot(proc.pid)
        for i in range(count):
            at = start + i * PERIOD
            opened = click(pointer, "1094 29" if client == "rust" else "937 30", at + 150*MS)
            if NVIDIA:
                sleep_until(at + 540*MS)
                map_fb = framebuffer(proc.pid, start, at + 810*MS)
            sleep_until(at + 810*MS)
            path = OUT / f"{client}-orbit.png" if i == 0 else ROOT / "orbit.png"
            overlay = grab(path)
            diff = ImageChops.difference(before, overlay)
            # The mixer itself is moving, so a generic image difference
            # would also pass without a layer. Demand a changed header.
            require(diff.crop((0, 0, 320, 55)).getbbox() and all(
                diff.crop((x, 180, x+220, 530)).getbbox() for x in (50, 530, 1000)),
                "missing Sound Map")
            if client == "rust":
                # At this fixed size the Close glyph must be inside the
                # header. A long help line once pushed it off the viewport.
                close = overlay.crop((1197, 48, 1210, 61)).convert("L")
                require(close.getextrema()[1] >= 155, "Close control clipped")
            else:
                check_blood_alpha(before, overlay)
            closed = click(pointer, BACKGROUND, at + 1150*MS)
            if NVIDIA:
                sleep_until(at + 1460*MS)
                mixer_fb = framebuffer(proc.pid, start, at + 1730*MS)
            sleep_until(at + 1730*MS)
            restored = grab(OUT / f"{client}-restored.png")
            require(not ImageChops.difference(before, restored).crop((0, 0, 320, 55)).getbbox(),
                    "mixer header not restored")
            require(mixer_id(proc.pid) == con, "mixer container was replaced")
            sample = resources(proc.pid)
            latest = surface_events(proc.pid)
            current = latest[len(events):]
            cycle = check_cycle(current, mixer, opened, closed, time.monotonic_ns())
            if NVIDIA:
                check_fb_intervals(current, start, closed, map_fb, mixer_fb)
                cycle.update(map_fb=map_fb, mixer_fb=mixer_fb)
            records.append(dict(open_ns=opened-start, close_ns=closed-start, **cycle, **sample))
            events = latest
        sleep_until(start + count*PERIOD)
        end, last, _ = snapshot(proc.pid)
        pointer.stdin.close()
        require(pointer.wait(timeout=2) == 0, "pointer exit")
        if client == "blood":
            cmd("swaymsg", f"[con_id={con}] kill")
        require(proc.wait(timeout=5) == 0, f"{client} exit {proc.returncode}")
        final = surface_events(proc.pid)
        require(final[-1][1:] == (mixer, "M", "destroy") and
                all(e[1:] == (mixer, "M", "buffer") for e in final[len(events):-1]),
                "unexpected surface at teardown")
        require(len({r["generation"] for r in records}) == count, "reused layer lifetime")
        lines = log.read_text().splitlines()
        devices, shared = check_devices(client, lines, count, os.environ.get("LINX_BENCH_REUSE"), HINT)
        if client == "blood" and os.environ.get("LINX_BENCH_STARTUP"):
            from startup import add_timings, warm_medians
            add_timings(lines, final, records)
            print("Warm opening phase medians (ms)", warm_medians(records))
        if client == "rust":
            result = json.loads(next(l[13:] for l in lines if l.startswith("BENCH_RESULT ")))
            expected_gpu = "nvidia" if NVIDIA else "llvmpipe"
            require("render_stats" in result and result["scene"] == "map-reopen"
                    and result["apps"] == 4 and result["outputs"] == 2
                    and result["fixed_full_map"] and not result["minimal"] and not result["light"]
                    and result["map_renders"] > count and expected_gpu in result["render_stats"]["gpu"].lower(),
                    "wrong Rust fixture")
        return dict(client=client, run=run, mixer=mixer, initial=baseline, cycles=records,
                    hint_markers=devices, shared_openings=shared,
                    seconds=round((end-start)/SECOND, 4), cpu_ms=1000*(last-ticks)/os.sysconf("SC_CLK_TCK"))
    finally:
        if pointer.poll() is None:
            pointer.stdin.close()
            pointer.wait(timeout=2)
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=3)


def summary(rows):
    cycles = [c for r in rows for c in r["cycles"]]
    def median(key, group=cycles):
        return round(statistics.median(c[key] for c in group), 3)
    return dict(client=rows[0]["client"], cycles=len(cycles),
                first_buffer_ms=median("first_buffer_ms"), destroy_ms=median("destroy_ms"),
                first_open_ms=median("first_buffer_ms", [r["cycles"][0] for r in rows]),
                reopen_ms=median("first_buffer_ms", [c for r in rows for c in r["cycles"][1:]]),
                cpu_pct=round(sum(r["cpu_ms"] for r in rows)/(10*sum(r["seconds"] for r in rows)), 2),
                pss_mib_after_first=[round(r["cycles"][0]["pss_kib"]/1024, 2) for r in rows],
                pss_mib_after_last=[round(r["cycles"][-1]["pss_kib"]/1024, 2) for r in rows],
                fd_delta_after_first=[r["cycles"][-1]["fds"] - r["cycles"][0]["fds"] for r in rows])


def run(options):
    report = {"runs": [], "executables": {}, **renderer_info()}
    partial = OUT / "incomplete.json"
    for name, exe in (("rust", "/gpui"), ("blood", "/blood")):
        with open(exe, "rb") as f:
            report["executables"][name] = hashlib.file_digest(f, "sha256").hexdigest()
    background = grab(ROOT / "wall.png")
    for i in range(1, options.rounds+1):
        for client in (("rust", "blood") if i % 2 else ("blood", "rust")):
            row = run_client(client, i, options.cycles, background)
            time.sleep(.35)
            require(not ImageChops.difference(background, grab(ROOT / "empty.png")).getbbox(), "stale window")
            report["runs"].append(row)
            partial.write_text(json.dumps(report, indent=2) + "\n")
            print(i, summary([row]))
    report["summary"] = [summary([r for r in report["runs"] if r["client"] == name])
                         for name in ("rust", "blood")]
    partial.write_text(json.dumps(report, indent=2) + "\n")
    partial.replace(OUT / "results.json")
    for entry in report["summary"]:
        print(entry)
    print("PASS private Sound Map cycles", options.cycles * options.rounds * 2)


if __name__ == "__main__":
    require_sandbox()
    parser = argparse.ArgumentParser()
    parser.add_argument("suite", choices=["reopen"])
    parser.add_argument("--cycles", type=int, choices=range(2, 21), default=8)
    parser.add_argument("--rounds", type=int, choices=(1, 2), default=2)
    options = parser.parse_args()
    wm = start_compositor(dict(os.environ, LD_PRELOAD="/probe/layers.so"))
    try:
        run(options)
    finally:
        if wm.poll() is None:
            subprocess.run(["swaymsg", "exit"], capture_output=True, timeout=4)
            wm.wait(5)
