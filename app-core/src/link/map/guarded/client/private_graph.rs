//! A real worker against null sinks and silent playback in a device-free
//! mount, network and PID namespace. Run only through check-graph.sh.
use super::*;
use crate::link::{
    map::{Destination, Selection},
    Phase, PlacementStore, Target,
};
use std::{fs, path::Path, time::Duration};

mod window;

const PRIMARY: &str = "linx_test_primary";
const SECONDARY: &str = "linx_test_secondary";
const MUSIC: &str = "Music";
const VOICE: &str = "Voice";

fn isolated() {
    assert_eq!(std::env::current_exe().unwrap(), Path::new("/probe"));
    for (key, required) in [
        ("LINX_PRIVATE_GRAPH", "1"),
        ("HOME", "/tmp/home"),
        ("XDG_CONFIG_HOME", "/tmp/config"),
        ("XDG_RUNTIME_DIR", "/run/linx"),
        ("PIPEWIRE_RUNTIME_DIR", "/run/linx"),
        ("PIPEWIRE_REMOTE", "linx-m6"),
    ] {
        assert_eq!(std::env::var(key).as_deref(), Ok(required));
    }
    for name in [
        "/sys/bus",
        "/dev/snd",
        "/dev/bus",
        "/run/user",
        "/run/linx/pipewire-0",
        "/run/linx/linx-m6",
        "/tmp/config/linx",
    ] {
        assert!(!Path::new(name).try_exists().unwrap(), "unexpected {name}");
    }
}

fn until(label: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(6), "timeout: {label}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn query(tool: &str, args: &[&str]) -> String {
    let out = Command::new("timeout")
        .args(["-k", "1", "2", tool])
        .args(args)
        .output()
        .unwrap();
    if !out.status.success() {
        return String::new();
    }
    String::from_utf8(out.stdout).unwrap()
}

struct Process {
    child: Child,
    identity: (String, PathBuf),
}

impl Process {
    fn identity(child: &Child) -> Option<(String, PathBuf)> {
        let dir = PathBuf::from(format!("/proc/{}", child.id()));
        let stat = fs::read_to_string(dir.join("stat")).ok()?;
        let started = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
        Some((started.to_owned(), fs::read_link(dir.join("exe")).ok()?))
    }

    fn start(tool: &str, args: &[&str]) -> Self {
        let child = Command::new(tool)
            .args(args)
            .stdin(fs::File::open("/dev/zero").unwrap())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self::track(tool, child)
    }

