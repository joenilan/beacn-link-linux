//! After the worker and private PipeWire server have stopped, inject
//! inventory changes and delayed receipts into the same release console.
//! Neither of these socket pairs can dispatch a command to a worker.
use super::*;
use crate::link::monitor::tests::{sample, stamp};

struct Window {
    process: Process,
    feed: UnixDatagram,
    commands: UnixDatagram,
    frame: Vec<u8>,
}

impl Window {
    fn start(guarded: bool, frame: &[u8]) -> Self {
        let (feed, display) = UnixDatagram::pair().unwrap();
        let (commands, control) = UnixDatagram::pair().unwrap();
        commands.set_nonblocking(true).unwrap();
        feed.set_nonblocking(true).unwrap();
        let mode = if guarded {
            "LINX_MAP_CONTROL"
        } else {
            "LINX_MONITOR_READER"
        };
        let child = Command::new("/linx-console")
            .env_remove("LINX_BLOOD_CONTROL")
            .env(mode, "1")
            .stdin(Stdio::from(OwnedFd::from(display)))
            .stdout(Stdio::from(OwnedFd::from(control)))
            .spawn()
            .unwrap();
        let window = Self {
            process: Process::track("/linx-console", child),
            feed,
            commands,
            frame: frame.to_vec(),
        };
        if guarded {
            assert_eq!(window.receive(), b"LXK2\0\0");
        } else {
            until("read-only console", || {
                window.send();
                control_input("Read-only monitor", &["motion", "1", "1"])
            });
        }
        window
    }

    fn send(&self) {
        match self.feed.send(&self.frame) {
            Ok(n) => assert_eq!(n, self.frame.len()),
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::WouldBlock),
        }
    }

    fn receive(&self) -> Vec<u8> {
        let mut bytes = [0; 45];
        let mut count = 0;
        until("Blood window packet", || {
            self.send();
            match self.commands.recv(&mut bytes) {
                Ok(n) => {
                    count = n;
                    true
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => false,
                Err(e) => panic!("control socket: {e}"),
            }
        });
        bytes[..count].to_vec()
    }

    // Allow input and presentation to drain while feeding a steady view.
    // Fail if even one proposal escaped during a negative test.
    fn quiet(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.send();
            thread::sleep(PERIOD);
            let mut b = [0; 45];
            match self.commands.recv(&mut b) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                other => panic!("unexpected command {other:?}, tag {}", b[4]),
            }
        }
    }

    fn input(&self, args: &[&str]) {
        self.send();
        assert!(map_input(args), "map input {args:?}");
    }

    fn wait_exit(mut self) {
        until("Blood console exit", || {
            self.process.child.try_wait().unwrap().is_some_and(|s| {
                assert!(s.success(), "console exited with {s}");
                true
            })
        });
    }
}

fn control_input(title: &str, args: &[&str]) -> bool {
    Command::new("/tmp/control")
        .arg(title)
        .args(args)
        .status()
        .unwrap()
        .success()
}

