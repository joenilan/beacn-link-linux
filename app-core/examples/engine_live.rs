//! The Blood engine changes a private PipeWire. What really happened is read
//! with PipeWire's own tools, not from the engine. Started only by
//! engine/check-graph.sh. Never run this on a real desktop.
use std::{
    io::{BufRead, BufReader, Write},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    thread::sleep,
    time::Duration,
};

#[path = "support/private.rs"]
mod private;
use private::{defaults, desktop, play, query, until, Running};

const ONE: &str = "linx_test_primary";
const TWO: &str = "linx_test_secondary";
/// Their places in OUTPUTS, engine/drive.blood.
const D_ONE: &str = "d9";
const D_TWO: &str = "d10";

struct Engine {
    child: Running,
    ask: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
    state: String,
}
impl Engine {
    fn start() -> Self {
        let mut child = Command::new("/engine").arg("live").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (ask, answers) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        let mut e = Self { child: Running(child), ask, answers, state: String::new() };
        until("four channels", || {
            e.run("T");
            e.state.starts_with("B 1 1 4;")
        });
        e
    }
    /// What it said, and whether it offers an undo.
    fn run(&mut self, op: &str) -> String {
        writeln!(self.ask.as_mut().unwrap(), "{op}").unwrap();
        let mut line = String::new();
        assert!(self.answers.read_line(&mut line).unwrap() > 0, "the engine stopped at {op}");
        let (said, state) = line.trim_end().split_once(" B ").unwrap();
        self.state = format!("B {state}");
        said.to_owned()
    }
    fn expect(&mut self, op: &str, said: &str) {
        let got = self.run(op);
        assert!(got.starts_with(said), "{op}: {got}, expected {said}");
    }
    /// Send a checked change, then look until it is confirmed.
    fn confirm(&mut self, op: &str) {
        self.expect(op, "sent");
        until(op, || match self.run("F").split(' ').next().unwrap() {
            "done" => true,
            "wait" => false,
            other => panic!("{op}: {other}"),
        });
    }
    /// Closing its input is how the test asks it to quit.
    fn quit(mut self) {
        self.ask = None;
        assert!(self.child.0.wait().unwrap().success());
    }
}

/// Where both sides of a stereo stream are linked, by port.
fn output_of(track: &str) -> String {
    let (ports, mut from, mut found) = (query("pw-link", &["-l"]), "", Vec::new());
    for line in ports.lines() {
        if !line.starts_with(' ') {
            from = line;
        } else if let Some(to) = line.trim().strip_prefix("|-> ") {
            if let Some(side) = from.strip_prefix(&format!("{track}:output_")) {
                found.push(to.strip_suffix(&format!(":playback_{side}")).unwrap_or("wrong side").to_owned());
            }
        }
    }
    if found.len() == 2 && found[0] == found[1] { found.remove(0) } else { format!("{found:?}") }
}
fn node(name: &str) -> String {
    let (list, mut id) = (query("pw-cli", &["ls", "Node"]), "");
    for line in list.lines() {
        if let Some(rest) = line.trim().strip_prefix("id ") {
            id = rest.split(',').next().unwrap();
        } else if line.contains(&format!("node.name = \"{name}\"")) {
            return id.to_owned();
        }
    }
    panic!("no node {name}")
}
/// A mixer's view: the cube root of the linear volume.
fn volume(name: &str) -> String {
    query("wpctl", &["get-volume", &node(name)]).trim().to_owned()
}
fn chosen() -> String {
    let all = defaults(&["0", "default.configured.audio.sink"]);
    all.rsplit('"').nth(1).unwrap_or("automatic").to_owned()
}

struct Check(u32);
impl Check {
    fn ok(&mut self, what: &str) {
        self.0 += 1;
        eprintln!("PASS {what}");
    }
    /// Real links, while the engine keeps making its usual rounds.
    fn plays(&mut self, e: &mut Engine, what: &str, tracks: [(&str, &str); 2]) {
        until(what, || {
            e.run("T");
            tracks.iter().all(|(track, sink)| output_of(track) == *sink)
        });
        // A checked change needs the engine to have seen the finished links.
        e.run("T");
        self.ok(what);
    }
    fn reads(&mut self, what: &str, name: &str, expected: &str) {
        until(&format!("{what}: {} is not {expected}", volume(name)), || volume(name) == expected);
        self.ok(what);
    }
}

