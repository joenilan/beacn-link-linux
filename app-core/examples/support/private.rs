//! A PipeWire with fake outputs that only engine/check-graph.sh can start.
use std::{
    fs,
    os::unix::fs::MetadataExt,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

pub struct Running(pub Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub fn start(tool: &str, args: &[&str]) -> Running { start_with(tool, args, "/dev/zero") }
fn start_with(tool: &str, args: &[&str], input: &str) -> Running {
    let input = fs::File::open(input).unwrap();
    Running(Command::new(tool).args(args).stdin(input).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
}
pub fn play(app: &str, node: &str) -> Running { play_file(app, node, "/dev/zero") }
pub fn play_file(app: &str, node: &str, sound: &str) -> Running {
    let props = format!("{{ application.name = \"{app}\" node.name = {node} media.name = \"Söng\" state.restore-target = false state.restore-props = false }}");
    start_with("pw-cat", &["--playback", "--raw", "--rate", "48000", "--channels", "2", "--format", "f32", "--properties", &props, "-"], sound)
}
pub fn query(tool: &str, args: &[&str]) -> String {
    let out = Command::new("timeout").args(["3", tool]).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}
/// The default outputs. pw-metadata sometimes leaves before they arrive, so an
/// empty answer is asked for again.
#[allow(dead_code)]
pub fn defaults(rest: &[&str]) -> String {
    let mut all = String::new();
    for _ in 0..20 {
        all = query("pw-metadata", &[&["-n", "default"], rest].concat());
        if all.contains("value:") { break }
        sleep(Duration::from_millis(20));
    }
    all
}
pub fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(6), "timeout: {what}");
        sleep(Duration::from_millis(20));
    }
}

/// Refuses to run anywhere real audio or a desktop session is in reach. The
/// only device node a pretend Studio may have is /dev/null.
pub fn desktop() -> [Running; 2] {
    for (key, value) in [("LINX_PRIVATE_GRAPH", "1"), ("XDG_RUNTIME_DIR", "/run/linx"), ("PIPEWIRE_REMOTE", "linx-m6")] {
        assert_eq!(std::env::var(key).as_deref(), Ok(value), "run engine/check-graph.sh instead");
    }
    for path in ["/dev/snd", "/run/user", "/sys/bus", "/run/linx/linx-m6"] {
        assert!(!fs::exists(path).unwrap(), "unexpected {path}");
    }
    if let Ok(buses) = fs::read_dir("/dev/bus/usb") {
        let null = fs::metadata("/dev/null").unwrap().rdev();
        for node in buses.flat_map(|bus| fs::read_dir(bus.unwrap().path()).unwrap()) {
            assert_eq!(node.unwrap().metadata().unwrap().rdev(), null, "a real USB device");
        }
    }
    let server = start("pipewire", &[]);
    until("private PipeWire", || query("pw-cli", &["ls", "Node"]).contains("linx_test_secondary"));
    let policy = start("wireplumber", &["--profile=policy"]);
    until("default output", || query("pw-metadata", &["-n", "default"]).contains("linx_test_primary"));
    [server, policy]
}