    fn track(tool: &str, mut child: Child) -> Self {
        // Immediately after spawn, /proc can still show the parent's executable
        // during exec. Only record the identity once the requested image is live.
        let expected = Path::new("/usr/bin").join(tool).canonicalize().unwrap();
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("{tool} exited during startup: {status}");
            }
            if let Some(identity) = Self::identity(&child) {
                if identity.1 == expected {
                    return Self { child, identity };
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "waiting for {tool} exec"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn suspend(&self, suspended: bool) {
        assert_eq!(Self::identity(&self.child).as_ref(), Some(&self.identity));
        assert!(Command::new("kill")
            .arg(if suspended { "-STOP" } else { "-CONT" })
            .arg(self.child.id().to_string())
            .status()
            .unwrap()
            .success());
        if suspended {
            until("WirePlumber stopped", || {
                fs::read_to_string(format!("/proc/{}/status", self.child.id()))
                    .unwrap()
                    .lines()
                    .any(|s| s.starts_with("State:\tT"))
            });
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            if Self::identity(&self.child).as_ref() == Some(&self.identity) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
        }
    }
}

struct Graph {
    _streams: Vec<Process>,
    policy: Process,
    _server: Process,
}

impl Graph {
    fn stream(i: usize, app: &str) -> Process {
        let properties = format!(
            "{{ application.name = {app} node.name = m6_track_{i} \
                state.restore-target = false state.restore-props = false }}"
        );
        Process::start(
            "pw-cat",
            &[
                "--playback",
                "--raw",
                "--rate",
                "48000",
                "--channels",
                "2",
                "--format",
                "f32",
                "--properties",
                &properties,
                "-",
            ],
        )
    }

    fn start() -> Self {
        let server = Process::start("pipewire", &[]);
        until("private PipeWire", || {
            Path::new("/run/linx/linx-m6").exists()
                && query("pw-cli", &["ls", "Node"]).contains(SECONDARY)
        });
        let policy = Process::start("wireplumber", &["--profile=policy"]);
        until("WirePlumber default", || {
            query("pw-metadata", &["-n", "default"]).contains(PRIMARY)
        });
        let mut streams = Vec::new();
        for (i, app) in [MUSIC, MUSIC, VOICE].iter().enumerate() {
            streams.push(Self::stream(i, app));
        }
        links([PRIMARY; 3]);
        Self {
            _streams: streams,
            policy,
            _server: server,
        }
    }
}

// Independent port observations, including both sides of every stereo pair.
fn port_routes() -> [[String; 2]; 3] {
    let ports = query("pw-link", &["-l"]);
    let mut found: [[String; 2]; 3] = Default::default();
    let mut out = "";
    for line in ports.lines() {
        if !line.starts_with(' ') {
            out = line;
        }
        if let Some(input) = line.trim().strip_prefix("|-> ") {
            for (i, sinks) in found.iter_mut().enumerate() {
                for (sink, side) in sinks.iter_mut().zip(["FL", "FR"]) {
                    if out == format!("m6_track_{i}:output_{side}") {
                        *sink = if sink.is_empty() {
                            input
                                .strip_suffix(&format!(":playback_{side}"))
                                .unwrap_or("wrong port")
                        } else {
                            "duplicate port"
                        }
                        .to_owned();
                    }
                }
            }
        }
    }
    found
}

fn links(expected: [&str; 3]) {
    until("stereo graph links", || {
        port_routes()
            .iter()
            .zip(expected)
            .all(|(actual, sink)| actual == &[sink, sink])
    });
}

fn ready(worker: &LinkWorker) {
    until("running LinX graph", || {
        let v = worker.view_arc();
        v.phase == Phase::Running
            && v.default_output.as_deref() == Some(PRIMARY)
            && v.local_output
            && v.apps.len() == 2
            && v.apps.iter().all(|a| a.running)
            && v.apps.iter().any(|a| a.key == MUSIC && a.streams == 2)
            && v.apps.iter().any(|a| a.key == VOICE && a.streams == 1)
            && v.map.output(SECONDARY) != 0
    });
    assert!(!worker.view_arc().studio);
}

// Drive the same LXV2 and LXC1 socket pairs as the desktop. Only the
// display peer is a fixture. Bridge, queue, persistence and engine are real.
struct Peer {
    bridge: Bridge,
    client: Client,
    encoder: Encoder,
    feed: UnixDatagram,
    display: UnixDatagram,
    control: UnixDatagram,
    commands: UnixDatagram,
    revision: u64,
}

impl Peer {
    fn new(worker: &LinkWorker) -> Self {
        let (feed, display) = UnixDatagram::pair().unwrap();
        let (control, commands) = UnixDatagram::pair().unwrap();
        for socket in [&feed, &display, &control, &commands] {
            socket.set_nonblocking(true).unwrap();
        }
        let mut encoder = Encoder::for_control();
        encoder.enable_desktop();
        let mut p = Self {
            bridge: Bridge {
                shortcut: shortcut::Endpoint::default(),
                latest: worker.latest.clone(),
                tx: worker.tx.clone(),
                stop: worker.stop.clone(),
            },
            client: Client {
                desktop: true,
                ..Client::default()
            },
            encoder,
            feed,
            display,
            control,
            commands,
            revision: 0,
        };
        p.pump();
        p
    }

    fn pump(&mut self) {
        assert!(self
            .bridge
            .exchange(
                &self.feed,
                &self.control,
                &mut self.client,
                &mut self.encoder,
                Instant::now()
            )
            .unwrap());
        let mut frame = [0; 32984];
        assert!(self.display.recv(&mut frame).unwrap() >= 216);
        assert_eq!(&frame[..4], b"LXV2");
        self.revision = field(&frame, 208);
    }

    fn packet(&mut self, tag: u8) -> [u8; 44] {
        self.pump();
        let mut b = [0; 44];
        b[..4].copy_from_slice(b"LXC1");
        b[4] = tag;
        b[8..16].copy_from_slice(&(self.client.last + 1).to_le_bytes());
        b[16..24].copy_from_slice(&self.revision.to_le_bytes());
        b
    }

    fn route(&mut self, keys: &[&str], destination: Option<&str>) -> [u8; 44] {
        let mut b = self.packet(if destination.is_some() { 5 } else { 0 });
        let v = &self.client.frames.back().unwrap().1;
        b[5] = keys.len() as u8;
        b[7] = u8::from(keys.is_empty());
        if let Some(output) = destination {
            b[24..28].copy_from_slice(&v.map.output(output).to_le_bytes());
        }
        for (i, key) in keys.iter().enumerate() {
            b[28 + 4 * i..32 + 4 * i].copy_from_slice(&v.map.row(key).to_le_bytes());
        }
        b
    }

    fn submit(&mut self, b: [u8; 44]) -> u64 {
        self.commands.send(&b).unwrap();
        self.pump();
        field(&b, 8)
    }

    fn receipt(&mut self, id: u64, status: u8) -> u64 {
        let mut b = [0; 33];
        until("guarded receipt", || {
            self.pump();
            match self.commands.recv(&mut b) {
                Ok(32) => true,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => false,
                other => panic!("invalid datagram {other:?}"),
            }
        });
        assert_eq!(&b[..4], b"LXA1");
        assert_eq!(field(&b, 8), id);
        assert_eq!(b[4], status, "request {id} received status {}", b[4]);
        assert!(field(&b, 16) <= self.revision);
        field(&b, 24)
    }

    fn send(&mut self, b: [u8; 44], status: u8) -> u64 {
        let id = self.submit(b);
        self.receipt(id, status)
    }

    fn move_to(&mut self, keys: &[&str], output: Option<&str>, status: u8) -> u64 {
        let b = self.route(keys, output);
        let undo = self.send(b, status);
        assert_eq!(undo, if status == 0 { field(&b, 8) } else { 0 });
        undo
    }

    fn desktop(&mut self, tag: u8, status: u8) {
        let b = self.packet(tag);
        assert_eq!(self.send(b, status), 0);
    }

    fn level_packet(&mut self, tag: u8, value: u8) -> [u8; 44] {
        let mut b = self.packet(tag);
        b[5] = value;
        let v = &self.client.frames.back().unwrap().1;
        let id = if tag < 19 {
            v.map.output(PRIMARY)
        } else {
            v.map.row(MUSIC)
        };
        b[24..28].copy_from_slice(&id.to_le_bytes());
        b
    }

    fn level(&mut self, tag: u8, value: u8) -> u64 {
        let b = self.level_packet(tag, value);
        self.send(b, 0)
    }

    fn undo(&mut self, change: u64, status: u8) {
        let mut b = self.packet(8);
        b[16..24].copy_from_slice(&change.to_le_bytes());
        b[28..36].copy_from_slice(&self.revision.to_le_bytes());
        assert_eq!(self.send(b, status), 0);
    }
}

fn persisted(keys: &[&str]) {
    let (pins, released) = PlacementStore::user().load();
    assert_eq!(
        pins,
        keys.iter()
            .map(|k| (k.to_string(), Target::Device(SECONDARY.into())))
            .collect()
    );
    assert!(released.is_empty());
}

fn group_and_default(worker: &LinkWorker, p: &mut Peer) {
    let change = p.move_to(&[MUSIC, VOICE], Some(SECONDARY), 0);
    assert_eq!(change, 1);
    links([SECONDARY; 3]);
    persisted(&[MUSIC, VOICE]);
    p.undo(change, 0);
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS multi-stream move, persistence and undo");

    for tag in [1, 2, 3, 4, 7] {
        let mut cmd = p.route(&[VOICE], None);
        cmd[4] = tag;
        assert_eq!(p.send(cmd, 6), 0);
    }
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS unavailable Link 1-4 and Studio refused without hardware");

    p.move_to(&[VOICE], Some(SECONDARY), 0);
    links([PRIMARY, PRIMARY, SECONDARY]);
    let all = p.move_to(&[], Some(SECONDARY), 0);
    links([SECONDARY; 3]);
    assert_eq!(worker.view_arc().default_output.as_deref(), Some(SECONDARY));
    persisted(&[]);
    p.undo(all, 0);
    links([PRIMARY, PRIMARY, SECONDARY]);
    assert_eq!(worker.view_arc().default_output.as_deref(), Some(PRIMARY));
    persisted(&[VOICE]);
    p.move_to(&[VOICE], None, 0);
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS Everything, effective default, pinned device restoration and unlink");
}

// A second client in the device-free namespace plays the role of the desktop
// mixer. Its writes bypass LinX, including the test-only metadata counter.
fn desktop_target(worker: &LinkWorker, app: &str, output: &str) {
    let v = worker.view_arc();
    let [(node, _)] = v.map.apps[app].streams.as_slice() else {
        panic!("fixture must address exactly one stream");
    };
    let serial = v.map.outputs[output].object.1;
    let status = Command::new("timeout")
        .args([
            "2",
            "pw-metadata",
            "-n",
            "default",
            &node.to_string(),
            "target.object",
            &serial.to_string(),
            "Spa:Id",
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    until("external metadata and links observed", || {
        let current = worker.view_arc();
        current.map.origin != v.map.origin && current.map.observed_target(app).is_some()
    });
}

fn competing_move(worker: &LinkWorker, p: &mut Peer) {
    let change = p.move_to(&[MUSIC, VOICE], Some(SECONDARY), 0);
    links([SECONDARY; 3]);
    let held = p.route(&[MUSIC, VOICE], None);
    let before = metadata_calls();
    desktop_target(worker, VOICE, PRIMARY);
    links([SECONDARY, SECONDARY, PRIMARY]);
    let v = worker.view_arc();
    let voice = v.apps.iter().find(|a| a.key == VOICE).unwrap();
    let shown = crate::link::monitor::placement(&v, voice);
    assert_eq!(shown, (0, Some(PRIMARY)));
    assert_eq!(v.guarded_undo, None);
    assert_eq!(p.send(held, 2), 0);
    p.undo(change, 5);
    thread::sleep(Duration::from_millis(1100));
    links([SECONDARY, SECONDARY, PRIMARY]);
    assert_eq!(metadata_calls(), before);
    persisted(&[MUSIC, VOICE]);
    p.move_to(&[MUSIC, VOICE], None, 0);
    links([PRIMARY; 3]);
    persisted(&[]);

    // An external change outside the scope of a Music-only move must
    // survive its undo and must not disable that undo.
    let music = p.move_to(&[MUSIC], Some(SECONDARY), 0);
    desktop_target(worker, VOICE, SECONDARY);
    links([SECONDARY; 3]);
    assert_eq!(worker.view_arc().guarded_undo, Some(music));
    p.undo(music, 0);
    links([PRIMARY, PRIMARY, SECONDARY]);
    persisted(&[]);
    p.move_to(&[VOICE], None, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS external reassignment, stale group drop and undo refused");
}

fn stream_membership(worker: &LinkWorker, p: &mut Peer) {
    let mut stale = p.level_packet(19, 25);
    let original = worker.view_arc().map.row(VOICE);
    stale[24..28].copy_from_slice(&original.to_le_bytes());
    let extra = Graph::stream(3, VOICE);
    until("second Voice stream ready", || {
        let v = worker.view_arc();
        v.map.apps[VOICE].streams.len() == 2 && v.map.levels_known(VOICE)
    });
    let pair = worker.view_arc().map.row(VOICE);
    assert_ne!(pair, original);
    assert_eq!(p.send(stale, 2), 0);
    let mut current = p.level_packet(19, 65);
    current[24..28].copy_from_slice(&pair.to_le_bytes());
    assert_eq!(p.send(current, 0), 0);
    let v = worker.view_arc();
    for id in &v.map.apps[VOICE].streams {
        assert_eq!(v.map.stream_levels[id], (650, false));
    }
    drop(extra);
    until("Voice stream removed", || {
        worker.view_arc().map.apps[VOICE].streams.len() == 1
    });
    let single = worker.view_arc().map.row(VOICE);
    assert_ne!(single, pair);
    assert_ne!(single, original);
    let mut reset = p.level_packet(19, 100);
    reset[24..28].copy_from_slice(&single.to_le_bytes());
    assert_eq!(p.send(reset, 0), 0);
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS stream join rejects old level proposal, both members update, removal retires group ID");
}

fn mixer(worker: &LinkWorker, p: &mut Peer) {
    let undo = p.move_to(&[VOICE], Some(SECONDARY), 0);
    // Hold the client delivery until the ordinary GPUI command path has
    // superseded the worker's first confirmed publication on both streams.
    let edit = p.level_packet(19, 35);
    let request = p.submit(edit);
    let music_at = |gain| {
        let v = worker.view_arc();
        let streams = &v.map.apps[MUSIC].streams;
        streams.len() == 2
            && streams
                .iter()
                .all(|id| v.map.stream_levels.get(id) == Some(&(gain, false)))
    };
    until("guarded gain publication", || music_at(350));
    worker
        .send(LinkCommand::AppLevel {
            key: MUSIC.into(),
            volume: Some(0.75),
            mute: None,
        })
        .unwrap();
    until("GPUI gain publication", || music_at(750));
    assert_eq!(p.receipt(request, 3), undo);
    assert!(music_at(750));
    assert_eq!(worker.view_arc().guarded_undo, Some(undo));
    eprintln!("PASS competing GPUI edit wins over delayed mixer receipt and preserves route undo");
    for (tag, value) in [(19, 45), (20, 1), (17, 0), (18, 1)] {
        assert_eq!(p.level(tag, value), undo, "mixer tag {tag}");
    }
    let v = worker.view_arc();
    assert!(v.output_mute && v.output_volume == Some(0.0));
    assert_eq!(v.map.stream_levels.len(), 3);
    for id in &v.map.apps[MUSIC].streams {
        assert_eq!(v.map.stream_levels[id], (450, true));
    }
    persisted(&[VOICE]);
    for (tag, value) in [(18, 0), (17, 60), (20, 0), (19, 100)] {
        assert_eq!(p.level(tag, value), undo);
    }
    p.undo(undo, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS two-stream gain and mute, local silent stop, route undo preserved");
}

fn delay_and_deadline(worker: &LinkWorker, graph: &Graph, p: &mut Peer) {
    let v = worker.view_arc();
    let check = v
        .capture_map_drop(
            0,
            Selection::Everything,
            Destination::Output(v.map.output(SECONDARY)),
        )
        .unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    worker
        .send(LinkCommand::GuardedMap(Request {
            action: Action::Move(Box::new(check)),
            id: 1,
            reply: Reply::Direct(tx),
            deadline: Instant::now(),
        }))
        .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(1)).unwrap().status,
        Status::Rejected(Rejection::Expired)
    );
    links([PRIMARY; 3]);

    graph.policy.suspend(true);
    let b = p.route(&[MUSIC], Some(SECONDARY));
    let id = p.submit(b);
    thread::sleep(Duration::from_millis(120));
    p.pump();
    assert_eq!(
        p.commands.recv(&mut [0; 32]).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    persisted(&[]);
    let busy = p.route(&[VOICE], Some(SECONDARY));
    assert_eq!(p.send(busy, 7), 0);
    graph.policy.suspend(false);
    let undo = p.receipt(id, 0);
    links([SECONDARY, SECONDARY, PRIMARY]);
    p.undo(undo, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS expired request, delayed session manager, busy and confirmed undo");

    graph.policy.suspend(true);
    p.move_to(&[VOICE], Some(SECONDARY), 3);
    persisted(&[]);
    assert_eq!(worker.view_arc().guarded_undo, None);
    graph.policy.suspend(false);
    // Already submitted before timeout. The late change must stay unsaved.
    links([PRIMARY, PRIMARY, SECONDARY]);
    thread::sleep(Duration::from_millis(630));
    persisted(&[]);
    p.move_to(&[VOICE], None, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS timeout, observed late links, no late save or undo");
}

fn metadata_calls() -> u32 {
    unsafe extern "C" {
        fn lb_test_guarded_calls() -> u32;
    }
    // SAFETY: test-only atomic counter. Querying the metadata owner itself
    // would block while WirePlumber is stopped.
    unsafe { lb_test_guarded_calls() }
}

fn partial(worker: &LinkWorker, p: &mut Peer) {
    unsafe extern "C" {
        fn lb_test_fail_guarded_property(nth: u32);
    }
    for nth in [1, 2] {
        let before = metadata_calls();
        // SAFETY: the fault-only build has one isolated worker. The C hook
        // counts down atomically on its real guarded metadata calls.
        unsafe { lb_test_fail_guarded_property(nth) };
        p.move_to(&[MUSIC, VOICE], Some(SECONDARY), 3);
        assert_eq!(worker.view_arc().guarded_undo, None);
        let expected = (nth - 1) as usize;
        let matches = || {
            let routes = port_routes();
            let count = |name: &str| {
                routes
                    .iter()
                    .filter(|r| r.as_slice() == [name, name])
                    .count()
            };
            count(SECONDARY) == expected && count(PRIMARY) == 3 - expected
        };
        until("partial group readback", matches);
        // Allow two maintenance ticks. A blind replay would move the group.
        thread::sleep(Duration::from_millis(1100));
        assert!(matches());
        assert_eq!(metadata_calls() - before, nth);
        persisted(&[]);
    }
    p.move_to(&[], None, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS first and second property failures, no automatic resubmission");
}

fn save_failure(worker: &LinkWorker, p: &mut Peer) {
    // Collide only with the private store's temporary file. Preserve its
    // existing contents to check the error and subsequent atomic replace.
    let path = PlacementStore::user().path.unwrap();
    let blocker = path.with_file_name(format!(".placements-{}", std::process::id()));
    fs::create_dir(&blocker).unwrap();
    p.move_to(&[VOICE], Some(SECONDARY), 8);
    links([PRIMARY, PRIMARY, SECONDARY]);
    persisted(&[]);
    let v = worker.view_arc();
    assert_eq!(v.guarded_undo, None);
    assert!(v.message.as_deref().unwrap().contains("save placements"));
    fs::remove_dir(blocker).unwrap();
    p.move_to(&[MUSIC], Some(SECONDARY), 0);
    persisted(&[MUSIC, VOICE]);
    assert!(
        worker.view_arc().message.is_none(),
        "stale save warning after successful retry"
    );
    p.move_to(&[], None, 0);
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS confirmed graph with failed save, later durable recovery");
}

fn pending_move(worker: &LinkWorker, graph: &Graph, p: &mut Peer) -> u64 {
    graph.policy.suspend(true);
    let command = p.route(&[MUSIC], Some(SECONDARY));
    let old = p.submit(command);
    // A subsequent read on this worker proves it has dequeued the write.
    let check = worker.view_arc().capture_route_packet(&command).unwrap();
    let before = worker
        .observe_map_drop(check)
        .unwrap()
        .recv_timeout(Duration::from_millis(300))
        .unwrap()
        .unwrap();
    assert!(!before.all_matched());
    old
}

fn reopen(worker: &LinkWorker, graph: &Graph, mut p: Peer) -> Peer {
    let old = pending_move(worker, graph, &mut p);
    drop(p);
    let mut fresh = Peer::new(worker);
    let other = fresh.route(&[VOICE], Some(SECONDARY));
    assert_eq!(field(&other, 8), 1);
    assert_eq!(fresh.send(other, 7), 0);
    graph.policy.suspend(false);
    links([SECONDARY, SECONDARY, PRIMARY]);
    until("orphaned write reconciliation", || {
        worker
            .view_arc()
            .apps
            .iter()
            .any(|a| a.key == MUSIC && a.pinned.is_some())
    });
    persisted(&[MUSIC]);
    fresh.undo(old, 5);
    let undo = fresh.move_to(&[MUSIC], None, 0);
    assert_eq!(undo, 3);
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS console replacement mid-write, busy, sequence restart and old undo refusal");
    fresh
}

fn reconnect(worker: &LinkWorker, mut p: Peer, graph: Graph) -> Graph {
    let epoch = worker.view_arc().graph_epoch;
    let stale = worker
        .view_arc()
        .capture_map_drop(
            0,
            Selection::Everything,
            Destination::Output(worker.view_arc().map.output(SECONDARY)),
        )
        .unwrap();
    p.desktop(21, 0);
    assert_eq!(worker.view_arc().phase, Phase::Paused);
    drop(graph);
    p.desktop(22, 3);
    assert_eq!(worker.view_arc().phase, Phase::Retrying);
    let graph = Graph::start();
    p.desktop(22, 0);
    ready(worker);
    assert_eq!(worker.view_arc().graph_epoch, epoch + 1);
    assert_eq!(
        worker
            .request_map_move(2, stale)
            .unwrap()
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .status,
        Status::Rejected(Rejection::StaleGraph)
    );
    links([PRIMARY; 3]);
    eprintln!("PASS guarded Pause, failed Connect and Retry on a new graph");
    let interrupted = pending_move(worker, &graph, &mut p);
    drop(graph);
    assert_eq!(p.receipt(interrupted, 3), 0);
    until("retry after service loss", || {
        worker.view_arc().phase == Phase::Retrying
    });
    assert!(worker.view_arc().apps.is_empty());
    assert_eq!(worker.view_arc().guarded_undo, None);
    persisted(&[]);
    let restored = Graph::start();
    ready(worker);
    assert_eq!(worker.view_arc().graph_epoch, epoch + 2);
    p.undo(interrupted, 5);
    links([PRIMARY; 3]);
    persisted(&[]);
    let change = p.move_to(&[MUSIC], Some(SECONDARY), 0);
    links([SECONDARY, SECONDARY, PRIMARY]);
    p.undo(change, 0);
    links([PRIMARY; 3]);
    eprintln!("PASS service loss mid-write, no replay, automatic reconnect and fresh route");
    restored
}

fn map_input(args: &[&str]) -> bool {
    Command::new("/tmp/control")
        .arg("Sound Map")
        .args(args)
        .status()
        .unwrap()
        .success()
}

fn open_map(worker: &LinkWorker) {
    until("Blood shortcut handshake", || {
        worker.toggle_blood_map(&mut None)
    });
    until("Blood Sound Map", || map_input(&["motion", "10", "10"]));
    thread::sleep(Duration::from_millis(350));
    assert!(worker.blood_map_active());
}

fn app_gestures(worker: &LinkWorker) {
    assert_eq!(worker.view_arc().apps[0].key, MUSIC);
    for (button, volume, muted) in [
        ("5", 950, false),
        ("2", 950, true),
        ("2", 950, false),
        ("4", 1000, false),
    ] {
        let previous = worker.view_arc().map.stream_levels.clone();
        assert!(map_input(&["953", "349", button]));
        until(&format!("Music gesture button {button}"), || {
            let v = worker.view_arc();
            v.map.apps[MUSIC].streams.iter().all(|id| {
                v.map
                    .stream_levels
                    .get(id)
                    .is_some_and(|level| previous.get(id) != Some(level))
            })
        });
        let v = worker.view_arc();
        assert_eq!(v.map.apps[MUSIC].streams.len(), 2);
        for id in &v.map.apps[MUSIC].streams {
            assert_eq!(v.map.stream_levels[id], (volume, muted), "button {button}");
        }
        assert_eq!(
            v.map.stream_levels[&v.map.apps[VOICE].streams[0]],
            (1000, false)
        );
        assert_eq!(v.guarded_undo, None);
    }
    links([PRIMARY; 3]);
    persisted(&[]);
    eprintln!("PASS wheel and middle click edit both Music streams and leave Voice alone");
}

fn shortcut_during_drag(worker: &LinkWorker, graph: &Graph) {
    // Orbit at 1280x800. First chip on the upper local output, dragged
    // onto the lower local output. Repeat the exact gesture after cancel.
    let drag = || {
        open_map(worker);
        assert_eq!(worker.view_arc().apps[0].key, MUSIC);
        assert!(map_input(&["hold", "953", "349"]));
        assert!(map_input(&["motion", "1049", "606"]));
        thread::sleep(Duration::from_millis(120));
    };
    let dismiss = || {
        assert!(worker.toggle_blood_map(&mut None));
        until("shortcut closed overlay", || !worker.blood_map_active());
    };
    let before = metadata_calls();
    drag();
    dismiss();
    // Release only after the captured window is gone.
    assert!(Command::new("/tmp/control")
        .args(["LinX", "release"])
        .status()
        .unwrap()
        .success());
    links([PRIMARY; 3]);
    persisted(&[]);
    assert_eq!(worker.view_arc().guarded_undo, None);

    drag();
    assert_eq!(metadata_calls(), before, "canceled drag emitted metadata");
    graph.policy.suspend(true);
    assert!(map_input(&["release"]));
    until("drag submission", || metadata_calls() > before);
    assert_eq!(worker.view_arc().guarded_undo, None);
    dismiss();
    persisted(&[]);
    graph.policy.suspend(false);
    until("hidden confirmation", || {
        worker.view_arc().guarded_undo.is_some()
    });
    links([SECONDARY, SECONDARY, PRIMARY]);
    persisted(&[MUSIC]);
    open_map(worker);
    assert!(map_input(&["Ctrl+z"]));
    until("reopened undo", || worker.view_arc().guarded_undo.is_none());
    links([PRIMARY; 3]);
    persisted(&[]);
    dismiss();
    eprintln!("PASS shortcut cancels drag, pending move completes hidden, reopened undo");
}

fn replace_console(worker: &mut LinkWorker, graph: &Graph) {
    let epoch = worker.view_arc().graph_epoch;
    open_map(worker);
    let before = metadata_calls();
    graph.policy.suspend(true);
    assert!(map_input(&["Shift+6"]));
    until("default submitted", || metadata_calls() > before);
    assert!(worker.toggle_blood_map(&mut None));
    until("shortcut dismissal", || !worker.blood_map_active());
    // The console is the only LinX surface left. Send WM_DELETE_WINDOW
    // and wait for the bridge to reap this child before replacing it.
    assert!(Command::new("/tmp/control")
        .arg("LinX")
        .status()
        .unwrap()
        .success());
    until("companion retired", || {
        worker.blood_console_ready().is_none()
            && worker
                .monitor
                .as_ref()
                .is_some_and(|(task, _)| task.is_finished())
    });
    assert_eq!(worker.view_arc().guarded_undo, None);
    assert!(worker.start_blood_control(&Default::default(), None));
    graph.policy.suspend(false);
    links([SECONDARY; 3]);
    until("old submission reconciled", || {
        let v = worker.view_arc();
        v.default_output.as_deref() == Some(SECONDARY) && v.guarded_undo.is_some()
    });
    open_map(worker);
    // Replacement has no matching receipt, even though the worker finished
    // the previous client's request. The first new request must still be 1.
    let calls = metadata_calls();
    assert!(map_input(&["Ctrl+z"]));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(metadata_calls(), calls);
    links([SECONDARY; 3]);
    assert_eq!(
        crate::link::monitor::layout(&worker.view_arc()).banks[0].devices,
        [SECONDARY, PRIMARY]
    );
    assert!(map_input(&["Shift+6"]));
    until("new console sequence one", || {
        let v = worker.view_arc();
        v.default_output.as_deref() == Some(PRIMARY) && v.guarded_undo == Some(1)
    });
    links([PRIMARY; 3]);
    persisted(&[]);
    assert_eq!(worker.view_arc().graph_epoch, epoch);
    assert!(map_input(&["Escape"]));
    until("final map closed", || !worker.blood_map_active());
    eprintln!(
        "PASS actual Blood console replacement during write, no inherited undo, sequence one"
    );
}

fn blood_window(worker: &mut LinkWorker, graph: &Graph) -> Process {
    assert_eq!(std::env::var("DISPLAY").as_deref(), Ok(":93"));
    let display = Process::start(
        "Xvfb",
        &[
            ":93",
            "-screen",
            "0",
            "1280x800x24",
            "-nolisten",
            "tcp",
            "-noreset",
            "-extension",
            "GLX",
            "-ac",
        ],
    );
    until("private display", || {
        query("xdpyinfo", &[]).contains("1280x800")
    });
    assert!(worker.start_blood_control(&Default::default(), None));
    open_map(worker);
    assert_eq!(
        crate::link::monitor::layout(&worker.view_arc()).banks[0].devices,
        [PRIMARY, SECONDARY]
    );
    app_gestures(worker);
    assert!(map_input(&["Shift+6"]));
    until("Blood Everything confirmation", || {
        let v = worker.view_arc();
        v.default_output.as_deref() == Some(SECONDARY) && v.guarded_undo.is_some()
    });
    links([SECONDARY; 3]);
    // Give the companion time to consume both the display and its receipt.
    thread::sleep(Duration::from_millis(150));
    assert!(map_input(&["Ctrl+z"]));
    until("Blood undo confirmation", || {
        let v = worker.view_arc();
        v.default_output.as_deref() == Some(PRIMARY) && v.guarded_undo.is_none()
    });
    links([PRIMARY; 3]);
    persisted(&[]);
    assert!(map_input(&["Escape"]));
    until("Blood map close", || !worker.blood_map_active());
    eprintln!("PASS Blood window keyboard Everything and undo on private PipeWire");
    shortcut_during_drag(worker, graph);
    replace_console(worker, graph);
    display
}

#[test]
#[ignore = "requires check-graph.sh and a device-free mount namespace"]
fn native_guarded_graph() {
    isolated();
    let graph = Graph::start();
    let mut worker = LinkWorker::spawn();
    ready(&worker);
    let mut client = Peer::new(&worker);
    group_and_default(&worker, &mut client);
    competing_move(&worker, &mut client);
    stream_membership(&worker, &mut client);
    mixer(&worker, &mut client);
    delay_and_deadline(&worker, &graph, &mut client);
    partial(&worker, &mut client);
    let mut client = reopen(&worker, &graph, client);
    save_failure(&worker, &mut client);
    let restored = reconnect(&worker, client, graph);
    let display =
        std::env::var_os("LINX_BLOOD_CONTROL").map(|_| blood_window(&mut worker, &restored));
    worker.stop();
    drop(restored);
    if display.is_some() {
        window::exercise();
    }
}