pub(super) fn exercise() {
    // Two badges share Link In 1, with two more devices on page two.
    let mut v = sample();
    v.apps.truncate(2);
    v.apps[1].remembered = Some(1);
    v.apps[1].channel = 1;
    stamp(&mut v);
    let music = v.map.row("key-0");
    let mut encoder = Encoder::for_control();
    let mut window = Window::start(
        true,
        encoder.control_frame(Arc::new(v.clone()), Instant::now(), 0),
    );
    assert_eq!(window.frame[6], 2);
    let grab = field(&window.frame, 208);
    window.frame[43] = 1;
    assert_eq!(window.receive(), b"LXK2\x02\x01");
    window.quiet(250);
    // 1280 × 800 uses the centered orbit at 0.94 scale with a 38.4pt left margin.
    window.input(&["hold", "253", "219"]);
    window.input(&["motion", "649", "573"]);
    window.quiet(100);
    v.apps.swap(0, 1);
    stamp(&mut v);
    window.frame = encoder
        .control_frame(Arc::new(v.clone()), Instant::now(), 1)
        .to_vec();
    assert!(field(&window.frame, 208) > grab);
    window.quiet(250);
    window.input(&["release"]);
    let moved = window.receive();
    assert_eq!(moved.len(), 44);
    assert_eq!(&moved[..8], b"LXC1\x04\x01\0\0");
    assert_eq!(field(&moved, 16), grab);
    assert_eq!(&moved[28..32], &music.to_le_bytes());
    let id = field(&moved, 8);

    // A newer inventory overtakes the old success packet. The undo bit
    // alone must never grant this child an undo.
    v.apps[1].remembered = Some(4);
    v.apps[1].channel = 4;
    v.guarded_undo = Some(id);
    let old = field(
        encoder.control_frame(Arc::new(v.clone()), Instant::now(), 1),
        208,
    );
    v.apps[0].mute = true;
    window.frame = encoder
        .control_frame(Arc::new(v.clone()), Instant::now(), 1)
        .to_vec();
    assert!(field(&window.frame, 208) > old);
    window.quiet(100);
    window
        .commands
        .send(&answer(id, old, Status::Confirmed, Some(id)))
        .unwrap();
    window.quiet(120);
    window.input(&["Ctrl+z"]);
    window.quiet(150);

    // A page change during capture must cancel the outstanding gesture.
    window.input(&["hold", "244", "263"]);
    window.input(&["motion", "649", "573"]);
    window.input(&["Next"]);
    window.quiet(120);
    window.input(&["release"]);
    window.input(&["5"]);
    window.quiet(120);
    window.input(&["hold", "845", "682"]);
    window.input(&["motion", "1049", "393"]);
    window.quiet(100);
    window.input(&["release"]);
    let all = window.receive();
    assert_eq!(all.len(), 44);
    assert_eq!(&all[..8], b"LXC1\x05\0\x01\x01");
    assert_eq!(field(&all, 8), id + 1);
    assert_eq!(field(&all, 16), field(&window.frame, 208));
    assert_eq!(&all[24..28], &v.map.output("HDMI").to_le_bytes());
    assert_eq!(&all[28..], &[0; 16]);
    // Withhold the complete feed during the pending move. A guarded
    // companion must retire even when its sockets remain open.
    window.wait_exit();
    eprintln!("PASS Blood reorder during drag, stale receipt, page cancellation, output-only Everything and feed loss");

    let mut monitor = Encoder::default();
    let mut local = v.clone();
    local.local_output = true;
    local.default_output = Some("Headset".into());
    local.output_volume = Some(0.5);
    let mut frame = monitor.frame(Arc::new(local), Instant::now()).to_vec();
    // Independent stereo samples on the four passive returns. Inject
    // constant display readings, without opening an audio capture device.
    for (i, pair) in frame[128..208].chunks_exact_mut(20).enumerate() {
        pair[0] = 1;
        let level = 0.75f32 / (1 << i) as f32;
        for (slot, scale) in pair[4..].chunks_exact_mut(4).zip([1.0, 0.7, 0.6, 0.4]) {
            slot.copy_from_slice(&(level * scale).to_le_bytes());
        }
    }
    let mut viewer = Window::start(false, &frame);
    viewer.quiet(250);
    assert!(control_input(
        "Read-only monitor",
        &["resize", "660", "470"]
    ));
    viewer.quiet(180);
    for _ in 0..2 {
        // Local fader, mute, returns toggle and Pause on the compact console.
        for gesture in [
            &["136", "252", "5"][..],
            &["137", "374"],
            &["430", "448"],
            &["408", "28"],
        ] {
            assert!(control_input("Read-only monitor", gesture));
            viewer.quiet(120);
        }
    }
    viewer.frame = monitor.frame(Arc::new(v), Instant::now()).to_vec();
    viewer.quiet(150);
    assert!(control_input("Read-only monitor", &["470", "28"]));
    until("read-only map", || {
        viewer.send();
        map_input(&["motion", "3", "3"])
    });
    viewer.quiet(250);
    for keys in [
        &["Shift+5"][..],
        &["Ctrl+z"],
        &["244", "263", "5"],
        &["244", "263", "2"],
        &["244", "263", "649", "573"],
        &["845", "682", "1049", "393"],
        &["Right"],
        &["Left"],
    ] {
        viewer.input(keys);
        viewer.quiet(80);
    }
    viewer.input(&["Escape"]);
    viewer.quiet(320);
    for key in ["Ctrl+f", "Down", "Return", "4", "Ctrl+z"] {
        assert!(control_input("Read-only monitor", &[key]));
        viewer.quiet(90);
    }
    // The picker has its own title bar. Closing it retires the companion
    // even while the read-only display socket is still connected.
    assert!(control_input("Read-only monitor", &["627", "28"]));
    viewer.wait_exit();
    eprintln!("PASS read-only narrow mixer, map gestures, keyboard and picker browsing emitted no requests");
}
