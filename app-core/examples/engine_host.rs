//! One engine with a Studio that comes and goes, on a private PipeWire. The
//! Studio is engine/fake_usb.c. Started only by engine/check-graph.sh, once for
//! each engine: `engine_host rust`, `engine_host blood`.
use beacn_link_protocol::{
    encode_frame, encode_records,
    link_engine::{Control, LinkService},
    Assignment, Frame, Record,
};
use std::{
    fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};

#[path = "support/graph_out.rs"]
#[allow(dead_code)]
mod graph_out;
use graph_out::{hex, joined};
#[path = "support/private.rs"]
mod private;
use private::{desktop, play, query, until, Running};
#[path = "support/studio.rs"]
mod studio;
use studio::{plug_in, unplug};

const ONE: &str = "linx_test_primary";

/// The same rounds as `engine host`, in engine/usb_drive.blood.
fn rust() {
    let mut s = LinkService::connect(Default::default(), Default::default(), Default::default()).unwrap();
    let (mut last, mut slowest) = (String::new(), 0);
    while !fs::exists("/fake/stop").unwrap() {
        let start = Instant::now();
        s.tick().unwrap();
        slowest = slowest.max(start.elapsed().as_millis());
        let st = s.state();
        let channel = match st.control {
            Control::Absent => "absent",
            Control::Connecting => "connecting",
            Control::Connected => "connected",
            Control::Retrying => "retrying",
        };
        let pairs = |p: &[(String, u8)]| joined(p, |(n, c)| format!("{}:{c}", hex(n.as_bytes())));
        let line = format!(
            "{} {channel} {} {} {} {} {}",
            st.studio as u8,
            st.host as u8,
            joined(&st.apps, |a| format!("{}:{}", hex(a.key.as_bytes()), a.channel)),
            pairs(&st.beacn.published),
            pairs(&st.beacn.received),
            joined(&st.beacn.remote, |r| format!("{}:{}:{}", hex(r.key.as_bytes()), r.channel, r.error.is_some() as u8)),
        );
        if line != last { println!("{line}") }
        last = line;
        sleep(Duration::from_millis(50));
    }
    println!("slowest {slowest} ms");
}

fn output_of(track: &str) -> String {
    let (ports, mut from, mut found) = (query("pw-link", &["-l"]), "", Vec::new());
    for line in ports.lines() {
        if !line.starts_with(' ') {
            from = line;
        } else if let Some(to) = line.trim().strip_prefix("|-> ") {
            if from.starts_with(&format!("{track}:output_")) { found.push(to.split(':').next().unwrap().to_owned()) }
        }
    }
    found.dedup();
    found.join("+")
}
fn cpu() -> String {
    let own = fs::read_to_string("/proc/self/status").unwrap();
    let list = own.lines().find_map(|l| l.strip_prefix("Cpus_allowed_list:")).unwrap().trim();
    list.split([',', '-']).next().unwrap().to_owned()
}
/// What BEACN App answers from now on. Whole, so it is never read half written.
fn answers(text: &str) {
    fs::write("/fake/next", text).unwrap();
    fs::rename("/fake/next", "/fake/mode").unwrap();
}
fn list(items: &[(&str, u8)]) -> Vec<Record> {
    items.iter().map(|(n, c)| Record { name: n.as_bytes().to_vec(), assignment: Assignment::from_byte(*c) }).collect()
}
fn frame(items: &[(&str, u8)]) -> String { hex(&encode_frame(&Frame::Data(encode_records(&list(items)).unwrap())).unwrap()) }
fn sent(items: &[(&str, u8)]) -> bool {
    let log = fs::read_to_string("/fake/log").unwrap();
    let last = log.lines().rfind(|l| l.starts_with("write 03") && !l.contains(" 000001ac ") && !l.contains(" 000000a")).unwrap_or("").to_owned();
    last.contains(&format!(" {} ", frame(items)))
}

type Said = Arc<Mutex<Vec<String>>>;
struct Check { said: Said, count: u32, started: Instant }
impl Check {
    fn now(&self) -> Vec<String> {
        let all = self.said.lock().unwrap();
        all.last().cloned().unwrap_or_default().split(' ').map(str::to_owned).collect()
    }
    fn wait(&mut self, what: &str, ready: impl Fn(&[String]) -> bool) {
        let start = Instant::now();
        loop {
            let now = self.now();
            if now.len() == 7 && ready(&now) { break }
            assert!(start.elapsed() < Duration::from_secs(9), "timeout: {what}: {now:?}\n{}", fs::read_to_string("/fake/log").unwrap_or_default().lines().rev().take(8).collect::<Vec<_>>().join("\n"));
            sleep(Duration::from_millis(20));
        }
        self.ok(what);
    }
    fn ok(&mut self, what: &str) {
        self.count += 1;
        eprintln!("PASS {what} ({:.1} s)", self.started.elapsed().as_secs_f32());
    }
}

