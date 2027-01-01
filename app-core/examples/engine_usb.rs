//! Takes both engines through the same random Studios, good and bad, and
//! compares every answer and USB call. The Studio is engine/fake_usb.c and a
//! pretend /sys. Started only by engine/run-usb.sh. `engine_usb FIRST COUNT`.
use beacn_link_protocol::{
    link_engine::{find_studio, Studio},
    native_usb::{open_control, ControlUsb, OpenError},
    session::{Error, PollPolicy, PollReply, Session, Step},
    usb_handshake::MAX_TIMEOUT,
    Assignment, Record,
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::symlink,
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::Duration,
};

#[path = "support/graph_out.rs"]
#[allow(dead_code)]
mod graph_out;
use graph_out::{hex, records};
#[path = "support/rng.rs"]
mod rng;
use rng::Rng;
#[path = "support/studio.rs"]
mod studio;
use studio::{descriptors, plug_in, unhex, ROOT, SPARE};

fn label(s: Step) -> &'static str {
    match s {
        Step::A0 => "first hello",
        Step::A1 => "second hello",
        Step::A2 => "hello reply",
        Step::Publish => "sending the list",
        Step::PollRequest => "asking for changes",
        Step::PollReply => "reading changes",
    }
}
fn failure(e: Error) -> String {
    match e {
        Error::Transport { step, .. } => format!("! transfer {}", label(step)),
        Error::TransferLength { step, expected, actual } => format!("! length {} {expected} {actual}", label(step)),
        Error::UnexpectedReply { word } => format!("! unexpected {word}"),
        Error::Reply(e) => format!("! reply {e}"),
        Error::Encode(e) => format!("! encode {e}"),
        e => panic!("{e}"),
    }
}
#[derive(Default)]
struct Rust {
    found: Option<Studio>,
    session: Option<Session<ControlUsb>>,
}
impl Rust {
    fn open(&mut self) -> Result<String, String> {
        let Some(s) = &self.found else { return Ok("no Studio".into()) };
        let usb = open_control(&s.sysfs, &s.descriptors).map_err(|e| match e {
            OpenError::Local(code) if code > -9001 => format!("! open {code}"),
            _ => "! no".into(),
        })?;
        let mut session = Session::new_with_poll_policy(usb, MAX_TIMEOUT, PollPolicy::ReportRejectedMarker).unwrap();
        session.initialize_with_read_timeout(Duration::from_secs(2)).map_err(failure)?;
        self.session = Some(session);
        Ok("open".into())
    }
    fn step(&mut self, f: &[&str]) -> Result<String, String> {
        match f[0] {
            "F" => {
                self.found = find_studio();
                return Ok(self.found.as_ref().map_or("-".into(), |s| {
                    let card = s.card.map_or("-".into(), |c| c.to_string());
                    format!("{} {} {} {} {card}", s.sysfs.display(), s.address.0, s.address.1, hex(&s.descriptors))
                }));
            }
            "C" => { self.session = None; return Ok(String::new()) }
            "O" => { self.session = None; return self.open() }
            _ => {}
        }
        let Some(s) = &mut self.session else { return Ok("closed".into()) };
        if f[0] == "P" {
            let list: Vec<Record> = f[1].split(',').filter(|r| !r.is_empty()).map(|r| {
                let (name, channel) = r.split_once(':').unwrap();
                Record { name: unhex(name), assignment: Assignment::from_byte(channel.parse().unwrap()) }
            }).collect();
            return s.publish(&list).map(|()| "sent".into()).map_err(failure);
        }
        match s.poll().map_err(failure)? {
            PollReply::RejectedMarker { ignored_tail } => Ok(format!("R {ignored_tail}")),
            PollReply::NoPayload { ignored_tail } => Ok(format!("E {ignored_tail}")),
            PollReply::Records { records: r, ignored_tail } => Ok(format!("L {ignored_tail} {}", records(&r))),
        }
    }
    fn serve() {
        let mut engine = Self::default();
        for line in std::io::stdin().lines() {
            let said = engine.step(&line.unwrap().split('\t').collect::<Vec<_>>()).unwrap_or_else(|e| { engine.session = None; e });
            println!("{said}");
        }
    }
}