fn main() {
    let _desktop = desktop();
    let _a = play("Music", "track_a");
    let v = play("Voice", "track_v");
    until("two streams", || output_of("track_a") == ONE && output_of("track_v") == ONE);
    let (mut c, mut e) = (Check(0), Engine::start());
    c.plays(&mut e, "starting moved nothing", [("track_a", ONE), ("track_v", ONE)]);

    // Ordinary placing. Applications are in order: 0 Music, 1 Voice.
    e.expect("D,0", "ok");
    c.plays(&mut e, "LinX as the sound output", [("track_a", "linx_link_in_1"), ("track_v", "linx_link_in_1")]);
    e.expect("A,1,3", "ok");
    c.plays(&mut e, "Voice on Link In 3", [("track_a", "linx_link_in_1"), ("track_v", "linx_link_in_3")]);
    drop(v);
    let _v = play("Voice", "track_w");
    c.plays(&mut e, "a new Voice stream returns to Link In 3", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_3")]);
    e.expect(&format!("P,0,{D_TWO}"), "ok");
    c.plays(&mut e, "Music on a device of this PC", [("track_a", TWO), ("track_w", "linx_link_in_3")]);
    e.expect("P,0,-", "ok");
    e.expect("A,1,0", "ok");
    c.plays(&mut e, "both back on the default", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_1")]);

    // Somebody else's mixer.
    e.expect("A,1,2", "ok");
    c.plays(&mut e, "Voice on Link In 2", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_2")]);
    let serial = query("pw-cli", &["info", &node("linx_link_in_4")]);
    let serial = serial.split("object.serial = \"").nth(1).unwrap().split('"').next().unwrap().to_owned();
    query("pw-metadata", &[&node("track_w"), "target.object", &serial, "Spa:Id"]);
    c.plays(&mut e, "a move made in another mixer stays", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_4")]);
    let voice: String = "Voice".bytes().map(|b| format!("{b:02x}")).collect();
    assert!(e.state.contains(&format!("{voice}:4,/")), "not remembered: {}", e.state);
    c.ok("and is remembered");

    e.expect("V,3,125,1", "ok");
    c.reads("channel volume and mute", "linx_link_in_3", "Volume: 0.50 [MUTED]");
    e.expect("W,0,1331,-", "ok");
    c.reads("application volume above 100%", "track_a", "Volume: 1.10");
    e.expect("X,10,64,0", "ok");
    c.reads("output volume", TWO, "Volume: 0.40");

    // Checked changes and undo, with sound on this PC. Link destinations need
    // a Studio and are refused here.
    e.expect("D,9", "ok");
    c.plays(&mut e, "everything back on this PC", [("track_a", ONE), ("track_w", ONE)]);
    e.expect("M,1,0,c2,2000", "unavailable");
    e.expect(&format!("M,1,0,{D_TWO},0"), "expired");
    c.plays(&mut e, "refused changes moved nothing", [("track_a", ONE), ("track_w", ONE)]);
    e.confirm(&format!("M,3,0,{D_TWO},2000"));
    c.plays(&mut e, "two applications moved together", [("track_a", TWO), ("track_w", TWO)]);
    assert_eq!(chosen(), ONE);
    e.confirm("U,2000");
    c.plays(&mut e, "and back by undo", [("track_a", ONE), ("track_w", ONE)]);
    e.expect("U,2000", "no undo");

    e.confirm(&format!("M,3,1,{D_TWO},2000"));
    c.plays(&mut e, "everything and the default output moved", [("track_a", TWO), ("track_w", TWO)]);
    assert_eq!(chosen(), TWO);
    e.confirm("U,2000");
    c.plays(&mut e, "undo restores the default output too", [("track_a", ONE), ("track_w", ONE)]);
    assert_eq!(chosen(), ONE);

    e.confirm(&format!("M,2,0,{D_TWO},2000"));
    query("pw-metadata", &["-d", &node("track_w"), "target.object"]);
    until("the outside move", || output_of("track_w") == ONE);
    e.expect("U,2000", "stale");
    c.plays(&mut e, "undo is refused after somebody else moved it", [("track_a", ONE), ("track_w", ONE)]);

    e.confirm(&format!("G,{D_ONE},g,250,2000"));
    c.reads("checked output volume", ONE, "Volume: 0.63");
    e.confirm("G,a0,m,1,2000");
    c.reads("checked application mute", "track_a", "Volume: 1.10 [MUTED]");
    e.expect("G,a0,m,1,2000", "unchanged");

    // Leaving. Its channels go, and what it moved returns by itself.
    e.expect("A,1,0", "ok");
    e.expect("D,0", "ok");
    e.expect("A,1,3", "ok");
    c.plays(&mut e, "in use again", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_3")]);
    // A steady sound: half of full level on the left, a quarter on the right.
    let tone: Vec<u8> = [0.5f32, 0.25].repeat(48000 * 20).iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write("/tmp/tone", tone).unwrap();
    let t = private::play_file("Tone", "track_t", "/tmp/tone");
    until("the third application", || {
        e.run("T");
        e.state.contains("546f6e65:") && output_of("track_t") == "linx_link_in_1" // Tone
    });
    e.expect("A,1,2", "ok");
    until("the level meters", || {
        e.run("T");
        let levels = e.run("N");
        let levels: Vec<&str> = levels.split(',').collect();
        levels[4..8] == ["500", "250", "500", "250"] && levels[..4].iter().chain(&levels[8..]).all(|l| *l == "0")
    });
    c.ok("meters show that sound on Link In 2, and silence elsewhere");
    drop(t);
    until("its end", || { e.run("T"); output_of("track_t") == "[]" });
    e.quit();
    until("quitting", || {
        !query("pw-cli", &["ls", "Node"]).contains("linx_link_in") && output_of("track_a") == ONE && output_of("track_w") == ONE
    });
    c.ok("quitting removes the channels and returns both applications");

    let mut e = Engine::start();
    e.expect("A,1,2", "ok");
    c.plays(&mut e, "a second start", [("track_a", "linx_link_in_1"), ("track_w", "linx_link_in_2")]);
    let _ = e.child.0.kill();
    until("after a crash", || {
        !query("pw-cli", &["ls", "Node"]).contains("linx_link_in") && output_of("track_a") == ONE && output_of("track_w") == ONE
    });
    c.ok("a crash leaves both applications playing on this PC");
    sleep(Duration::from_millis(50));
    println!("PASS {} private change checks", c.0);
}
