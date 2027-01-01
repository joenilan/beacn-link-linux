//! Optional control companion of one primary LinkWorker. The child gets
//! two inherited pairs, plus separate activation and appearance pairs
//! on the opt-in desktop. No filesystem endpoint or external attach.
use super::*;
use crate::link::monitor::Encoder;
use std::{
    collections::VecDeque,
    io,
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, Weak,
    },
    thread,
};

pub(super) mod desktop;
mod menu;
#[cfg(feature = "perf-harness")]
pub mod probe;
mod shortcut;
pub(in crate::link) use menu::OutputOwner;
pub(in crate::link) use shortcut::Shortcut;

const PERIOD: Duration = Duration::from_millis(33);
const STALL: Duration = Duration::from_millis(500);
const MAX_HISTORY: usize = 16;

struct Delivery {
    receipt: Receipt,
    published: Option<Arc<LinkView>>,
}

// A queued request loses permission to start when its peer has gone away.
// Once the native write starts the owner must still finish reconciliation.
#[derive(Clone, Debug)]
pub(super) struct Port {
    pub(super) lifetime: Weak<()>,
    menu: Option<menu::Ticket>,
    stop: Arc<AtomicBool>,
    tx: mpsc::SyncSender<Delivery>,
}

impl Port {
    pub(super) fn check_open(&self) -> Result<(), Rejection> {
        if self.stop.load(Ordering::Acquire) || self.lifetime.upgrade().is_none() {
            return Err(Rejection::Unavailable);
        }
        if self.menu.as_ref().is_some_and(|ticket| !ticket.current()) {
            return Err(Rejection::ChangedOutput);
        }
        Ok(())
    }

    pub(super) fn respond(&self, receipt: Receipt, published: Option<Arc<LinkView>>) {
        let _ = self.tx.try_send(Delivery { receipt, published });
    }
}

struct Waiting {
    id: u64,
    undo: bool,
    desktop: Option<desktop::Change>,
    level: Option<Arc<mix::Edit>>,
    visibility: Option<Arc<menu::Choice>>,
    since: Instant,
    rx: mpsc::Receiver<Delivery>,
    delivery: Option<Delivery>,
}

#[derive(Default)]
struct Client {
    desktop: bool,
    menu: Option<menu::Menu>,
    lifetime: Arc<()>,
    frames: VecDeque<(u64, Arc<LinkView>)>,
    last: u64,
    undo: Option<u64>,
    pending: Option<Waiting>,
}

fn field(data: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(data[i..i + 8].try_into().unwrap())
}

fn answer(id: u64, revision: u64, status: Status, undo: Option<u64>) -> [u8; 32] {
    let mut b = [0; 32];
    b[..4].copy_from_slice(b"LXA1");
    b[4] = match status {
        Status::Confirmed => 0,
        Status::Unchanged => 1,
        Status::Rejected(Rejection::Expired) => 4,
        Status::Rejected(Rejection::NothingToUndo) => 5,
        Status::Rejected(Rejection::Unavailable) => 6,
        Status::Rejected(_) => 2,
        Status::Incomplete => 3,
        Status::Busy => 7,
        Status::SaveFailed => 8,
    };
    b[8..16].copy_from_slice(&id.to_le_bytes());
    b[16..24].copy_from_slice(&revision.to_le_bytes());
    b[24..32].copy_from_slice(&undo.unwrap_or(0).to_le_bytes());
    b
}

impl Client {
    // The desktop reads its first display packet after renderer setup.
    // Until HELLO the channel's bounded startup deadline applies, even
    // when the display socket fills. Legacy readers have no handshake.
    fn poll_companion(
        &mut self,
        channel: Option<&shortcut::activation::Channel>,
        endpoint: &shortcut::Endpoint,
        encoder: &mut Encoder,
        last_sent: &mut Instant,
        now: Instant,
    ) -> io::Result<bool> {
        if (channel.is_none() || self.desktop) && now.duration_since(*last_sent) > STALL {
            return Ok(false);
        }
        // Drain a final HELLO before observing exit or a closed feed.
        // A very quick user close can race the very first frame.
        if let Some(channel) = channel {
            if channel.pump(endpoint, now)? && !self.desktop {
                encoder.enable_desktop();
                self.desktop = true;
                *last_sent = now;
            }
        }
        Ok(true)
    }

