//! Runs the Rust audio bus on a private PipeWire while the Blood engine
//! watches, and compares what both see after every change. Started only by
//! engine/check-graph.sh. Never run this on a real desktop.
use beacn_link_protocol::{
    link_bus::{LinkBus, Snapshot, Stream},
    link_engine,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

#[path = "support/graph_out.rs"]
mod graph_out;

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn start(tool: &str, args: &[&str]) -> Running {
    let zero = fs::File::open("/dev/zero").unwrap();
    Running(Command::new(tool).args(args).stdin(zero).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
}
fn play(app: &str, node: &str) -> Running {
    let props = format!("{{ application.name = \"{app}\" node.name = {node} media.name = \"Söng\" state.restore-target = false state.restore-props = false }}");
    start("pw-cat", &["--playback", "--raw", "--rate", "48000", "--channels", "2", "--format", "f32", "--properties", &props, "-"])
}
fn query(tool: &str, args: &[&str]) -> String {
    let out = Command::new("timeout").args(["3", tool]).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(6), "timeout: {what}");
        sleep(Duration::from_millis(20));
    }
}

struct Watcher {
    _child: Running,
    ask: ChildStdin,
    answers: BufReader<ChildStdout>,
}
impl Watcher {
    fn start() -> Self {
        let mut child = Command::new("/engine").arg("watch").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (ask, answers) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Self { _child: Running(child), ask, answers }
    }
    fn look(&mut self) -> String {
        self.ask.write_all(b"?").unwrap();
        let mut line = String::new();
        assert!(self.answers.read_line(&mut line).unwrap() > 0, "the watcher stopped");
        line.trim_end_matches('\n').to_owned()
    }
}

struct Check {
    bus: LinkBus,
    watcher: Watcher,
    passed: u32,
}
impl Check {
    fn snapshot(&mut self) -> Snapshot {
        assert!(self.bus.maintain().unwrap());
        self.bus.snapshot().unwrap()
    }
    fn stream(&mut self, app: &str) -> Stream {
        self.snapshot().streams.into_iter().find(|s| s.app == app).unwrap()
    }
    /// The change must be visible to Rust, then both engines must agree twice
    /// in a row. Without that first part a check could pass on a stale graph.
    fn agree(&mut self, what: &str, changed: impl Fn(&Snapshot) -> bool) {
        let (start, mut same) = (Instant::now(), 0);
        while same < 2 {
            let g = self.snapshot();
            let apps = link_engine::applications(&g.streams, &BTreeMap::new());
            let sent = link_engine::records_for(&apps, &BTreeMap::new());
            let rust = format!("{}|{}|{}", graph_out::graph(&g, true), graph_out::apps(&apps), graph_out::records(&sent));
            let blood = self.watcher.look();
            same = if changed(&g) && rust == blood { same + 1 } else { 0 };
            assert!(start.elapsed() < Duration::from_secs(6), "{what} (seen by Rust: {})\nRust  {rust}\nBlood {blood}", changed(&g));
            sleep(Duration::from_millis(30));
        }
        self.passed += 1;
        eprintln!("PASS {what}");
    }
}

/// Everything a watcher could have disturbed, apart from its own client.
fn untouched() -> String {
    let nodes = query("pw-cli", &["ls", "Node"]);
    assert!(nodes.contains("linx_link_in_1") && nodes.contains("track_a"));
    format!("{nodes}{}{}", query("pw-link", &["-l", "-I"]), query("pw-metadata", &["-n", "default"]))
}

