//! Random actions for the Blood engine in `engine/`, with this engine's
//! results. Both run over `engine/fake_bus.c` instead of PipeWire.
//! `engine_drive SEED CASES OPS DIR [full]` writes DIR/cases and DIR/expected.
//! Run it through `engine/run-changes.sh`: no audio or settings are touched.
use beacn_link_protocol::{
    link_bus::{Level, RouteTarget, RoutingSnapshot, SinkId, Snapshot},
    link_engine::{
        guarded::{Change, Destination, Failure, LevelChange, LevelEdit, LevelTarget},
        LinkService, Target,
    },
};
use beacn_linx_core::link::map::guarded::probe::Probe;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
    time::{Duration, Instant},
};

#[path = "support/graph_out.rs"]
mod graph_out;
use graph_out::{hex, joined};
#[path = "support/rng.rs"]
mod rng;
use rng::Rng;

unsafe extern "C" {
    fn fake_next_seed(seed: u64);
}

const OUTPUTS: [&str; 9] = [
    "linx_link_in_1", "linx_link_in_2", "linx_link_in_3", "linx_link_in_4", "alsa_speakers", "alsa_headset",
    "usb_Ärger", "alsa_hdmi", "gone",
];
const ABSENT: [&str; 3] = ["Music", "discord", "Closed app"];

fn target(r: &mut Rng) -> String {
    match r.below(7) {
        0 => "-".into(),
        1..=3 => format!("c{}", if r.one_in(12) { r.below(7) } else { 1 + r.below(4) }),
        _ => format!("d{}", if r.one_in(4) { r.below(9) } else { 4 + r.below(4) }),
    }
}
fn level(r: &mut Rng) -> String {
    match r.below(8) {
        0 => "nan,-".into(),
        1 => format!("{},{}", r.below(1700), r.below(2)),
        2..=4 => format!("-,{}", r.below(2)),
        _ => format!("{},-", r.below(1700)),
    }
}
/// A checked change is followed up, now and then only after something else.
fn ops(r: &mut Rng, count: u64) -> String {
    let mut out = vec!["T".to_owned()];
    while out.len() < count as usize {
        let ms = if r.one_in(25) { 0 } else { 9000 };
        // The window asks for something, and is then shown what came of it.
        if r.one_in(3) {
            out.push("C".into());
            out.extend((0..1 + r.below(5)).map(|_| "E".to_owned()));
            continue;
        }
        if r.one_in(6) {
            let token = *r.pick(&["", "", "one", "two", "three"]);
            let at = *r.pick(&[0, 0, 0, 900, 3100]);
            out.push(match r.below(9) {
                0 => "O".into(),
                1 | 2 => format!("Kt,{token},{},{at}", !r.one_in(5) as u8),
                3 => format!("Ks,{token},{at}"),
                4 | 5 => format!("Kr,{},{}", r.below(5), r.below(2)),
                _ => {
                    let kind = *r.pick(&[1, 1, 3, 3, 3, 6, 7, 8, 2]);
                    format!("Kh,{kind},{},{},{at}", 1 + r.below(2), if matches!(kind, 1 | 8) { 0 } else { r.below(6) })
                }
            });
            continue;
        }
        let checked = r.one_in(3);
        out.push(if checked {
            match r.below(8) {
                0..=3 => {
                    let dest = if r.one_in(4) { "s".into() } else { target(r) };
                    let dest = if dest == "c0" || dest == "c5" || dest == "c6" { "c2".into() } else { dest };
                    format!("M,{},{},{dest},{ms}", 1 + r.below(31), if r.one_in(2) { 0 } else { 1 + r.below(2) })
                }
                4 | 5 => format!("U,{ms}"),
                _ => {
                    let at = match r.below(3) {
                        0 => format!("c{}", 1 + r.below(4)),
                        1 => format!("d{}", 4 + r.below(4)),
                        _ => format!("a{}", r.below(5)),
                    };
                    let edit = if r.one_in(2) { format!("m,{}", r.below(2)) } else { format!("g,{}", r.below(5) * 250) };
                    format!("G,{at},{edit},{ms}")
                }
            }
        } else {
            match r.below(18) {
                0..=7 => "T".into(),
                8 | 9 => format!("A,{},{}", r.below(6), if r.one_in(12) { 5 } else { r.below(5) }),
                10 | 11 => format!("P,{},{}", r.below(6), target(r)),
                12 => format!("Q,{}", target(r)),
                13 => format!("R,{},{},{}", r.below(6), target(r), if r.one_in(3) { "-".into() } else { r.below(6).to_string() }),
                14 => format!("D,{}", r.below(9)),
                15 => format!("V,{},{}", if r.one_in(9) { 5 } else { 1 + r.below(4) }, level(r)),
                16 => format!("W,{},{}", r.below(6), level(r)),
                _ => format!("X,{},{}", r.below(9), level(r)),
            }
        });
        if checked {
            if r.one_in(8) {
                out.push("T".into());
            }
            out.extend((0..1 + r.below(5)).map(|_| "F".to_owned()));
            out.push("L".into());
        }
    }
    out.push("S".into());
    out.push("T".into());
    out.join(" ")
}