struct Engine(Child, ChildStdin, BufReader<ChildStdout>);
impl Engine {
    fn start(program: &str, arg: &str) -> Self {
        let mut c = Command::new(program).arg(arg).env("LD_LIBRARY_PATH", "/fake/lib")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(if arg == "serve" { Stdio::null() } else { Stdio::inherit() }).spawn().unwrap();
        let (i, o) = (c.stdin.take().unwrap(), BufReader::new(c.stdout.take().unwrap()));
        Self(c, i, o)
    }
    fn ask(&mut self, op: &str) -> String {
        writeln!(self.1, "{op}").unwrap_or_else(|_| panic!("an engine stopped before {op}"));
        let mut line = String::new();
        assert!(self.2.read_line(&mut line).unwrap() > 0, "an engine stopped at {op}");
        line.trim_end().to_owned()
    }
}

fn put(path: impl AsRef<Path>, text: impl AsRef<[u8]>) { fs::write(path, text).unwrap() }
fn relink(to: &str, at: &str) {
    let _ = fs::remove_file(at);
    symlink(to, at).unwrap();
}
/// One thing wrong with the Studio, or with what is around it.
fn spoil(r: &mut Rng) {
    let at = |name: &str| format!("{ROOT}/{name}");
    match r.below(18) {
        0 => {
            if Path::new("/sys/devices/other").exists() { return }
            studio::device("/sys/devices/other", 8);
            put("/sys/devices/other/idProduct", *r.pick(&["4003\n", "4004\n"]));
            relink("/sys/devices/other", "/sys/bus/usb/devices/2-1");
        }
        1 => put(at(*r.pick(&["busnum", "devnum"])), *r.pick(&["", "x\n", "0\n", " 1 \n", "1x\n", "-1\n", "128\n", "256\n", "70000\n", "99999999999999999999999\n"])),
        2 => { let _ = fs::remove_file(at(*r.pick(&["busnum", "devnum", "descriptors", "idVendor", "subsystem"]))); }
        // Fine, missing, a link, and an ordinary file.
        3 | 4 => put(at("devnum"), *r.pick(&["8\n", "9\n", "10\n", "11\n"])),
        5 | 6 => {
            let mut d = descriptors();
            let i = r.below(d.len() as u64) as usize;
            d[i] ^= 1 << r.below(8);
            put(at("descriptors"), d);
        }
        7 => { let _ = fs::remove_file("/sys/class/sound/card2"); }
        8 => relink("/sys/class/sound/card2", "/sys/class/sound/card3"),
        9 => relink("/sys/class/sound/card2", *r.pick(&["/sys/class/sound/cardX", "/sys/class/sound/controlC2", "/sys/class/sound/card"])),
        10 => relink("/sys/devices", "/sys/class/sound/card2"),
        11 => relink(*r.pick(&["/sys/bus", "/sys/nothing"]), &at("subsystem")),
        12 if Path::new(&at("1-4:1.3")).exists() => put(at("1-4:1.3/bInterfaceNumber"), *r.pick(&["02\n", "", "3\n"])),
        13 => { let _ = fs::remove_dir_all(at("1-4:1.3")); }
        14 => fs::rename("/sys/devices/pretend/usb1", "/sys/devices/pretend/usb2").unwrap(),
        _ => {}
    }
}
/// Everything a case does is decided here, before either engine runs.
enum Act { Ask(String), Spoil(u64), Swap }
fn plan(r: &mut Rng) -> Vec<Act> {
    let mut acts = Vec::new();
    if r.one_in(2) { acts.push(Act::Spoil(r.next())) }
    acts.push(Act::Ask("F".into()));
    if r.one_in(8) { acts.push(Act::Spoil(r.next())) }
    acts.push(Act::Ask("O".into()));
    for _ in 0..r.below(14) {
        acts.push(match r.below(24) {
            0 => Act::Swap,
            1 => Act::Ask("F".into()),
            2 => Act::Ask("C".into()),
            3 | 4 => Act::Ask("O".into()),
            5..=12 => {
                let long = r.one_in(6);
                let list: Vec<Record> = (0..r.below(if long { 40 } else { 5 })).map(|_| Record {
                    name: (0..r.below(20) + !r.one_in(40) as u64).map(|_| if r.one_in(400) { 7 } else { 0x20 + r.below(95) as u8 }).collect(),
                    assignment: Assignment::from_byte(r.below(5) as u8),
                }).collect();
                Act::Ask(format!("P\t{}\t.", records(&list)))
            }
            _ => Act::Ask("K".into()),
        });
    }
    acts.push(Act::Ask("C".into()));
    acts
}
fn run(engine: &mut Engine, seed: u64, acts: &[Act]) -> Vec<String> {
    studio::unplug();
    plug_in(7);
    put("/fake/seed", format!("{}\n", seed * 100));
    put("/fake/log", "");
    let mut out = Vec::new();
    let mut logged = 0;
    for act in acts {
        match act {
            Act::Ask(op) => out.push(format!("{op}: {}", engine.ask(op))),
            Act::Spoil(seed) => if Path::new(ROOT).exists() { spoil(&mut Rng(*seed)) },
            Act::Swap => if Path::new(ROOT).exists() {
                fs::rename(ROOT, "/sys/devices/swap").unwrap();
                fs::rename(SPARE, ROOT).unwrap();
                fs::rename("/sys/devices/swap", SPARE).unwrap();
            }
        }
        let log = fs::read_to_string("/fake/log").unwrap();
        out.extend(log[logged..].lines().map(|l| format!("  {l}")));
        logged = log.len();
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert_eq!(std::env::var("LINX_PRIVATE_GRAPH").as_deref(), Ok("1"), "run engine/run-usb.sh instead");
    if args[0] == "serve" { return Rust::serve() }
    let (first, count): (u64, u64) = (args[0].parse().unwrap(), args[1].parse().unwrap());
    put("/fake/seed", "0\n");
    let mut rust = Engine::start("/proc/self/exe", "serve");
    let mut blood = Engine::start("/blood", "usb");
    let mut kinds = std::collections::BTreeMap::<String, u64>::new();
    for seed in first..first + count {
        let acts = plan(&mut Rng(seed));
        let (a, b) = (run(&mut rust, seed, &acts), run(&mut blood, seed, &acts));
        if a != b {
            let i = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
            eprintln!("Different: seed {seed}, line {i}");
            for l in &a[i.saturating_sub(8)..i] { eprintln!("   both {}", &l[..l.len().min(200)]) }
            for (who, all) in [("rust", &a), ("blood", &b)] {
                for l in all[i..].iter().take(4) { eprintln!("  {who} {}", &l[..l.len().min(300)]) }
            }
            std::process::exit(1);
        }
        for l in a.iter().filter(|l| !l.starts_with(' ')) {
            let (op, said) = l.split_once(": ").unwrap();
            let words = if said.starts_with('!') { 4 } else { 1 };
            let said: Vec<&str> = if op == "F" && said.len() > 1 { vec!["found"] } else { said.split(' ').filter(|w| w.parse::<u64>().is_err()).take(words).collect() };
            *kinds.entry(format!("{} {}", &op[..1], said.join(" "))).or_default() += 1;
        }
    }
    drop((rust.1, blood.1));
    assert!(rust.0.wait().unwrap().success() && blood.0.wait().unwrap().success());
    for (k, n) in kinds { println!("{n}\t{k}") }
}