fn main() {
    let which = std::env::args().nth(1).unwrap();
    if which == "serve" { return rust() }
    let _desktop = desktop();
    let _a = play("Music", "track_a");
    let v = play("Voice", "track_v");
    until("two streams", || output_of("track_a") == ONE && output_of("track_v") == ONE);
    // Chosen before LinX starts, as on a PC where it was in use before.
    query("pw-metadata", &["0", "default.configured.audio.sink", r#"{"name":"linx_link_in_1"}"#, "Spa:String:JSON"]);
    fs::create_dir_all("/sys/bus/usb/devices").unwrap();
    for (name, text) in [("seed", "1\n"), ("log", ""), ("mode", "000000ac")] { fs::write(format!("/fake/{name}"), text).unwrap() }
    let (program, mode) = if which == "rust" { ("/check", "serve") } else { ("/engine", "host") };
    // One processor, so a USB wait that holds up the audio work shows.
    let mut child = Running(Command::new("taskset").args(["-c", &cpu(), program, mode]).env("LD_LIBRARY_PATH", "/fake/lib").stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap());
    let said = Said::default();
    let (out, store) = (BufReader::new(child.0.stdout.take().unwrap()), said.clone());
    let reader = std::thread::spawn(move || for line in out.lines() { store.lock().unwrap().push(line.unwrap()) });
    let mut c = Check { said, count: 0, started: Instant::now() };
    let key = |k: &str, n: u8| format!("{}:{n}", hex(k.as_bytes()));

    c.wait("no Studio", |s| s[0] == "0" && s[1] == "absent" && s[2] == "0");
    until("the LinX channels", || query("pw-cli", &["ls", "Node"]).contains("linx_link_in_4"));
    until("LinX as the output", || output_of("track_a") == "linx_link_in_1" && output_of("track_v") == "linx_link_in_1");

    plug_in(7);
    c.wait("plugged in, and BEACN App answers", |s| s[0] == "1" && s[1] == "connected" && s[2] == "1");
    until("the list", || sent(&[("Music", 1), ("Voice", 1)]));
    c.ok("the list of applications was sent");

    // The streaming PC moves Voice to Link In 3.
    answers(&frame(&[("Music", 1), ("Voice", 3)]));
    let asked = format!("{}:0", key("Voice", 3));
    c.wait("BEACN App moved Voice", |s| s[6] == asked && s[3].contains(&key("Voice", 3)));
    until("Voice on Link In 3", || output_of("track_v") == "linx_link_in_3" && output_of("track_a") == "linx_link_in_1");
    until("the new list", || sent(&[("Music", 1), ("Voice", 3)]));
    c.ok("it plays there, and the new list was sent");
    sleep(Duration::from_secs(1));
    c.wait("and it was moved only once", |s| s[6] == asked);

    // Replies go on, but there is no BEACN App behind them.
    answers("ffffffac");
    let quiet = Instant::now();
    c.wait("BEACN App closed", |s| s[1] == "connected" && s[2] == "0");
    assert!((4000..6500).contains(&quiet.elapsed().as_millis()), "{:?}", quiet.elapsed());

    // No replies at all: every read takes its full time.
    answers("quiet");
    c.wait("the streaming PC went quiet", |s| s[0] == "1" && s[1] == "retrying");
    drop(v);
    let _v = play("Voice", "track_w");
    until("a new Voice stream on Link In 3", || output_of("track_w") == "linx_link_in_3");
    c.ok("sound is still looked after meanwhile");
    c.wait("it tries again", |s| s[1] == "connecting");
    answers("000000ac");
    c.wait("and is back", |s| s[1] == "connected" && s[2] == "1");

    unplug();
    c.wait("unplugged", |s| s[0] == "0" && s[1] == "absent" && s[2] == "0");
    plug_in(8);
    c.wait("plugged in elsewhere", |s| s[0] == "1" && s[1] == "connected" && s[2] == "1");
    assert!(fs::read_to_string("/fake/log").unwrap().contains("wrap 1 /dev/bus/usb/001/008 = 0"));

    fs::write("/fake/stop", "").unwrap();
    assert!(child.0.wait().unwrap().success());
    reader.join().unwrap();
    let log = fs::read_to_string("/fake/log").unwrap();
    let count = |what: &str| log.lines().filter(|l| l.starts_with(what) && l.ends_with("= 0")).count();
    assert!(log.ends_with("release 3 = 0\nclose 1 = 0\nexit 1 = 0\n"), "left open");
    assert_eq!((count("claim 3"), count("wrap 1")), (count("release 3"), count("close 1")));
    c.ok("closing released the Studio");
    until("what it moved to return", || output_of("track_w") == ONE && !query("pw-cli", &["ls", "Node"]).contains("linx_link_in_"));
    c.ok("and the sound went back");
    let slowest: u64 = c.now()[1].parse().unwrap();
    assert!(slowest < 250, "a round took {slowest} ms");
    // The order of states, for comparison between the engines.
    let mut states: Vec<String> = c.said.lock().unwrap().iter().filter(|l| !l.starts_with("slowest")).map(|l| l.split(' ').skip(1).take(1).collect()).collect();
    states.dedup();
    println!("PASS {which}: {} checks with a pretend Studio, slowest round {slowest} ms; {}", c.count, states.join(", "));
}