enum Pending {
    Nothing,
    Route(Change, bool),
    Level(LevelChange),
}
struct Drive {
    link: LinkService,
    window: Probe,
    pending: Pending,
    done: Option<Change>,
}
fn target_in(t: &str) -> Option<Target> {
    let n = || t[1..].parse::<usize>().unwrap();
    match t.as_bytes()[0] {
        b'-' => None,
        b'c' => Some(Target::Channel(n() as u8)),
        _ => Some(Target::Device(OUTPUTS[n()].into())),
    }
}
fn gain_in(t: &str) -> Option<f32> {
    match t {
        "-" => None,
        "nan" => Some(f32::NAN),
        _ => Some(t.parse::<u64>().unwrap() as f32 / 1000.),
    }
}
fn mute_in(t: &str) -> Option<bool> {
    (t != "-").then_some(t == "1")
}
fn refused(f: Failure) -> String {
    match f {
        Failure::Stale => "stale",
        Failure::Unavailable => "unavailable",
        Failure::Unchanged => "unchanged",
        Failure::Expired => "expired",
        Failure::Incomplete => "incomplete",
    }
    .into()
}

impl Drive {
    fn key(&self, t: &str) -> String {
        let n: usize = t.parse().unwrap();
        self.link.state().apps.get(n).map_or_else(|| ABSENT[n % 3].into(), |a| a.key.clone())
    }
    fn ordinary(&mut self, f: &[&str]) -> Result<(), String> {
        let n = |i: usize| f[i].parse::<usize>().unwrap();
        match f[0] {
            "T" => self.link.tick(),
            "A" => self.link.assign(&self.key(f[1]), n(2) as u8),
            "P" => self.link.place(&self.key(f[1]), target_in(f[2])),
            "Q" => self.link.place_all(target_in(f[1])),
            "R" => self.link.restore(&self.key(f[1]), target_in(f[2]), f[3].parse().ok()),
            "D" => self.link.set_default_output(OUTPUTS[n(1)]),
            "V" => self.link.set_level(n(1) as u8, gain_in(f[2]), mute_in(f[3])),
            "W" => self.link.set_app_level(&self.key(f[1]), gain_in(f[2]), mute_in(f[3])),
            "X" => self.link.set_output_level(OUTPUTS[n(1)], gain_in(f[2]), mute_in(f[3])),
            _ => {
                self.link.release();
                Ok(())
            }
        }
    }
    fn windowed(&mut self, f: &[&str]) -> String {
        let n = |i: usize| f[i].parse::<u64>().unwrap();
        let at = || Instant::now() + Duration::from_millis(f.last().unwrap().parse().unwrap());
        let all = |p: Vec<Vec<u8>>| p.iter().map(|b| hex(b)).collect::<Vec<_>>().join("+");
        match f[0] {
            "O" => {
                self.window = Probe::new(BTreeSet::from([OUTPUTS[5].to_owned()]));
                "ok".into()
            }
            "Kt" => format!("{} {}", self.window.toggle(f[1], f[2] == "1", at()) as u8, self.window.focus()),
            "Ks" => format!("{} {}", self.window.show(f[1], at()) as u8, self.window.focus()),
            "Kr" => {
                self.window.report(n(1) as u8, n(2) as u8);
                self.window.focus()
            }
            "Kh" => {
                let mut b = b"LXF1\0\0\0\0".to_vec();
                (b[4], b[5]) = (n(1) as u8, n(2) as u8);
                b.extend(n(3).to_le_bytes());
                let said = all(self.window.hear(&b, at()));
                format!("{said} {}", self.window.focus())
            }
            _ => {
                if f.len() > 1 {
                    let b: Vec<u8> = (0..44).map(|i| u8::from_str_radix(&f[1][i * 2..i * 2 + 2], 16).unwrap()).collect();
                    self.window.ask(&b);
                }
                let (frame, answers) = self.window.step(&mut self.link);
                format!("{} {}", hex(&frame), all(answers))
            }
        }
    }
    fn give_up(&mut self) {
        match std::mem::replace(&mut self.pending, Pending::Nothing) {
            Pending::Route(change, _) => self.link.reconcile_incomplete(&change),
            Pending::Level(_) => self.link.refresh_levels(),
            Pending::Nothing => {}
        }
    }
    fn begin_move(&mut self, s: &RoutingSnapshot, f: &[&str], deadline: Instant) -> Result<Change, Failure> {
        let mask: u64 = f[1].parse().unwrap();
        let apps = self.link.state().apps.iter().enumerate();
        let keys: BTreeSet<_> =
            apps.filter(|(i, _)| f[2] != "0" || mask >> i & 1 == 1).map(|(_, a)| a.key.clone()).collect();
        let dest = match f[3].as_bytes()[0] {
            b'-' => Destination::Unlink,
            b'c' => Destination::Link(f[3][1..].parse().unwrap()),
            b'd' => {
                let name = OUTPUTS[f[3][1..].parse::<usize>().unwrap()];
                let found = s.graph().outputs.iter().find(|o| o.name == name);
                Destination::Device(found.map_or(SinkId { node: 0, serial: 0 }, SinkId::from))
            }
            _ => Destination::Studio,
        };
        match f[2] {
            "2" => self.link.begin_output_switch(s, keys, dest, deadline),
            scope => self.link.begin_map_move(s, keys, scope == "1", dest, deadline),
        }
    }
    fn level(&self, f: &[&str]) -> Option<LevelTarget> {
        let n = f[1][1..].parse::<usize>().unwrap();
        let state = self.link.state();
        Some(match f[1].as_bytes()[0] {
            b'c' => LevelTarget::Send(n as u8, state.bus.levels[n - 1]),
            b'd' => {
                let o = state.outputs.iter().find(|o| o.name == OUTPUTS[n])?;
                LevelTarget::Local(SinkId::from(o), Level { known: true, volume: o.volume?, mute: o.mute })
            }
            _ => {
                let key = self.key(&f[1][1..]);
                let app = state.apps.iter().find(|a| a.key == key)?;
                let streams = app.streams.iter().map(|s| Some(((s.node, s.serial), (s.volume?, s.mute))));
                LevelTarget::App(key, streams.collect::<Option<BTreeMap<_, _>>>()?)
            }
        })
    }
    fn checked(&mut self, f: &[&str]) -> Result<&'static str, String> {
        if f[0] == "L" {
            self.give_up();
            return Ok("ok");
        }
        if f[0] == "F" {
            if matches!(self.pending, Pending::Nothing) {
                return Ok("nothing");
            }
            let s = self.link.routing_snapshot().map_err(|_| "no look")?;
            let result = match &self.pending {
                Pending::Route(c, _) => self.link.finish_map_change(c, s),
                Pending::Level(c) => self.link.finish_level_change(c, s),
                Pending::Nothing => unreachable!(),
            };
            return match result {
                Ok(false) => Ok("wait"),
                Ok(true) => {
                    if let Pending::Route(c, false) = std::mem::replace(&mut self.pending, Pending::Nothing) {
                        self.done = Some(c);
                    }
                    Ok("done")
                }
                Err(e) => {
                    self.give_up();
                    Err(refused(e))
                }
            };
        }
        if !matches!(self.pending, Pending::Nothing) {
            return Ok("busy");
        }
        let ms = f.last().unwrap().parse().unwrap();
        let s = self.link.routing_snapshot().map_err(|_| "no look")?;
        let deadline = Instant::now() + Duration::from_millis(ms);
        match f[0] {
            "M" => {
                self.pending = Pending::Route(self.begin_move(&s, f, deadline).map_err(refused)?, false);
                self.done = None;
            }
            "U" => {
                let Some(done) = self.done.take() else { return Ok("no undo") };
                self.pending = Pending::Route(self.link.begin_map_undo(done, &s, deadline).map_err(refused)?, true);
            }
            _ => {
                let Some(target) = self.level(f) else { return Ok("no level") };
                let edit =
                    if f[2] == "g" { LevelEdit::Gain(gain_in(f[3]).unwrap()) } else { LevelEdit::Mute(f[3] == "1") };
                self.pending = Pending::Level(self.link.begin_level_change(&s, target, edit, deadline).map_err(refused)?);
            }
        }
        Ok("sent")
    }
    fn state(&self) -> String {
        let placed = |t: &Option<Target>| match t {
            None => "-".into(),
            Some(Target::Channel(c)) => format!("c{c}"),
            Some(Target::Device(name)) => format!("d{}", hex(name.as_bytes())),
        };
        let s = self.link.state();
        let mut graph = Snapshot {
            status: s.bus.clone(),
            streams: s.apps.iter().flat_map(|a| a.streams.iter().cloned()).collect(),
            outputs: s.outputs.clone(),
            default_output: s.default_output.clone(),
            configured_output: None,
        };
        graph.streams.sort_by_key(|s| (s.node, s.serial));
        let mut out = format!("{}|{}", graph_out::graph(&graph, false), graph_out::apps(&s.apps));
        for a in &s.apps {
            let ids: Vec<_> = a.streams.iter().map(|s| (s.node, s.serial)).collect();
            let goal = match self.link.map_origin().observed_target(&ids) {
                None => "?".into(),
                Some(RouteTarget::FollowDefault) => "-".into(),
                Some(RouteTarget::Link(n)) => format!("c{n}"),
                Some(RouteTarget::Device(id)) => format!("{}.{}", id.node, id.serial),
            };
            let _ = write!(out, "|{} {goal}", placed(&a.pinned));
        }
        let mut held: Vec<String> =
            self.link.remembered().iter().map(|(k, c)| format!("{}:{c}", hex(k.as_bytes()))).collect();
        held.push("/".into());
        held.extend(self.link.pinned().iter().map(|(k, t)| format!("{}:{}", hex(k.as_bytes()), placed(&Some(t.clone())))));
        held.push("/".into());
        held.extend(self.link.released().iter().map(|k| hex(k.as_bytes())));
        let sent = joined(&s.beacn.published, |(name, c)| format!("{}:{c}", hex(name.as_bytes())));
        let _ = write!(out, "|{}|{} {sent}", held.join(","), s.local_output as u8);
        out
    }
}

