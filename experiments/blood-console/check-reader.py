"""Probe the offline LinX window on the disposable X server from check-reader.sh."""
import os
from pathlib import Path
import re
import subprocess
import time
from xml.etree import ElementTree

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

assert os.environ["PLASMA_PRIVATE_XVFB"] == "1"
assert os.environ["DISPLAY"] == ":94" and os.environ["XDG_RUNTIME_DIR"] == "/run/linx"
assert not Path("/run/user").exists() and not Path("/dev/snd").exists()
context = GLib.MainContext.default()
desktop = Atspi.get_desktop(0)
mixer = "LinX · Offline console"
overlay = "LinX · Sound Map"


def drain(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        while context.iteration(False):
            pass
        time.sleep(0.02)


def wait_for(test, description):
    end = time.monotonic() + 4
    while time.monotonic() < end:
        drain(0.08)
        result = test()
        if result:
            return result
    raise AssertionError(description)


def children(node):
    for i in range(node.get_child_count()):
        child = node.get_child_at_index(i)
        if child:
            yield child


def frames():
    return [frame for app in children(desktop) if app.get_name() == "LinX"
            for frame in children(app) if frame.get_role() == Atspi.Role.FRAME]


def expect_frames(*titles):
    def match():
        found = frames()
        if sorted(f.get_name() for f in found) == sorted(titles):
            return {f.get_name(): f for f in found}
    return wait_for(match, f"expected frames {titles}")


def walk(node):
    yield node
    for child in children(node):
        yield from walk(child)


def focused():
    return next((n for f in frames() for n in walk(f)
                 if n.get_state_set().contains(Atspi.StateType.FOCUSED)), None)


def press(*keys, title=mixer):
    subprocess.run(["/control", title, *map(str, keys)], check=True, timeout=4)
    drain(0.23)


def commands(log):
    # Dispatcher traces also contain queued and canceled copies. Count only
    # output-module commands written since this input, with SSML removed.
    for line in log:
        msg = re.search(r"Command sent to output module: \|(<speak>.*</speak>)\|", line)
        if msg:
            text = "".join(ElementTree.fromstring(msg[1]).itertext()).strip()
            yield text.removesuffix(".")


def speak(log, key, label, *details):
    log.seek(0, 2)
    press(key)
    expected = (label, *details)
    sent = []

    def matches():
        sent.extend(commands(log))
        return all(word in sent for word in expected)

    try:
        wait_for(matches, f"missing synthesis commands for {expected}")
    finally:
        print(key, sent)
    assert all(sent.count(word) == 1 for word in expected), sent
    node = focused()
    assert node and node.get_name() == label, (label, node and node.get_name())
    return node, sent


def expect_mute(node, sent, muted):
    assert node.get_role() == Atspi.Role.TOGGLE_BUTTON, node.get_role_name()
    node.clear_cache()
    state = node.get_state_set()
    assert state.contains(Atspi.StateType.PRESSED) == muted
    assert not state.contains(Atspi.StateType.CHECKED)
    # Check whole synthesis commands. "pressed" is also a substring of
    # "not pressed", and a stale opposite announcement must fail the test.
    expected = "pressed" if muted else "not pressed"
    states = (word.removeprefix("toggle button ") for word in sent)
    words = [word for word in states if word in ("pressed", "not pressed", "checked", "unchecked")]
    assert words == [expected], sent


def focus_mute(log, key, muted):
    label = "toggle button pressed" if muted else "toggle button not pressed"
    node, sent = speak(log, key, "Mute Link Out", label)
    expect_mute(node, sent, muted)


def toggle(log, key, muted):
    log.seek(0, 2)
    press(key)
    sent = []

    def changed():
        sent.extend(commands(log))
        node = focused()
        if node and node.get_name() == "Mute Link Out":
            node.clear_cache()
            if (node.get_state_set().contains(Atspi.StateType.PRESSED) == muted
                    and ("pressed" if muted else "not pressed") in sent):
                return node

    try:
        node = wait_for(changed, "missing mute state or speech after " + key)
        drain(0.25)
        sent.extend(commands(log))
    finally:
        print(key, sent)
    expect_mute(node, sent, muted)


def gain_label(db):
    return "Silent" if db == -60 else f"{db} dB"


def gain_committed(gain, db, name="Link Out"):
    gain.clear_cache()
    state = gain.get_state_set()
    if not state.contains(Atspi.StateType.FOCUSED):
        return False
    assert gain.get_name() == name and not gain.get_description()
    assert gain.get_role() == Atspi.Role.SLIDER, gain.get_role_name()
    assert gain.is_value() and state.contains(Atspi.StateType.ENABLED)
    assert not state.contains(Atspi.StateType.INDETERMINATE)
    assert (gain.get_minimum_value(), gain.get_maximum_value()) == (-60, 0)
    return gain.get_current_value() == db and Atspi.Value.get_text(gain) == gain_label(db)


def focus_gain(log, key, db, name="Link Out"):
    gain, sent = speak(log, key, name, "slider", gain_label(db))
    # The extra percentage can arrive after the expected gain command.
    drain(.15)
    sent.extend(commands(log))
    assert gain_committed(gain, db, name)
    expect_gain(sent, db)
    return gain


def expect_gain(sent, db):
    assert not any("%" in s or "percent" in s.lower() for s in sent), sent
    assert [s for s in sent if s == "Silent" or s.endswith(" dB")] == [gain_label(db)], sent


def step_gain(log, gain, key, db):
    log.seek(0, 2)
    press(key)
    sent = []

    def changed():
        sent.extend(commands(log))
        return gain_committed(gain, db) and gain_label(db) in sent

    try:
        wait_for(changed, f"{key} failed to commit and announce {db} dB before blur")
        drain(.12)
        sent.extend(commands(log))
    finally:
        print("Gain", key, sent)
    expect_gain(sent, db)


def check_map_item(panel, name, route, selected):
    nodes = [n for n in walk(panel) if n.get_role() == Atspi.Role.IMAGE and n.get_name() == name]
    assert len(nodes) == 1, (name, len(nodes))
    node = nodes[0]
    node.clear_cache()
    assert node.get_description() == route, (name, node.get_description(), route)
    state = node.get_state_set()
    assert state.contains(Atspi.StateType.SELECTABLE)
    assert state.contains(Atspi.StateType.SELECTED) == selected


def map_key(log, panel, key, name, index, volume, selected, route=None):
    route = route or f"Link In {index}"
    mark = "selected" if selected else "not selected"
    expected = f"{name}, {route}, {volume}%, {index} of 4, {mark}"
    log.seek(0, 2)
    press(key, title=overlay)
    sent = []

    def heard():
        sent.extend(commands(log))
        return expected in sent

    try:
        wait_for(heard, f"missing map announcement for {expected}")
        # Pulsing cables and meter frames continue in Orbit.
        drain(.36)
        sent.extend(commands(log))
    finally:
        print("Map", key, sent)
    # A second announcement for a previous row, selection or route is stale
    # even when the expected one also arrived.
    assert [line for line in sent if re.search(r", \d+ of 4, (?:not )?selected$", line)] == [expected], sent
    check_map_item(panel, name, route, selected)


def exercise(log):
    expect_frames(mixer)
    press("resize", 660, 470)
    press("Tab")
    wait_for(lambda: focused() is not None, "no focused control")
    # Walk by focus name so unrelated toolbar additions can precede the faders.
    for _ in range(12):
        node = focused()
        if node and node.get_name() == "Sound output":
            break
        press("Tab")
    else:
        raise AssertionError("could not tab through the mixer toolbar")
    gain = focus_gain(log, "Tab", -6)
    step_gain(log, gain, "Up", -5)
    focus_mute(log, "Tab", False)
    gain = focus_gain(log, "Shift+Tab", -5)
    step_gain(log, gain, "Down", -6)
    for key, db in (("Home", -60), ("Up", -59), ("End", 0)):
        step_gain(log, gain, key, db)
        focus_mute(log, "Tab", False)
        gain = focus_gain(log, "Shift+Tab", db)
    for db in range(-1, -7, -1):
        step_gain(log, gain, "Down", db)
    print("PASS native slider range, 11 spoken adjustments and rapid refocus with gain restored")
    focus_mute(log, "Tab", False)
    toggle(log, "space", True)
    focus_gain(log, "Tab", -14, "Link 2 Out")
    focus_mute(log, "Shift+Tab", True)
    toggle(log, "Return", False)
    focus_gain(log, "Tab", -14, "Link 2 Out")
    focus_mute(log, "Shift+Tab", False)
    print("PASS gain speech, mute and unmute speech on activation and refocus")
    for channel, db in ((2, -14), (3, -9), (4, -21)):
        focus_gain(log, "Tab", db, f"Link {channel} Out")
        press("Tab")  # Move past this channel's mute toggle.
    print("PASS all four gain sliders speak their values without percentages")
    search, _ = speak(log, "Ctrl+f", "Search apps")
    assert search.get_role() == Atspi.Role.ENTRY
    press("f")
    speak(log, "Down", "Firefox", "Playing, Link In 1, 1 of 2")
    press("Escape")
    print("PASS picker search and filtered route")
    for minimal in (False, True):
        press(290, 30)
        panel = expect_frames(mixer, overlay)[overlay]
        wait_for(lambda: any("Arrows focus an app" in n.get_name() for n in walk(panel)),
                 "missing Sound Map instructions")
        if minimal:
            button = next(n for n in walk(panel) if n.get_name() == "Minimal view")
            rect = button.get_extents(Atspi.CoordType.SCREEN)
            assert rect.width > 0 and rect.height > 0
            press(rect.x + rect.width//2, rect.y + rect.height//2, title=overlay)
            wait_for(lambda: any(n.get_name() == "Orbit view" for n in walk(panel)),
                     "could not switch to Minimal")
        for i, name in enumerate(("Firefox", "Spotify", "Discord", "Steam"), 1):
            check_map_item(panel, name, f"Link In {i}", False)
        map_key(log, panel, "Right", "Firefox", 1, 80, False)
        map_key(log, panel, "space", "Firefox", 1, 80, True)
        map_key(log, panel, "Right", "Spotify", 2, 65, False)
        map_key(log, panel, "Left", "Firefox", 1, 80, True)
        map_key(log, panel, "5", "Firefox", 1, 80, True, "Speakers")
        map_key(log, panel, "Ctrl+z", "Firefox", 1, 80, True)
        map_key(log, panel, "space", "Firefox", 1, 80, False)
        press("Escape", title=overlay)
        expect_frames(mixer)
    print("PASS Orbit and Minimal graphics, keyboard announcements, selection, move, undo and cleanup")


with Path("/tmp/log/speech-dispatcher.log").open(errors="replace") as dispatcher:
    console = subprocess.Popen(["/console"])
    exercise(dispatcher)
    press()
    assert console.wait(timeout=5) == 0
    wait_for(lambda: not any(n.get_name() == "LinX" for n in children(desktop)), "stale application")
    print("PASS clean application exit")