    // Record only frames actually sent. Never reinterpret an old revision
    // against the latest view, even if every visible label matches.
    fn sent(&mut self, revision: u64, view: Arc<LinkView>) {
        if let Some((old, previous)) = self.frames.back() {
            if *old == revision {
                return;
            }
            if !Arc::ptr_eq(&previous.map.owner, &view.map.owner)
                || previous.graph_epoch != view.graph_epoch
                || previous.map.generation != view.map.generation
                || previous.phase != view.phase
            {
                self.frames.clear();
                self.undo = None;
            }
        }
        if self.undo != view.guarded_undo {
            self.undo = None;
        }
        if self.frames.len() == MAX_HISTORY {
            self.frames.pop_front();
        }
        self.frames.push_back((revision, view));
    }

    fn action(&self, b: &[u8]) -> Result<Action, Rejection> {
        let (revision, current) = self.frames.back().ok_or(Rejection::StalePage)?;
        let reference = field(b, 16);
        if matches!(b[4], 21 | 22) {
            if !self.desktop || reference != *revision {
                return Err(Rejection::StalePage);
            }
            return desktop::Change::capture(current, b).map(Action::Desktop);
        }
        if matches!(b[4], 13 | 14) {
            if reference != *revision {
                return Err(Rejection::StalePage);
            }
            return self
                .menu
                .as_ref()
                .ok_or(Rejection::Unavailable)?
                .switch(current, b);
        }
        if matches!(b[4], 15..=20) {
            if reference != *revision {
                return Err(Rejection::StalePage);
            }
            return mix::Edit::capture(current, b).map(|edit| Action::Level(Arc::new(edit)));
        }
        if b[4] == 8 {
            if b[5..8] != [0; 3]
                || b[24..28] != [0; 4]
                || b[36..] != [0; 8]
                || field(b, 28) != *revision
                || Some(reference) != self.undo
            {
                return Err(Rejection::NothingToUndo);
            }
            current.map_page(0)?;
            return Ok(Action::Undo(reference));
        }
        // A missing row count must never turn a selected move into an
        // all-app default switch. Only the guarded protocol has this flag.
        if b[7] != u8::from(b[5] == 0) {
            return Err(Rejection::InvalidSelection);
        }
        let (_, captured) = self
            .frames
            .iter()
            .find(|(r, _)| *r == reference)
            .ok_or(Rejection::StalePage)?;
        let check = captured.capture_route_packet(b)?;
        check.resolve_view(current)?;
        if Placement::capture(current, &check.rows) != check.placement {
            return Err(Rejection::ChangedPlacement);
        }
        Ok(Action::Move(Box::new(check)))
    }

