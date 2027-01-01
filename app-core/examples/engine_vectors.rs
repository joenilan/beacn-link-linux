//! Random cases for the Blood engine in `engine/`, with this engine's answers.
//! `engine_vectors SEED COUNT DIR` writes DIR/cases and DIR/expected. No audio,
//! USB or LinX settings are touched.
use beacn_link_protocol::{
    decode_frame, decode_received_records, decode_records, encode_frame, encode_records,
    link_bus::{self, RouteMatch, RouteTarget, RoutingSnapshot, SinkId, Stream},
    link_engine::{self, DesktopMove},
    session::{self, PollPolicy, PollReply, ReceivedNamePolicy},
    Assignment, Frame, Record,
};
use beacn_linx_core::{
    link,
    preferences::{Accent, AppearanceSettings, Preferences},
};
use std::collections::{BTreeMap, BTreeSet};
use std::{fmt::Write, fs, path::Path};

#[path = "support/graph_out.rs"]
mod graph_out;
use graph_out::{apps, hex, joined, records};

#[path = "support/studio.rs"]
#[allow(dead_code)]
mod studio;
#[path = "support/rng.rs"]
mod rng;
use rng::Rng;

fn channels(m: &BTreeMap<String, u8>) -> String {
    joined(m, |(k, c)| format!("{}:{c}", hex(k.as_bytes())))
}
fn streams(s: &[Stream]) -> String {
    joined(s, |s| {
        let flags = s.running as u8 | (s.info as u8) << 1 | (s.movable as u8) << 2 | (s.mute as u8) << 3;
        let volume = s.volume.map_or("-".into(), |v| v.to_string());
        let text = [&s.app, &s.binary, &s.node_name, &s.icon].map(|t| hex(t.as_bytes())).join(":");
        format!("{}:{}:{}:{flags}:{}:{}:{volume}:{text}", s.node, s.serial, s.pid, s.channel, s.target_channel)
    })
}
fn ids(m: &BTreeMap<(u32, u64), u8>) -> String {
    joined(m, |((n, s), c)| format!("{n}:{s}:{c}"))
}