fn digest(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn case(seed: u64, count: u64, studio: bool, full: bool) -> (String, String) {
    let mut r = Rng(seed);
    let mut remembered = BTreeMap::new();
    let mut pinned = BTreeMap::new();
    let mut released = BTreeSet::new();
    let (mut placed, keys) = (Vec::new(), ["Music", "Spiel ümlaut ♫", "Game", "discord", "mpv", "Closed app"]);
    for key in keys {
        if r.one_in(2) {
            remembered.insert(key.to_owned(), 1 + r.below(4) as u8);
        }
        if r.one_in(4) {
            let t = target(&mut r);
            if let Some(t) = target_in(&t) {
                pinned.insert(key.to_owned(), t);
            }
            placed.push(format!("{}:{t}", hex(key.as_bytes())));
        }
        if r.one_in(6) {
            released.insert(key.to_owned());
        }
    }
    let ops = ops(&mut r, count);
    let start = format!(
        "{}\t{}\t{}\t{}\t",
        studio as u8,
        joined(&remembered, |(k, c)| format!("{}:{c}", hex(k.as_bytes()))),
        placed.join(","),
        joined(&released, |k| hex(k.as_bytes())),
    );
    // Connecting already runs the first round.
    unsafe { fake_next_seed(seed) };
    let link = LinkService::connect(remembered, pinned, released).unwrap();
    assert_eq!(link.state().studio, studio, "wrong pretend Studio");
    let window = Probe::new(BTreeSet::from([OUTPUTS[5].to_owned()]));
    let mut d = Drive { link, window, pending: Pending::Nothing, done: None };
    let mut out = String::new();
    let mut done = vec![];
    for (i, op) in ops.split(' ').enumerate() {
        let mut op = op.to_owned();
        if op == "C" {
            // Its numbers come from what the window was last shown.
            d.windowed(&["E"]);
            op = format!("C,{}", hex(&d.window.random_request(&mut |n| r.below(n))));
        }
        done.push(op.clone());
        let f: Vec<&str> = op.split(',').collect();
        let inside = matches!(f[0], "C" | "E" | "O") || f[0].starts_with('K');
        if (!inside || f[0] == "O") && d.window.working() {
            d.window.interrupt(&mut d.link);
        }
        let said = if i == 0 {
            "ok".into()
        } else if inside {
            let said = d.windowed(&f);
            if full { said } else { digest(&said).to_string() }
        } else if "MUFGL".contains(f[0]) {
            d.checked(&f).map_or_else(|e| e, str::to_owned)
        } else {
            d.ordinary(&f).map_or_else(|e| format!("! {e}"), |()| "ok".into())
        };
        let offer = d.done.as_ref().map_or("-", |c| if c.can_offer_undo(&d.link) { "1" } else { "0" });
        let state = d.state();
        let _ = if full {
            writeln!(out, "{op} {said} {offer} {state}")
        } else {
            write!(out, "{said} {offer} {};", digest(&state))
        };
        if said == "! The PipeWire connection was lost." {
            break;
        }
    }
    // Its USB thread would take up to half a second to stop.
    std::mem::forget(d);
    (start + &done.join(" "), out)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| args[i].parse::<u64>().expect("engine_drive SEED CASES OPS DIR [full]");
    let (seed, cases, count, full) = (n(0), n(1), n(2), args.len() > 4);
    let studio = Path::new("/sys/bus/usb/devices/linx-pretend").exists();
    assert!(!Path::new("/dev/bus").exists() && !Path::new("/run/user").exists(), "run engine/run-changes.sh instead");
    let (mut lines, mut expected) = (String::new(), String::new());
    for i in 0..cases {
        let (line, out) = case(seed + i, count, studio, full);
        let _ = writeln!(lines, "{line}");
        let _ = writeln!(expected, "{out}");
    }
    let dir = Path::new(&args[3]);
    fs::write(dir.join("cases"), lines).unwrap();
    fs::write(dir.join("expected"), expected).unwrap();
}