    fn accept(
        &mut self,
        b: &[u8],
        now: Instant,
        tx: &mpsc::SyncSender<LinkCommand>,
        stop: &Arc<AtomicBool>,
    ) -> Option<[u8; 32]> {
        if b.len() != 44 || &b[..4] != b"LXC1" {
            return None;
        }
        let revision = self.frames.back()?.0;
        let id = field(b, 8);
        if self.last.checked_add(1) != Some(id) {
            return None;
        }
        self.last = id;
        if self.pending.is_some() {
            return Some(answer(id, revision, Status::Busy, None));
        }
        let (reply, rx) = mpsc::sync_channel(1);
        let port = Port {
            lifetime: Arc::downgrade(&self.lifetime),
            menu: if matches!(b[4], 13 | 14) {
                self.menu.as_ref().map(menu::Menu::ticket)
            } else {
                None
            },
            stop: stop.clone(),
            tx: reply,
        };
        if let Err(reason) = port.check_open() {
            let undo = if reason == Rejection::ChangedOutput {
                self.undo
            } else {
                None
            };
            return Some(answer(id, revision, Status::Rejected(reason), undo));
        }
        if matches!(b[4], 9..=12) {
            return self.visibility(b, now, port, rx);
        }
        let action = match self.action(b) {
            Ok(action) => action,
            Err(e) => {
                if b[4] == 8 {
                    self.undo = None;
                }
                return Some(answer(id, revision, Status::Rejected(e), self.undo));
            }
        };
        let desktop = match &action {
            Action::Desktop(change) => Some(change.clone()),
            _ => None,
        };
        let level = match &action {
            Action::Level(edit) => Some(edit.clone()),
            _ => None,
        };
        let request = Request {
            id,
            action,
            deadline: now + TIMEOUT,
            reply: Reply::Client(port),
        };
        match tx.try_send(LinkCommand::GuardedMap(request)) {
            Ok(()) => {
                self.pending = Some(Waiting {
                    id,
                    undo: b[4] == 8,
                    desktop,
                    level,
                    visibility: None,
                    since: now,
                    rx,
                    delivery: None,
                });
                None
            }
            Err(mpsc::TrySendError::Full(_)) => Some(answer(id, revision, Status::Busy, self.undo)),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.undo = None;
                Some(answer(
                    id,
                    revision,
                    Status::Rejected(Rejection::Unavailable),
                    None,
                ))
            }
        }
    }

    // Collect before reading latest. Otherwise a completion arriving between
    // the snapshot read and feed.send() could be paired with the old view.
    fn collect(&mut self, now: Instant) -> io::Result<()> {
        let Some(waiting) = &mut self.pending else {
            return Ok(());
        };
        if now.duration_since(waiting.since) >= TIMEOUT + STALL {
            return Err(io::Error::other("guarded worker receipt expired"));
        }
        if waiting.delivery.is_none() {
            match waiting.rx.try_recv() {
                Ok(d) if d.receipt.id == waiting.id => waiting.delivery = Some(d),
                Err(mpsc::TryRecvError::Empty) => {}
                _ => return Err(io::Error::other("guarded worker receipt lost")),
            }
        }
        Ok(())
    }

    // Called only after the complete display datagram has been sent.
    fn answer_ready(&mut self) -> Option<[u8; 32]> {
        let (revision, latest) = self.frames.back()?;
        let waiting = self.pending.as_mut()?;
        let delivery = waiting.delivery.take()?;
        let receipt = delivery.receipt;
        let mut status = receipt.status;
        if let Some(change) = &waiting.desktop {
            if status == Status::Confirmed
                && !delivery
                    .published
                    .as_ref()
                    .is_some_and(|v| change.confirmed(v, latest))
            {
                status = Status::Incomplete;
            }
            self.undo = None;
            self.pending = None;
            return Some(answer(receipt.id, *revision, status, None));
        }
        if let Some(choice) = &waiting.visibility {
            if matches!(status, Status::Confirmed | Status::Unchanged)
                && !self
                    .menu
                    .as_ref()
                    .is_some_and(|menu| choice.confirmed(menu, latest))
            {
                status = Status::Incomplete;
            }
            if self.undo != receipt.undo || self.undo != latest.guarded_undo {
                self.undo = None;
            }
            self.pending = None;
            return Some(answer(receipt.id, *revision, status, self.undo));
        }
        if let Some(edit) = &waiting.level {
            if matches!(status, Status::Confirmed | Status::Unchanged)
                && !delivery
                    .published
                    .as_ref()
                    .is_some_and(|v| edit.confirmed(v, latest))
            {
                status = Status::Incomplete;
            }
            if self.undo != receipt.undo || self.undo != latest.guarded_undo {
                self.undo = None;
            }
            self.pending = None;
            return Some(answer(receipt.id, *revision, status, self.undo));
        }
        if status == Status::Confirmed {
            // The owner may have published a different graph before the
            // bridge ran. Never attribute that newer graph to this edit.
            if !delivery
                .published
                .as_ref()
                .is_some_and(|v| v.same_routes(latest))
                || latest.guarded_undo != receipt.undo
                || receipt.undo != (!waiting.undo).then_some(waiting.id)
            {
                status = Status::Incomplete;
            }
        }
        self.undo = match status {
            Status::Confirmed => receipt.undo,
            Status::Unchanged | Status::Rejected(_)
                if !waiting.undo && receipt.undo == self.undo =>
            {
                self.undo
            }
            _ => None,
        };
        self.pending = None;
        Some(answer(receipt.id, *revision, status, self.undo))
    }
}