fn main() {
    for (key, value) in [("LINX_PRIVATE_GRAPH", "1"), ("XDG_RUNTIME_DIR", "/run/linx"), ("PIPEWIRE_REMOTE", "linx-m6")] {
        assert_eq!(std::env::var(key).as_deref(), Ok(value), "run engine/check-graph.sh instead");
    }
    for path in ["/dev/snd", "/dev/bus", "/run/user", "/sys/bus", "/run/linx/linx-m6"] {
        assert!(!fs::exists(path).unwrap(), "unexpected {path}");
    }
    let _server = start("pipewire", &[]);
    until("private PipeWire", || query("pw-cli", &["ls", "Node"]).contains("linx_test_secondary"));
    let _policy = start("wireplumber", &["--profile=policy"]);
    until("default output", || query("pw-metadata", &["-n", "default"]).contains("linx_test_primary"));
    let mut bus = LinkBus::open().unwrap();
    let _a = play("Music", "track_a");
    until("the first stream", || {
        bus.maintain().unwrap();
        let g = bus.snapshot().unwrap();
        g.streams.len() == 1 && g.streams[0].running && g.status.levels.iter().all(|l| l.known)
    });
    sleep(Duration::from_millis(300));
    let before = untouched();
    let mut c = Check { bus, watcher: Watcher::start(), passed: 0 };
    c.agree("channels, outputs and one playing app", |g| g.status.sinks_ready == 4 && g.outputs.len() == 6);
    for _ in 0..20 {
        c.watcher.look();
    }
    assert_eq!(before, untouched(), "watching changed the graph");
    c.passed += 1;
    eprintln!("PASS watching left every node, link and setting alone");
    let probe = Command::new("timeout").args(["10", "/probe"]).status().unwrap();
    assert!(probe.success(), "the watcher's connection could change something: {probe}");
    assert_eq!(before, untouched(), "the watcher's connection changed the graph");
    c.passed += 1;
    eprintln!("PASS PipeWire refused the watcher routing, volume, mute and default output changes");

    let b = play("Music", "track_b");
    let _v = play("Spiel ümlaut ♫", "track_v");
    c.agree("two more streams, one grouped", |g| g.streams.iter().filter(|s| s.running).count() == 3);
    let voice = c.stream("Spiel ümlaut ♫");
    c.bus.route(&voice, 2).unwrap();
    c.agree("an app moved to Link In 2", |g| g.streams.iter().any(|s| s.channel == 2 && s.target_channel == 2));
    let music = c.stream("Music");
    c.bus.route(&music, 1).unwrap();
    c.agree("one app on two outputs at once", |g| g.streams.iter().any(|s| s.channel == 1));
    c.bus.set_level(2, Some(0.4), Some(true)).unwrap();
    c.agree("channel volume and mute", |g| g.status.levels[1].mute && g.status.levels[1].volume < 0.5);
    c.bus.set_stream_level(voice.node, Some(1.25), Some(true)).unwrap();
    c.agree("app volume above 100% and mute", |g| g.streams.iter().any(|s| s.volume == Some(1250) && s.mute));
    c.bus.set_output_level("linx_test_secondary", Some(0.5), Some(true)).unwrap();
    c.agree("output volume and mute", |g| g.outputs.iter().any(|o| o.volume == Some(0.5) && o.mute));
    c.bus.set_default_output("linx_test_secondary").unwrap();
    c.agree("another default output", |g| g.default_output.as_deref() == Some("linx_test_secondary"));
    c.bus.set_default_output("linx_link_in_3").unwrap();
    c.agree("a LinX channel as the default", |g| g.default_output.as_deref() == Some("linx_link_in_3"));
    c.bus.route(&voice, 0).unwrap();
    c.agree("an app back on the default", |g| g.streams.iter().all(|s| s.node != voice.node || (s.target_channel == 0 && s.channel == 3)));
    drop(b);
    c.agree("a stream that ended", |g| g.streams.len() == 2);

    // LinX restarts: its channels vanish and return with new identities.
    let Check { bus, mut watcher, passed } = c;
    drop(bus);
    until("channels gone", || watcher.look().starts_with("B 1 1 0;"));
    eprintln!("PASS LinX closed, no channels left");
    let mut c = Check { bus: LinkBus::open().unwrap(), watcher, passed: passed + 1 };
    c.agree("LinX restarted with new channels", |g| g.status.sinks_ready == 4 && g.status.levels.iter().all(|l| l.known));
    println!("PASS {} private graph checks", c.passed);
}