const NAMES: &[&str] = &[
    "Spotify \u{266b}", "Spotify \u{266a}", "Chromium", "ELECTRON", "chromium input", "WebRTC VoiceEngine",
    "ALSA plug-in [game]", "ALSA plug-in []", "ALSA plug-in [ ]", "ALSA plug-in [ x.exe ]", "PipeWire ALSA [mpv]",
    "PipeWire ALSA [", "  Brave ", "Brave", "Discord.exe", "Discord", ".exe", "foo .exe", "A\tB", "", " ",
    "\u{3000}wide\u{3000}", "ümlaut Spiel", "\u{130}stanbul", "emoji \u{1f600}\u{200d}", "trailing   ", "Firefox", "Steam", "#", "+",
];
fn name(r: &mut Rng) -> String {
    match r.below(12) {
        0 => "long name ".repeat(r.below(12) as usize),
        1 => "é".repeat(r.below(80) as usize),
        2 => format!("Filler application {}", r.below(60)),
        _ => (*r.pick(NAMES)).to_owned(),
    }
}
fn some_streams(r: &mut Rng) -> Vec<Stream> {
    let n = if r.one_in(15) { 60 } else { r.below(9) };
    (0..n).map(|_| {
        let channel = r.below(5) as u8;
        Stream {
            node: r.below(6) as u32,
            serial: r.below(2) * 1_000_000_007_000 + r.below(60),
            pid: r.below(1 << 22),
            running: !r.one_in(4),
            info: !r.one_in(6),
            movable: !r.one_in(6),
            mute: r.one_in(2),
            channel,
            target_channel: if r.one_in(3) { r.below(5) as u8 } else { channel },
            volume: (!r.one_in(3)).then(|| r.below(1501) as u16),
            app: name(r),
            binary: name(r),
            node_name: name(r),
            icon: name(r),
            ..Default::default()
        }
    }).collect()
}
fn some_channels(r: &mut Rng, s: &[Stream]) -> BTreeMap<String, u8> {
    s.iter().filter(|_| !r.one_in(2)).map(|s| s.app_key()).collect::<Vec<_>>()
        .into_iter().map(|k| (k, 1 + r.below(4) as u8)).collect()
}
fn wire(r: &mut Rng) -> (String, String) {
    let answer = |x: Result<String, beacn_link_protocol::Error>| x.unwrap_or_else(|e| format!("! {e}"));
    let list: Vec<Record> = (0..r.below(6)).map(|_| {
        let n = if r.one_in(12) { 250 + r.below(12) } else { r.below(24) };
        let odd = r.one_in(5);
        Record {
            name: (0..n).map(|_| if odd { r.next() as u8 } else { 0x20 + r.below(95) as u8 }).collect(),
            assignment: Assignment::from_byte(if r.one_in(5) { r.next() as u8 } else { r.below(5) as u8 }),
        }
    }).collect();
    if r.one_in(5) {
        return (format!("E\t{}", records(&list)), answer(encode_records(&list).map(|b| hex(&b))));
    }
    // Start from a real message most of the time, then damage some of them.
    let mut body: Vec<u8> = list.iter()
        .filter(|r| (1..=255).contains(&r.name.len()))
        .flat_map(|r| [&[r.name.len() as u8, r.assignment.byte()][..], &r.name].concat()).collect();
    if !r.one_in(4) { body.push(0) }
    let kind = r.below(4);
    if kind >= 2 {
        let word = match r.below(8) {
            0 => *r.pick(&[0xA0000000u32, 0xA1000000, 0xA2000000, 0xAC010000, 0xACFFFFFF, 0xAC000000]),
            1 => r.next() as u32,
            2 => 0xAC000000 | r.below(1 << 24) as u32,
            _ => 0xAC000000 | body.len() as u32,
        };
        body.splice(0..0, word.to_le_bytes());
    }
    match r.below(6) {
        0 => body.truncate(r.below(body.len() as u64 + 1) as usize),
        1 => body.extend((0..r.below(40)).map(|_| r.next() as u8)),
        2 if !body.is_empty() => { let i = r.below(body.len() as u64) as usize; body[i] = r.next() as u8 }
        _ => {}
    }
    let h = hex(&body);
    match kind {
        0 => (format!("D\t{h}"), answer(decode_records(&body).map(|x| records(&x)))),
        1 => (format!("R\t{h}"), answer(decode_received_records(&body).map(|x| records(&x)))),
        2 => (format!("F\t{h}"), answer(decode_frame(&body).map(|f| match &f {
            Frame::Data(p) => format!("D {} {}", hex(p), hex(&encode_frame(&f).unwrap())),
            Frame::Control(c) => format!("C {}", c.word()),
        }))),
        _ => {
            let report = r.one_in(2);
            let policy = if report { PollPolicy::ReportRejectedMarker } else { PollPolicy::Strict };
            let out = match session::decode_poll_reply_with_policy(&body, policy) {
                Ok(PollReply::RejectedMarker { ignored_tail }) => format!("R {ignored_tail}"),
                Ok(PollReply::NoPayload { ignored_tail }) => format!("E {ignored_tail}"),
                Ok(PollReply::Records { records: x, ignored_tail }) => format!("L {ignored_tail} {} {}", records(&x),
                    joined(&x, |r| hex(&ReceivedNamePolicy::WindowsCString.for_planning(r).name))),
                Err(session::Error::Reply(e)) => format!("! {e}"),
                Err(session::Error::UnexpectedReply { word }) => format!("! unexpected reply 0x{word:08X}"),
                Err(e) => panic!("{e}"),
            };
            (format!("P\t{}\t{h}", report as u8), out)
        }
    }
}

