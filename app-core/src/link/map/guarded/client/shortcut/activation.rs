//! Optional LXF1 channel. The only payload is a one-use Wayland token.
//! IDs are per destination and per inherited socket pair. Sound Map uses
//! the full toggle count, never the repeating display parity as authority.
use super::*;
use std::os::{fd::AsRawFd, unix::process::CommandExt};

const HELLO: u8 = 1;
const OFFER: u8 = 2;
const PULL: u8 = 3;
const DELIVER: u8 = 4;
const REVEAL: u8 = 5;
const QUEUED: u8 = 6;
const REFUSED: u8 = 7;
const ORDERED_SHOW: u8 = 8;
const SHOW: u8 = 1;
const MAP: u8 = 2;
const TTL: Duration = Duration::from_secs(2);
const STARTUP: Duration = Duration::from_secs(4);

fn header(kind: u8, target: u8, id: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(b"LXF1");
    bytes[4] = kind;
    bytes[5] = target;
    bytes[8..].copy_from_slice(&id.to_le_bytes());
    bytes
}

pub(super) fn valid(token: &str) -> bool {
    (1..=4095).contains(&token.len()) && !token.as_bytes().contains(&0)
}

// No Clone or Debug. Wipe on replacement, timeout, cancellation and send.
pub(in crate::link::map::guarded::client) struct Ticket {
    id: u64,
    until: Instant,
    token: Vec<u8>,
}

impl Ticket {
    pub(super) fn new(id: u64, token: String, now: Instant) -> Self {
        Self {
            id,
            until: now + TTL,
            token: token.into_bytes(),
        }
    }

    pub(super) fn native(mut self, now: Instant) -> Option<String> {
        (now < self.until)
            .then(|| String::from_utf8(std::mem::take(&mut self.token)).ok())
            .flatten()
    }
}

fn wipe(bytes: &mut [u8]) {
    for b in bytes {
        // SAFETY: exclusively borrowed initialized bytes, written before free.
        unsafe { std::ptr::write_volatile(b, 0) }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        wipe(&mut self.token);
    }
}

#[derive(Default)]
pub(in crate::link::map::guarded::client) struct Activation {
    pub(super) presented: Arc<AtomicBool>,
    pub(super) map: Option<Ticket>,
    show_id: u64,
    show_turn: u64,
    ordered_show: bool,
    offer: bool,
    show: Option<Ticket>,
    // Diagnostics only. No submitted bytes survive to await an outcome.
    sent: [Option<u64>; 2],
    #[cfg(all(test, feature = "perf-harness"))]
    queued: [Option<u64>; 2],
}

impl Activation {
    pub(in crate::link::map::guarded::client) fn ready(&self) -> bool {
        self.presented.load(Ordering::Acquire)
    }

    pub(super) fn cancel_show(&mut self) {
        self.offer = false;
        self.show = None;
    }

    pub(in crate::link::map::guarded::client) fn show(&mut self, token: Option<String>, turn: u64, now: Instant) {
        self.show_id += 1;
        self.show_turn = turn;
        self.offer = true;
        self.show = token
            .filter(|s| valid(s))
            .map(|s| Ticket::new(self.show_id, s, now));
    }

    fn pull(&mut self, target: u8, id: u64, now: Instant) -> Option<Ticket> {
        let slot = match target {
            MAP => &mut self.map,
            SHOW if !self.offer => &mut self.show,
            _ => return None,
        };
        if slot.as_ref()?.id != id {
            return None;
        }
        slot.take().filter(|t| now < t.until)
    }

