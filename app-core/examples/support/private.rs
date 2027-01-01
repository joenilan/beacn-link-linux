//! A PipeWire with fake outputs that only engine/check-graph.sh can start.
use std::{
    fs,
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
pub fn start(tool: &str, args: &[&str]) -> Running {
    let zero = fs::File::open("/dev/zero").unwrap();
    Running(Command::new(tool).args(args).stdin(zero).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
}
pub fn play(app: &str, node: &str) -> Running {
    let props = format!("{{ application.name = \"{app}\" node.name = {node} media.name = \"Söng\" state.restore-target = false state.restore-props = false }}");
    start("pw-cat", &["--playback", "--raw", "--rate", "48000", "--channels", "2", "--format", "f32", "--properties", &props, "-"])
}
pub fn query(tool: &str, args: &[&str]) -> String {
    let out = Command::new("timeout").args(["3", tool]).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}
pub fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(6), "timeout: {what}");
        sleep(Duration::from_millis(20));
    }
}

/// Refuses to run anywhere real audio or a desktop session is in reach.
pub fn desktop() -> [Running; 2] {
    for (key, value) in [("LINX_PRIVATE_GRAPH", "1"), ("XDG_RUNTIME_DIR", "/run/linx"), ("PIPEWIRE_REMOTE", "linx-m6")] {
        assert_eq!(std::env::var(key).as_deref(), Ok(value), "run engine/check-graph.sh instead");
    }
    for path in ["/dev/snd", "/dev/bus", "/run/user", "/sys/bus", "/run/linx/linx-m6"] {
        assert!(!fs::exists(path).unwrap(), "unexpected {path}");
    }
    let server = start("pipewire", &[]);
    until("private PipeWire", || query("pw-cli", &["ls", "Node"]).contains("linx_test_secondary"));
    let policy = start("wireplumber", &["--profile=policy"]);
    until("default output", || query("pw-metadata", &["-n", "default"]).contains("linx_test_primary"));
    [server, policy]
}