fn rules(r: &mut Rng) -> (String, String) {
    let s = some_streams(r);
    let remembered = some_channels(r, &s);
    match r.below(4) {
        0 => {
            let intent = some_channels(r, &s);
            let a = link_engine::applications(&s, &remembered);
            let sent = link_engine::records_for(&a, &intent);
            let bytes = encode_records(&sent).map_or_else(|e| format!("! {e}"), |b| hex(&b));
            (format!("G\t{}\t{}\t{}", streams(&s), channels(&remembered), channels(&intent)),
             format!("{}|{}|{bytes}", apps(&a), records(&sent)))
        }
        1 => {
            let a = link_engine::applications(&s, &BTreeMap::new());
            let published = link_engine::records_for(&a, &BTreeMap::new());
            let mut received = published.clone();
            for x in &mut received {
                if r.one_in(2) { x.assignment = Assignment::from_byte(r.below(7) as u8) }
                if r.one_in(3) { x.name.extend([0, 0xff, 0x41]) }
            }
            if r.one_in(3) { let again = received.clone(); received.extend(again) }
            if r.one_in(3) { received.reverse() }
            let out = link_engine::remote_commands(&a, &published, &received);
            (format!("C\t{}\t{}\t{}", streams(&s), records(&published), records(&received)),
             joined(out, |(k, c)| format!("{}:{c}", hex(k.as_bytes()))))
        }
        2 => {
            let handled: BTreeMap<_, _> = s.iter().filter(|_| r.one_in(4)).map(|s| ((s.node, s.serial), 0)).collect();
            let set: BTreeSet<_> = handled.keys().copied().collect();
            let out = link_engine::pending_routes(&s, &remembered, &set);
            (format!("N\t{}\t{}\t{}", streams(&s), channels(&remembered), ids(&handled)),
             joined(out, |(s, c)| format!("{}:{}:{c}", s.node, s.serial)))
        }
        _ => {
            let (mut wrote, mut observed) = (BTreeMap::new(), BTreeMap::new());
            let (mut now, mut line, mut out) = (s, format!("M\t{}", channels(&remembered)), vec![]);
            for _ in 0..2 + r.below(6) {
                for m in link_engine::desktop_moves(&now, &remembered, &mut wrote, &mut observed) {
                    let (key, id, channel) = match m {
                        DesktopMove::Channel { key, id, channel } => (key, id, channel),
                        DesktopMove::Away { key, id } => (key, id, 0),
                    };
                    out.push(format!("{}:{}:{}:{channel}", hex(key.as_bytes()), id.0, id.1));
                }
                out.push("|".into());
                let writes: BTreeMap<_, _> = now.iter().filter(|_| r.one_in(4)).map(|s| (s.node, s.serial))
                    .collect::<Vec<_>>().into_iter().map(|id| (id, 1 + r.below(4) as u8)).collect();
                let _ = write!(line, "\t{}\t{}", streams(&now), ids(&writes));
                wrote.extend(writes);
                for s in &mut now { if r.one_in(3) { s.target_channel = r.below(5) as u8 } }
                if r.one_in(4) && !now.is_empty() { now.remove(0); }
            }
            (line, format!("{} {} {}", out.join(","), ids(&wrote), ids(&observed)))
        }
    }
}

fn settings(r: &mut Rng, dir: &Path) -> (String, String) {
    let s = some_streams(r);
    let m = some_channels(r, &s);
    let released: BTreeSet<String> = (0..r.below(4)).map(|_| name(r)).collect();
    let damage = |r: &mut Rng, text: String| -> String {
        let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        for _ in 0..r.below(3) {
            let i = r.below(lines.len() as u64) as usize;
            match r.below(6) {
                0 => lines[i].push('\r'),
                1 => { lines.remove(i); if lines.is_empty() { lines.push(String::new()) } }
                2 => lines[i] = (*r.pick(&["0\t41", "4\t41", "5\t41", "channel\t0\t41", "channel\t5\t41", "3\ta\u{e9}1", "9\t41", "2\tzz", "3\t41", "3\t", "x", "", "channel\t2\t42\tmore", "released\t-\t", "414", "ff", "2\tff", "device\t\t41"])).into(),
                3 => lines[i] = lines[i].to_uppercase(),
                4 => { let l = lines[i].clone(); lines.insert(i, l) }
                _ => { let n = lines[i].len() as u64; let mut at = r.below(n + 1) as usize;
                    while !lines[i].is_char_boundary(at) { at -= 1 }
                    lines[i].truncate(at) }
            }
        }
        lines.join("\n")
    };
    let case = |kind: &str, text: &str| format!("{kind}\t{}", hex(text.as_bytes()));
    match r.below(10) {
        0..=2 => { let t = damage(r, link::format_channels(&m));
            (case("K", &t), hex(link::format_channels(&link::parse_channels(&t)).as_bytes())) }
        3..=5 => {
            let placed = m.iter().map(|(k, c)| (k.clone(), if r.one_in(2) { link_engine::Target::Channel(*c) } else { link_engine::Target::Device(name(r)) })).collect();
            let t = damage(r, link::format_placements(&placed, &released));
            let (p, q) = link::parse_placements(&t);
            (case("L", &t), hex(link::format_placements(&p, &q).as_bytes())) }
        6..=7 => { let t = damage(r, link::format_hidden(&released));
            (case("H", &t), hex(link::format_hidden(&link::parse_hidden(&t)).as_bytes())) }
        8 => { let t = format!("linx-appearance=1\ntheme={}\nlayout={}\naccent={}\n", r.pick(&["light", "dark"]),
                r.pick(&["orbit", "minimal"]), r.pick(&["Mint", "Blue", "Violet", "Amber", "Rose"]));
            let t = if r.one_in(2) { damage(r, t) } else { t };
            let path = dir.join("appearance");
            fs::write(&path, &t).unwrap();
            let out = AppearanceSettings::load(path).map_or("-".into(), |a| { let c = a.current();
                format!("{}{}{}", c.light as u8, c.minimal as u8, Accent::ALL.iter().position(|a| *a == c.accent).unwrap()) });
            (case("A", &t), out) }
        _ => { let t = format!("linx-preferences=1\nauto-connect={}\n", r.one_in(2));
            let t = if r.one_in(2) { damage(r, t) } else { t };
            let path = dir.join("preferences");
            fs::write(&path, &t).unwrap();
            (case("O", &t), Preferences::load(path).map_or("-".into(), |(_, on)| (on as u8).to_string())) }
    }
}