struct Companion(Child);
impl Drop for Companion {
    fn drop(&mut self) {
        for _ in 0..10 {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(PERIOD);
        }
        // Only the directly spawned child, held and reaped by this owner.
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

struct Bridge {
    shortcut: shortcut::Endpoint,
    latest: Arc<Mutex<Arc<LinkView>>>,
    tx: mpsc::SyncSender<LinkCommand>,
    stop: Arc<AtomicBool>,
}

impl Bridge {
    // A full display queue is backpressure. Never advance the history,
    // release a receipt or read a new action until the frame is sent.
    fn exchange(
        &self,
        feed: &UnixDatagram,
        control: &UnixDatagram,
        client: &mut Client,
        encoder: &mut Encoder,
        now: Instant,
    ) -> io::Result<bool> {
        client.collect(now)?;
        let view = self
            .latest
            .lock()
            .map_err(|_| io::Error::other("Link worker unavailable"))?
            .clone();
        if let Some(menu) = &mut client.menu {
            menu.sync(encoder)?;
        }
        let frame = encoder.control_frame(view.clone(), now, self.shortcut.parity());
        match feed.send(frame) {
            Ok(_) => client.sent(field(frame, 208), view),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e),
        }
        if let Some(reply) = client.answer_ready() {
            control.send(&reply)?;
        }
        // Keep a trailing byte so an oversized datagram cannot look valid
        // when the socket truncates it to the receive buffer.
        let mut packet = [0; 45];
        match control.recv(&mut packet) {
            Ok(6) if &packet[..4] == b"LXK2" => self.shortcut.report(packet[4], packet[5]),
            Ok(n) => {
                if let Some(reply) = client.accept(&packet[..n], now, &self.tx, &self.stop) {
                    control.send(&reply)?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        Ok(true)
    }

    fn run(
        self,
        exe: PathBuf,
        menu: menu::Menu,
        appearance: Option<UnixDatagram>,
        settings: Option<UnixDatagram>,
    ) -> io::Result<()> {
        let (feed, reader) = UnixDatagram::pair()?;
        let (control, peer) = UnixDatagram::pair()?;
        feed.set_nonblocking(true)?;
        control.set_nonblocking(true)?;
        let mut command = Command::new(exe);
        command
            .env_remove("LINX_BLOOD_MONITOR")
            .env_remove("LINX_BLOOD_CONTROL")
            .env_remove("LINX_MONITOR_READER")
            .env_remove("LINX_MAP_TRIAL")
            .env("LINX_MAP_CONTROL", "1")
            .stdin(Stdio::from(OwnedFd::from(reader)))
            .stdout(Stdio::from(OwnedFd::from(peer)));
        crate::link::monitor::pass_settings(&mut command, settings)?;
        let (child, channel) = shortcut::activation::Channel::spawn(command, appearance)?;
        let mut child = Companion(child);
        let mut encoder = Encoder::for_control();
        encoder.set_hidden(menu.initial());
        let mut client = Client {
            menu: Some(menu),
            ..Default::default()
        };
        let mut last_sent = Instant::now();
        while !self.stop.load(Ordering::Acquire) {
            let now = Instant::now();
            if !client.poll_companion(
                channel.as_ref(),
                &self.shortcut,
                &mut encoder,
                &mut last_sent,
                now,
            )? {
                eprintln!("LinX control stopped: display feed stalled");
                break;
            }
            if child.0.try_wait()?.is_some() {
                break;
            }
            if self.exchange(&feed, &control, &mut client, &mut encoder, now)? {
                last_sent = now;
            }
            thread::sleep(PERIOD.saturating_sub(now.elapsed()));
        }
        drop(client);
        let _ = feed.send(b"LXBY");
        Ok(())
    }
}

impl LinkWorker {
    /// Called only by the graphical primary. Both the non-default feature
    /// and a process-local path to a trusted client are required.
    pub fn start_blood_control(
        &mut self,
        hidden: &BTreeSet<String>,
        appearance: Option<&mut crate::preferences::AppearanceSettings>,
    ) -> bool {
        self.start_blood_console(hidden, appearance, None)
    }

    pub fn start_blood_console(
        &mut self,
        hidden: &BTreeSet<String>,
        appearance: Option<&mut crate::preferences::AppearanceSettings>,
        settings: Option<UnixDatagram>,
    ) -> bool {
        if settings.is_some() && appearance.is_none() {
            return false;
        }
        // A later Show can replace a closed console without replacing audio.
        if self.monitor.as_ref().is_some_and(|(task, owner)| {
            matches!(owner, crate::link::FeedOwner::Control { .. }) && task.is_finished()
        }) {
            if let Some((task, _)) = self.monitor.take() {
                let _ = task.join();
            }
        }
        let Some(exe) = std::env::var_os("LINX_BLOOD_CONTROL").map(PathBuf::from) else {
            return false;
        };
        if std::env::var_os("LINX_BLOOD_MONITOR").is_some()
            || !exe.is_absolute()
            || self.monitor.is_some()
        {
            eprintln!("LinX control requires a single absolute client path");
            return false;
        }
        let (outputs, menu) = menu::Menu::pair(hidden);
        let (shortcut, endpoint) = Shortcut::pair();
        let appearance = match appearance {
            Some(settings) => {
                endpoint.require_activation();
                match settings.attach() {
                    Ok(peer) => Some(peer),
                    Err(error) => {
                        eprintln!("LinX appearance handoff unavailable: {error}");
                        return false;
                    }
                }
            }
            None => None,
        };
        let bridge = Bridge {
            shortcut: endpoint,
            latest: self.latest.clone(),
            tx: self.tx.clone(),
            stop: self.stop.clone(),
        };
        match thread::Builder::new()
            .name("linx-blood-control".into())
            .spawn(move || {
                if let Err(error) = bridge.run(exe, menu, appearance, settings) {
                    eprintln!("LinX control stopped: {error}");
                }
            }) {
            Ok(thread) => {
                self.monitor = Some((
                    thread,
                    crate::link::FeedOwner::Control { outputs, shortcut },
                ))
            }
            Err(error) => eprintln!("LinX control unavailable: {error}"),
        }
        self.monitor.is_some()
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "private-graph-test"))]
mod private_graph;