    pub(in crate::link::map::guarded::client) fn pump(&mut self, socket: &UnixDatagram, now: Instant) -> io::Result<()> {
        for slot in [&mut self.show, &mut self.map] {
            if slot.as_ref().is_some_and(|t| now >= t.until) {
                *slot = None;
            }
        }
        // One extra byte rejects truncated oversized datagrams.
        let mut msg = [0; 17];
        for _ in 0..8 {
            match socket.recv(&mut msg) {
                Ok(16) => {}
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
            if !self.ready() && msg[..16] == header(ORDERED_SHOW, SHOW, 0) {
                self.ordered_show = true;
                continue;
            }
            if msg[..16] == header(HELLO, SHOW, 0) {
                self.presented.store(true, Ordering::Release);
                continue;
            }
            if !self.ready() || &msg[..4] != b"LXF1" || msg[6..8] != [0, 0] {
                continue;
            }
            let id = u64::from_le_bytes(msg[8..16].try_into().unwrap());
            let index = match msg[5] {
                SHOW => 0,
                MAP => 1,
                _ => continue,
            };
            if matches!(msg[4], QUEUED | REFUSED) && self.sent[index] == Some(id) {
                self.sent[index] = None;
                #[cfg(all(test, feature = "perf-harness"))]
                if msg[4] == QUEUED {
                    self.queued[index] = Some(id);
                }
                if msg[4] == REFUSED {
                    let name = if msg[5] == SHOW {
                        "console"
                    } else {
                        "Sound Map"
                    };
                    eprintln!("LinX could not queue Wayland activation for {name}");
                }
            }
            if msg[4] != PULL {
                continue;
            }
            if let Some(ticket) = self.pull(msg[5], id, now) {
                // Consume before send. Even an uncertain delivery is final.
                let mut bytes = [0; 16 + 4095];
                bytes[..16].copy_from_slice(&header(DELIVER, msg[5], id));
                let end = 16 + ticket.token.len();
                bytes[16..end].copy_from_slice(&ticket.token);
                let sent = socket.send(&bytes[..end]);
                wipe(&mut bytes[16..end]);
                sent?;
                self.sent[index] = Some(id);
            }
        }
        if self.ready() && std::mem::take(&mut self.offer) {
            let kind = if self.show.is_some() { OFFER } else { REVEAL };
            let offer = header(kind, SHOW, self.show_id);
            if self.ordered_show {
                // Map presses travel on a different socket. A Show already
                // in transit must not dismiss a newer opening.
                let mut packet = [0; 24];
                packet[..16].copy_from_slice(&offer);
                packet[16..].copy_from_slice(&self.show_turn.to_le_bytes());
                socket.send(&packet)?;
            } else {
                socket.send(&offer)?;
            }
        }
        Ok(())
    }
}

pub(in crate::link::map::guarded::client) struct Channel {
    socket: UnixDatagram,
    deadline: Instant,
}

impl Channel {
    pub(in crate::link::map::guarded::client) fn spawn(
        mut cmd: Command,
        appearance: Option<UnixDatagram>,
    ) -> io::Result<(Child, Option<Self>)> {
        cmd.env_remove("LINX_ACTIVATION_FD")
            .env_remove("LINX_APPEARANCE_FD")
            .env_remove("XDG_ACTIVATION_TOKEN")
            .env_remove("LINX_WAYLAND_ACTIVATION");
        let Some(appearance) = appearance else {
            return Ok((cmd.spawn()?, None));
        };
        let (socket, peer) = UnixDatagram::pair()?;
        socket.set_nonblocking(true)?;
        let fd = peer.as_raw_fd();
        let style_fd = appearance.as_raw_fd();
        if fd < 3 || style_fd < 3 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        cmd.env_remove("WAYLAND_DEBUG")
            .env("LINX_ACTIVATION_FD", fd.to_string())
            .env("LINX_APPEARANCE_FD", style_fd.to_string());
        // Keep CLOEXEC in the multi-threaded primary. Only the direct child
        // inherits both peers. No allocations or locks between fork and exec.
        // SAFETY: both peers stay alive through spawn. fcntl is async-signal-safe.
        unsafe {
            cmd.pre_exec(move || {
                unsafe extern "C" {
                    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
                }
                const F_SETFD: i32 = 2; // Linux
                if fcntl(fd, F_SETFD, 0i32) < 0 || fcntl(style_fd, F_SETFD, 0i32) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        Ok((
            child,
            Some(Self {
                socket,
                deadline: Instant::now() + STARTUP,
            }),
        ))
    }

    pub(in crate::link::map::guarded::client) fn pump(
        &self,
        endpoint: &Endpoint,
        now: Instant,
    ) -> io::Result<bool> {
        let mut state = endpoint.0.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
        state.activation.pump(&self.socket, now)?;
        if !state.activation.ready() && now >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(state.activation.ready())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "perf-harness")]
    #[test]
    #[ignore = "requires the isolated Cage compositor without xdg_activation_v1"]
    fn private_missing_activation() {
        use crate::link::monitor::tests::sample;
        use crate::preferences::AppearanceSettings;
        use std::env::var;

        assert_eq!(var("LINX_PRIVATE_CAGE").as_deref(), Ok("1"));
        assert_eq!(var("XDG_RUNTIME_DIR").as_deref(), Ok("/run/linx"));
        assert_eq!(var("LINX_BLOOD_CONTROL").as_deref(), Ok("/linx-console"));
        let mut worker = LinkWorker::synthetic(sample());
        let mut style = AppearanceSettings::default();
        assert!(worker.start_blood_control(&BTreeSet::new(), Some(&mut style)));
        let end = Instant::now() + STARTUP + Duration::from_secs(1);
        while let Some(ready) = worker.blood_console_ready() {
            assert!(!ready && Instant::now() < end);
            thread::sleep(Duration::from_millis(15));
        }
        assert!(!worker.blood_console_was_presented());
        let mut show = Some("private-show".to_owned());
        let mut map = Some("private-map".to_owned());
        assert!(!worker.show_blood_console(&mut show));
        assert!(!worker.toggle_blood_map(&mut map));
        assert_eq!(show.as_deref(), Some("private-show"));
        assert_eq!(map.as_deref(), Some("private-map"));
        assert!(!worker.blood_map_active());
        worker.stop();
    }

    // Run only with the two-window private KWin harness in check-focus.sh.
    // The compositor's keyboard leave and the child's matching queue ACK
    // are independent observations. A layer can take focus on map alone.
    #[cfg(feature = "perf-harness")]
    #[test]
    #[ignore = "requires a private compositor, activation issuer and staged companion"]
    fn private_activation_window() {
        use crate::link::monitor::tests::sample;
        use crate::preferences::AppearanceSettings;
        use std::env::{var, var_os};

        assert_eq!(var("LINX_PRIVATE_DESKTOP_TEST").as_deref(), Ok("1"));
        assert_eq!(var("WAYLAND_DISPLAY").as_deref(), Ok("linx-private-focus"));
        assert_eq!(var_os("HOME"), Some(var_os("XDG_RUNTIME_DIR").unwrap()));
        let issuer = PathBuf::from(var_os("LINX_TEST_ISSUER").unwrap());
        assert!(issuer.is_absolute() && issuer.is_file());
        let mut worker = LinkWorker::synthetic(sample());
        let mut style = AppearanceSettings::default();
        assert!(worker.start_blood_control(&BTreeSet::new(), Some(&mut style)));
        let wait = |condition: &dyn Fn() -> bool| {
            let end = Instant::now() + STARTUP;
            while !condition() {
                assert!(Instant::now() < end, "missing desktop acknowledgement");
                thread::sleep(Duration::from_millis(15));
            }
        };
        wait(&|| worker.blood_console_ready() == Some(true));
        for index in 0..2 {
            let (rx, tx) = UnixDatagram::pair().unwrap();
            rx.set_read_timeout(Some(STARTUP)).unwrap();
            let mut source = Command::new(&issuer)
                .stdin(Stdio::from(OwnedFd::from(tx)))
                .spawn()
                .unwrap();
            let mut bytes = vec![0; 4096];
            let received = rx.recv(&mut bytes);
            if received.is_err() {
                panic!(
                    "private focus source did not issue a token: {:?}",
                    source.wait()
                );
            }
            let len = received.unwrap();
            assert!((1..=4095).contains(&len));
            bytes.truncate(len);
            let mut token = String::from_utf8(bytes).ok();
            assert!(token.is_some());
            let accepted = if index == 0 {
                worker.show_blood_console(&mut token)
            } else {
                worker.toggle_blood_map(&mut token)
            };
            assert!(accepted && token.is_none());
            let status = source.wait().unwrap();
            assert!(
                status.success(),
                "no keyboard leave for target {index}: {status}"
            );
            wait(&|| {
                worker
                    .map_shortcut()
                    .unwrap()
                    .with(|s| s.activation.queued[index] == Some(1) && s.surface == (index == 1))
            });
            eprintln!("target {index} queued and issuer lost keyboard focus");
        }
        assert!(worker.toggle_blood_map(&mut None));
        wait(&|| !worker.blood_map_active());
        worker.stop();
    }

    fn sockets() -> (UnixDatagram, UnixDatagram) {
        let (a, b) = UnixDatagram::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        (a, b)
    }

    fn empty(peer: &UnixDatagram) {
        assert_eq!(
            peer.recv(&mut [0; 1]).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn first_frame_gets_the_startup_deadline_only_once() {
        let (_, endpoint) = Shortcut::pair();
        let (socket, child) = sockets();
        let start = Instant::now();
        let channel = Channel {
            socket,
            deadline: start + STARTUP,
        };
        let mut client = Client::default();
        let mut encoder = Encoder::for_control();
        let mut progress = start;
        let first = start + STARTUP - PERIOD;
        let mut poll = |now| {
            client.poll_companion(Some(&channel), &endpoint, &mut encoder, &mut progress, now)
        };
        // No successful display writes while a large inventory fills the socket.
        assert!(poll(start + STALL + PERIOD).unwrap());
        child.send(&header(ORDERED_SHOW, SHOW, 0)).unwrap();
        child.send(&header(HELLO, SHOW, 0)).unwrap();
        assert!(poll(first).unwrap());
        child.send(&header(HELLO, SHOW, 0)).unwrap();
        assert!(poll(first + STALL).unwrap());
        assert!(!poll(first + STALL + PERIOD).unwrap());
        assert!(client.desktop);
        assert_eq!(progress, first);
    }

    #[test]
    fn missing_hello_and_legacy_readers_keep_their_deadlines() {
        let (_, endpoint) = Shortcut::pair();
        let (socket, _child) = sockets();
        let start = Instant::now();
        let channel = Channel {
            socket,
            deadline: start + STARTUP,
        };
        let mut client = Client::default();
        let mut encoder = Encoder::for_control();
        let mut progress = start;
        let mut poll = |channel, now| {
            client.poll_companion(channel, &endpoint, &mut encoder, &mut progress, now)
        };
        assert!(poll(None, start + STALL).unwrap());
        assert!(!poll(None, start + STALL + PERIOD).unwrap());
        assert!(poll(Some(&channel), start + STARTUP - PERIOD).unwrap());
        assert_eq!(
            poll(Some(&channel), start + STARTUP).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(!client.desktop);
    }

    #[test]
    fn opening_a_map_retires_an_older_show_before_offer_or_pull() {
        for offered in [false, true] {
            let (parent, child) = sockets();
            let now = Instant::now();
            let mut s = State::default();
            s.report(READY, 0);
            child.send(&header(HELLO, SHOW, 0)).unwrap();
            s.activation.pump(&parent, now).unwrap();
            s.activation.show(Some("older".into()), 0, now);
            if offered {
                s.activation.pump(&parent, now).unwrap();
                let mut buf = [0; 16];
                assert_eq!(child.recv(&mut buf).unwrap(), 16);
                assert_eq!(buf, header(OFFER, SHOW, 1));
            }
            assert!(s.route(&mut Some("newer".into()), true, now));
            child.send(&header(PULL, SHOW, 1)).unwrap();
            s.activation.pump(&parent, now).unwrap();
            empty(&child);
            assert!(s.activation.map.is_some() && s.activation.show.is_none());
        }
    }

    #[test]
    fn ordered_show_captures_the_full_map_turn_only_after_negotiation() {
        for negotiate in [false, true] {
            let (parent, child) = sockets();
            let now = Instant::now();
            let mut a = Activation::default();
            if negotiate {
                child.send(&header(ORDERED_SHOW, SHOW, 0)).unwrap();
            }
            child.send(&header(HELLO, SHOW, 0)).unwrap();
            child.send(&header(ORDERED_SHOW, SHOW, 0)).unwrap(); // too late
            let turn = (1u64 << 40) + 3;
            a.show(None, turn, now);
            a.pump(&parent, now).unwrap();
            let mut packet = [0; 25];
            let count = child.recv(&mut packet).unwrap();
            assert_eq!(count, if negotiate { 24 } else { 16 });
            assert_eq!(packet[..16], header(REVEAL, SHOW, 1));
            if negotiate {
                assert_eq!(packet[16..24], turn.to_le_bytes());
            }
        }
    }

    #[test]
    fn a_fast_close_retains_only_the_presentation_result() {
        for hello in [false, true] {
            let (shortcut, endpoint) = Shortcut::pair();
            let (parent, child) = sockets();
            if hello {
                child.send(&header(HELLO, SHOW, 0)).unwrap();
            }
            endpoint
                .0
                .lock()
                .unwrap()
                .activation
                .pump(&parent, Instant::now())
                .unwrap();
            drop(endpoint);
            assert_eq!(shortcut.presented.load(Ordering::Acquire), hello);
            assert!(!shortcut.with(|_| true));
        }
    }

    #[test]
    fn malformed_or_early_pulls_cannot_extract_a_ticket() {
        let (parent, child) = sockets();
        let now = Instant::now();
        let mut a = Activation::default();
        a.map = Some(Ticket::new(1, "fixture".into(), now));
        let pull = header(PULL, MAP, 1);
        child.send(&pull).unwrap();
        child.send(&header(HELLO, SHOW, 0)).unwrap();
        child.send(&pull[..15]).unwrap();
        child.send(&[pull.as_slice(), &[0]].concat()).unwrap();
        child.send(&header(PULL, SHOW, 1)).unwrap();
        child.send(&header(PULL, MAP, 3)).unwrap();
        let mut reserved = pull;
        reserved[6] = 1;
        child.send(&reserved).unwrap();
        a.pump(&parent, now).unwrap();
        assert!(a.ready() && a.map.is_some());
        empty(&child);
        a.pump(&parent, now + TTL).unwrap();
        assert!(a.map.is_none());
    }

    #[test]
    fn overlapping_requests_have_distinct_targets_and_each_transfers_once() {
        let (parent, child) = sockets();
        let now = Instant::now();
        let mut a = Activation::default();
        child.send(&header(HELLO, SHOW, 0)).unwrap();
        a.show(Some("console".into()), 1, now);
        a.map = Some(Ticket::new(1, "panel".into(), now));
        a.pump(&parent, now).unwrap();
        let mut buf = [0; 4112];
        assert_eq!(child.recv(&mut buf).unwrap(), 16);
        assert_eq!(buf[..16], header(OFFER, SHOW, 1));
        for (target, value) in [(MAP, "panel"), (SHOW, "console")] {
            for _ in 0..2 {
                child.send(&header(PULL, target, 1)).unwrap();
            }
            a.pump(&parent, now).unwrap();
            let n = child.recv(&mut buf).unwrap();
            assert_eq!(buf[..16], header(DELIVER, target, 1));
            assert_eq!(&buf[16..n], value.as_bytes());
            empty(&child);
        }
        assert!(a.map.is_none() && a.show.is_none());
        child.send(&header(QUEUED, MAP, 2)).unwrap();
        child.send(&header(REFUSED, SHOW, 1)).unwrap();
        a.pump(&parent, now).unwrap();
        assert_eq!(a.sent, [None, Some(1)]);
        child.send(&header(QUEUED, MAP, 1)).unwrap();
        child.send(&header(PULL, SHOW, 1)).unwrap();
        a.pump(&parent, now).unwrap();
        assert_eq!(a.sent, [None, None]);
        empty(&child);
    }

    #[test]
    fn a_new_show_supersedes_only_the_previous_console_request() {
        let (parent, child) = sockets();
        let now = Instant::now();
        let mut a = Activation::default();
        a.presented.store(true, Ordering::Release);
        a.show(Some("first".into()), 0, now);
        a.show(None, 0, now);
        a.pump(&parent, now).unwrap();
        let mut buf = [0; 32];
        assert_eq!(child.recv(&mut buf).unwrap(), 16);
        assert_eq!(buf[..16], header(REVEAL, SHOW, 2));
        child.send(&header(PULL, SHOW, 1)).unwrap();
        a.pump(&parent, now).unwrap();
        empty(&child);
    }

    #[test]
    fn the_limit_is_in_bytes_and_nul_is_never_valid() {
        let max = format!("{}λ", "a".repeat(4093));
        assert!(valid(&max));
        assert!(!valid(&(max + "x")));
        assert!(!valid("") && !valid("a\0b"));
    }
}