/// One broken, missing, repeated or misplaced line.
fn damage(r: &mut Rng, lines: &mut Vec<String>) {
    let i = r.below(lines.len() as u64) as usize;
    match r.below(7) {
        0 => { lines.remove(i); }
        1 => { let l = lines[i].clone(); lines.push(l) }
        2 => lines.push(String::new()),
        3 => lines[i].push_str("\tmore"),
        4 => { let n = lines[i].len() as u64; lines[i].truncate(r.below(n + 1) as usize) }
        5 => lines[i] = lines[i].replacen('1', *r.pick(&["4294967296", "256", "-1", "zz", "ff", "f"]), 1),
        _ => lines.swap(0, i),
    }
}

// Snapshot text as native/link_bus.c writes it, sometimes damaged.
fn graph(r: &mut Rng) -> (String, String) {
    const LEVELS: &[&str] = &["-1.000000", "0.000000", "0.333333", "1.000000", "1.500000", "0.000500", "80.000000", "x", ""];
    let h = |t: String| hex(t.as_bytes());
    let level = |r: &mut Rng| if r.one_in(2) { format!("{:.6}", r.below(1_600_000) as f64 / 1e6) } else { (*r.pick(LEVELS)).into() };
    let error = |r: &mut Rng| if r.one_in(3) { hex(name(r).as_bytes()) } else { String::new() };
    let mut lines = vec![
        format!("bus\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", r.below(2), r.below(2), r.below(5), r.below(6) as i64 - 1, r.below(6), r.below(9), r.next(), error(r)),
        format!("out\t{}\t{}\t{}\t{}\t{}\t{}", r.below(5), r.below(6), r.below(9), r.below(2), h(name(r)), error(r)),
    ];
    for i in 1..=4 {
        lines.push(format!("level\t{i}\t{}\t{:.6}\t{}", r.below(2), r.below(1_200_000) as f64 / 1e6, r.below(2)));
    }
    for s in some_streams(r).iter().take(12) {
        lines.push(format!("stream\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            s.node, s.serial, r.below(99), s.pid, r.below(5) as i64 - 1, s.channel, r.below(2), s.target_channel, r.below(2),
            h(s.app.clone()), h(s.binary.clone()), h(name(r)), h(s.node_name.clone()), h(s.icon.clone()), level(r), r.below(2)));
    }
    lines.push(format!("default\t{}\t{}", error(r), error(r)));
    for i in 0..r.below(7) {
        let node = if r.one_in(3) { format!("linx_link_in_{}", 1 + r.below(4)) } else { name(r) };
        lines.push(format!("output\t{i}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.below(1 << 40), h(node), h(name(r)), h(name(r)), h(name(r)), r.below(90), h(name(r)), level(r), r.below(2)));
    }
    if r.one_in(3) {
        damage(r, &mut lines);
    }
    let t = lines.join("\n") + "\n";
    (format!("B\t{}", hex(t.as_bytes())), link_bus::parse(&t).map_or("!".into(), |g| graph_out::graph(&g, false)))
}

/// Which streams point and link where, with clashing identities in some.
fn routing(r: &mut Rng) -> (String, String) {
    const SINKS: &[&str] = &["linx_link_in_1", "linx_link_in_2", "speakers", "headset", "hdmi", "hdmi"];
    let id = |r: &mut Rng, i: u64| SinkId { node: 50 + if r.one_in(25) { 0 } else { i as u32 }, serial: 500 + if r.one_in(25) { 1 } else { i } };
    let sinks: Vec<SinkId> = (0..1 + r.below(6)).map(|i| id(r, i)).collect();
    let end = |r: &mut Rng| match r.below(12) {
        0 | 1 => "0\t0\t0".into(),
        2 => "2\t0\t0".into(),
        3 => format!("{}\t{}\t{}", r.below(4), r.below(2), r.below(2)),
        4 => "1\t99\t999".into(),
        _ => { let s = r.pick(&sinks); format!("1\t{}\t{}", s.node, s.serial) }
    };
    let mut lines = vec![format!("bus\t{}\t{}\t4\t0\t3\t8\t7\t", !r.one_in(20) as u8, !r.one_in(20) as u8)];
    for i in 0..r.below(5) {
        if let Some(s) = sinks.get(i as usize) {
            lines.push(format!("owned\t{}\t{}\t{}", if r.one_in(30) { r.below(6) } else { i + 1 }, s.node, s.serial));
        }
    }
    let streams: Vec<(u32, u64)> = (0..r.below(5)).map(|i| (10 + if r.one_in(25) { 0 } else { i as u32 }, if r.one_in(30) { 0 } else { 100 + i })).collect();
    for (node, serial) in &streams {
        lines.push(format!("stream\t{node}\t{serial}\t1\t2\t3\t0\t0\t0\t1\t61\t\t\t\t\t1.0\t0"));
        lines.push(format!("route\t{node}\t{serial}\t{}\t{}", end(r), end(r)));
    }
    lines.push(format!("default\t{}\t", hex(r.pick(SINKS).as_bytes())));
    for (i, s) in sinks.iter().enumerate() {
        lines.push(format!("output\t{}\t{}\t{}\t\t\t\t0\t\t1.0\t0", s.node, s.serial, hex(SINKS[i].as_bytes())));
    }
    if r.one_in(5) {
        damage(r, &mut lines);
    }
    let t = lines.join("\n") + "\n";
    let answer = RoutingSnapshot::parse(&t).map_or("!".into(), |s| {
        let sink = |id: Option<SinkId>| id.map_or("-".into(), |id| format!("{}.{}", id.node, id.serial));
        let mut goals = vec![RouteTarget::FollowDefault];
        goals.extend((0..=5).map(RouteTarget::Link));
        goals.extend(s.graph().outputs.iter().map(|o| RouteTarget::Device(SinkId::from(o))));
        let mut out = vec![sink(s.effective_default())];
        out.extend((0..=5).map(|n| sink(s.channel(n))));
        for st in &s.graph().streams {
            out.push(joined(&goals, |g| match s.compare(st.node, st.serial, *g) {
                RouteMatch::Matched => "m",
                RouteMatch::AwaitingLinks => "w",
                RouteMatch::Different => "d",
                RouteMatch::Unknown => "u",
            }.into()));
        }
        out.join(" ")
    });
    (format!("Y\t{}", hex(t.as_bytes())), answer)
}

/// The file that starts LinX at login.
fn login(r: &mut Rng) -> (String, String) {
    if r.one_in(3) {
        let lines = ["X-LinX-Autostart=1", "  X-LinX-Autostart=1\t", "X-LinX-Autostart=10", "Exec=/usr/bin/linx --studio --headless", "Exec=linx --headlessly", "# Exec=x --headless", "Exec=linx --start-hidden", "[Desktop Entry]", ""];
        let text = (0..r.below(6)).map(|_| *r.pick(&lines)).collect::<Vec<_>>().join(*r.pick(&["\n", "\r\n"]));
        let ours = text.lines().any(|l| l.trim() == "X-LinX-Autostart=1");
        let headless = ours && text.lines().any(|l| l.starts_with("Exec=") && l.contains(" --headless"));
        return (format!("I\t{}", hex(text.as_bytes())), format!("{}{}", ours as u8, headless as u8));
    }
    let word = |r: &mut Rng| -> String { (0..r.below(12)).map(|_| *r.pick(&['a', 'Z', '7', '/', '-', '_', '.', '=', '+', ':', '@', ',', ' ', '"', '`', '$', '\\', '%', 'é', '~', '\'', '♫'])).collect() };
    let program = word(r);
    let args: Vec<String> = (0..r.below(4)).map(|_| word(r)).collect();
    (format!("Z\t{}\t{}", hex(program.as_bytes()), joined(&args, |a| format!("{}:", hex(a.as_bytes())))), hex(beacn_linx_core::autostart::entry(&program, &args).as_bytes()))
}
/// One level meter over time, read through the real shared slot.
fn meter(r: &mut Rng) -> (String, String) {
    use beacn_link_protocol::metering::{Freshness, Reading, SyntheticMeter};
    let (start, mut guard, mut now, mut n) = (std::time::Instant::now(), Freshness::default(), 1000u64, 2u32);
    let (mut case, mut out) = (Vec::new(), Vec::new());
    for _ in 0..r.below(12) {
        now += *r.pick(&[0, 10, 100, 249, 250, 251, 400]);
        if r.one_in(2) { n += 2 }
        let odd = [f32::NAN, f32::INFINITY, -0.5, -0.0];
        let level = |r: &mut Rng| if r.one_in(25) { *r.pick(&odd) } else { r.below(2000) as f32 / 1000. };
        let (peak, rms) = ([level(r), level(r)], [level(r), level(r)]);
        let (gone, frames) = (r.one_in(8), !r.one_in(15) as u64);
        let mut slot = SyntheticMeter::default();
        slot.publish(Reading { sequence: n, peak, rms, frames });
        let read = if gone { None } else { slot.reader().read() };
        let bits = |v: [f32; 2]| format!("{}:{}", v[0].to_bits(), v[1].to_bits());
        case.push(format!("{now}:{}:{frames}:{}:{}", if gone { 0 } else { n }, bits(peak), bits(rms.map(|v| v.powi(2)))));
        out.push(guard.accept(read, start + std::time::Duration::from_millis(now)).map_or("-".into(), |r| format!("{}:{}:{}", r.sequence, bits(r.peak), bits(r.rms))));
    }
    (format!("V\t{}", case.join(",")), out.join(","))
}
/// A Studio's USB description, whole or damaged.
fn usb(r: &mut Rng) -> (String, String) {
    let mut d = studio::descriptors();
    for _ in 0..r.below(4) {
        // Most damage keeps whole entries, so it gets past the length checks.
        let mut starts = Vec::new();
        let mut at = 18;
        while at < d.len() && d[at] > 0 { starts.push(at); at += d[at] as usize }
        if starts.is_empty() { break }
        let i = *r.pick(&starts);
        let end = (i + d[i] as usize).min(d.len());
        match r.below(9) {
            // One more pipe on an interface, counted properly.
            8 if end - i == 9 && d[i + 1] == 4 => {
                d[i + 4] = d[i + 4].wrapping_add(1);
                d.splice(end..end, [7, 5, *r.pick(&[0x03, 0x83, 0x81, 0x02]), 2, 0, 2, 0]);
            }
            0 => { let i = r.below(d.len() as u64) as usize; d[i] = r.next() as u8 }
            1 | 2 => { let k = i + r.below((end - i) as u64) as usize; d[k] = *r.pick(&[0, 1, 2, 3, 4, 7, 9, 0x83, 0x81, 0xff]) }
            3 => { let copy = d[i..end].to_vec(); let to = *r.pick(&starts); d.splice(to..to, copy); }
            4 => { d.drain(i..end); }
            5 => { let copy = vec![2 + r.below(8) as u8, *r.pick(&[1, 3, 5, 6, 7, 11, 15, 0x24, 0x25])]; let mut copy = copy; copy.resize(copy[0] as usize, r.below(4) as u8); d.splice(i..i, copy); }
            6 => d.truncate(r.below(d.len() as u64 + 1) as usize),
            _ => { let k = r.below(d.len() as u64) as usize; d[k] ^= 1 << r.below(8) }
        }
        if d.len() >= 22 && !r.one_in(8) {
            let n = (d.len() - 18) as u16;
            d[20..22].copy_from_slice(&n.to_le_bytes());
        }
    }
    let good = beacn_link_protocol::usb_handshake::check_descriptors(&d).is_ok();
    (format!("U\t{}", hex(&d)), (good as u8).to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, seed, count, dir] = &args[..] else { panic!("usage: engine_vectors SEED COUNT DIR") };
    let (mut r, dir) = (Rng(seed.parse().unwrap()), Path::new(dir));
    let (mut cases, mut expected) = (String::new(), String::new());
    for i in 0..count.parse::<u64>().unwrap() {
        let (case, answer) = match i % 8 { 5 => usb(&mut r), 6 => login(&mut r), 7 => meter(&mut r), 0 => wire(&mut r), 1 => rules(&mut r), 2 => settings(&mut r, dir), 3 => graph(&mut r), _ => routing(&mut r) };
        cases += &case; cases.push('\n');
        expected += &answer; expected.push('\n');
    }
    fs::write(dir.join("cases"), cases).unwrap();
    fs::write(dir.join("expected"), expected).unwrap();
}
