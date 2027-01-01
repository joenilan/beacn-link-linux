//! LinX Link worker: owns one `LinkService` on a background thread and
//! publishes a plain view for the UI. Channel choices persist per application
//! so media pauses, new streams and restarts keep their Link In channel.
use beacn_link_protocol::{
    link_bus::{LinkOut, Transport},
    link_engine::{is_linx_output, Beacn, Control, LinkService},
    metering::Mailbox,
};
pub use beacn_link_protocol::link_engine::Target;
#[cfg(feature = "blood-monitor")]
mod monitor;
#[cfg(feature = "blood-monitor")]
pub mod map;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const CHANNELS: u8 = 4;
/// The Sound output entry that stands for LinX's four channels together.
pub const LINX_OUTPUT: &str = "BEACN Studio (LinX)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkApp {
    pub key: String,
    pub name: String,
    /// Observed Link In channel (1..4), or 0 for the desktop output.
    pub channel: u8,
    /// Channel LinX re-applies to this app's new streams.
    pub remembered: Option<u8>,
    /// Placement overriding the default, including a Link send while playing locally.
    pub pinned: Option<Target>,
    pub running: bool,
    pub streams: usize,
    /// `application.icon-name`, when the application gives one.
    pub icon: String,
    /// Process binary, to find an icon when it gives none.
    pub binary: String,
    /// Its own volume in thousandths (1000 = 100%), when known.
    pub volume: Option<u16>,
    pub mute: bool,
}

impl LinkApp {
    /// A saved assignment may outlive the stream or differ from its current
    /// route. Only a running stream on the observed send can light that cable.
    pub fn playing_on(&self, channel: u8) -> bool {
        (1..=CHANNELS).contains(&channel)
            && self.channel == channel
            && self.running
            && !self.mute
            && self.volume != Some(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    /// Not connected yet (startup or waiting for PipeWire).
    #[default]
    Starting,
    /// Connected: Link In channels exist.
    Running,
    /// Paused by the owner: channels released, apps on desktop output.
    Paused,
    /// PipeWire unavailable; retrying.
    Retrying,
}

#[derive(Clone, Default)]
pub struct LinkView {
    pub phase: Phase,
    /// One lifetime of LinkService. A new PipeWire connection may reuse
    /// both the node ID and object serial of the previous graph.
    #[cfg(feature = "blood-monitor")]
    pub(crate) graph_epoch: u64,
    /// Immutable identity table paired with this exact published view.
    #[cfg(feature = "blood-monitor")]
    pub(crate) map: Arc<map::Inventory>,
    /// Kept inside the worker and its companion. Only a receipt can
    /// grant an undo ID to Blood. Display updates can revoke it.
    #[cfg(feature = "blood-control")]
    pub(crate) guarded_undo: Option<u64>,
    pub auto_connect: bool,
    /// A Studio is connected to this PC.
    pub studio: bool,
    pub transport: Transport,
    /// All four channels reach the Studio.
    pub audio_ready: bool,
    pub control: Control,
    /// BEACN App on the streaming PC is answering.
    pub host: bool,
    pub control_error: Option<String>,
    pub audio_error: Option<String>,
    pub message: Option<String>,
    pub apps: Vec<LinkApp>,
    pub meters: [Option<Arc<Mailbox>>; CHANNELS as usize],
    /// What the Studio sends on Link Out 1..4.
    pub out_meters: [Option<Arc<Mailbox>>; CHANNELS as usize],
    pub levels: [beacn_link_protocol::link_bus::Level; CHANNELS as usize],
    pub exchanges: u64,
    pub last_reply: Option<&'static str>,
    /// Diagnostics: what LinX and BEACN App last exchanged.
    pub beacn: Beacn,
    /// The Studio's Link Out pairs as LinX sources.
    pub link_out: LinkOut,
    /// Desktop outputs (LinX's channels included), by description.
    pub outputs: Vec<OutputChoice>,
    /// The desktop's current default output (node.name); LinX's channels
    /// all count as the one LinX entry.
    pub default_output: Option<String>,
    /// The desktop default is local. Individual apps can still use Link sends.
    pub local_output: bool,
    /// The default desktop output's own volume (0..1 linear) and mute.
    pub output_volume: Option<f32>,
    pub output_mute: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputChoice {
    /// node.name, what the default refers to.
    pub name: String,
    pub description: String,
    /// PipeWire node and object.serial, never sent to the Blood viewer.
    /// The grouped LinX entry has no individual output instance.
    #[cfg(feature = "blood-monitor")]
    pub(crate) object: Option<(u32, u64)>,
}

#[cfg(feature = "perf-harness")]
pub fn synthetic_fixture(app_count: usize, active: bool) -> LinkView {
    // Match the Blood demo's visible map inventory before assigning row IDs.
    // The larger picker workloads retain their six outputs and unlinked rows.
    let compact = app_count == 4;
    let count = if compact { 4 } else { app_count.clamp(16, 64) };
    let rows = [("Firefox", 800), ("Spotify", 650), ("Discord", 750), ("Steam", 900)];
    let apps = (0..count).map(|i| {
        let key = format!("benchmark-app-{i:02}");
        let home = (i % 4 + 1) as u8;
        let (name, icon, binary, volume) = if compact {
            let (name, volume) = rows[i];
            let icon = name.to_ascii_lowercase();
            (name.to_owned(), icon.clone(), icon, volume)
        } else {
            (format!("Benchmark Application {i:02}"), "applications-multimedia".into(), key.clone(), 1000)
        };
        LinkApp {
            key, name, icon, binary,
            channel: if compact { home } else { (i % 5) as u8 },
            remembered: Some(home),
            pinned: None,
            running: active,
            streams: if active { 1 } else { 0 },
            volume: Some(volume),
            mute: false,
        }
    }).collect();
    let output_count = if compact { 2 } else { 6 };
    let outputs = (0..output_count).map(|i| OutputChoice {
        name: format!("benchmark-output-{i}"),
        description: if compact {
            ["Speakers", "Headset"][i as usize].to_owned()
        } else {
            format!("Benchmark output {}", i + 1)
        },
        #[cfg(feature = "blood-monitor")]
        object: Some((i, u64::from(i) + 1)),
    }).collect();
    let view = LinkView {
        phase: Phase::Running,
        auto_connect: false,
        studio: true,
        audio_ready: true,
        host: true,
        apps,
        outputs,
        default_output: Some("benchmark-output-0".into()),
        ..Default::default()
    };
    #[cfg(feature = "blood-monitor")]
    let view = {
        let map = view.map.updated(&view, 0, view.apps.iter().enumerate().map(|(i, app)| {
            (app.key.as_str(), vec![(i as u32, i as u64 + 1)])
        }));
        LinkView { map: Arc::new(map), ..view }
    };
    view
}

/// A full desktop mixer also needs the grouped Studio output. As in
/// the native inventory, it has no individual device object or map ID.
#[cfg(all(feature = "perf-harness", feature = "blood-control"))]
pub fn synthetic_studio_fixture(active: bool) -> LinkView {
    let mut view = synthetic_fixture(4, active);
    let name = "linx_link_in_1".to_owned();
    view.default_output = Some(name.clone());
    view.outputs.push(OutputChoice {
        name,
        description: LINX_OUTPUT.into(),
        object: None,
    });
    view
}

impl LinkView {
    pub fn apps_on(&self, channel: u8) -> impl Iterator<Item = &LinkApp> {
        self.apps.iter().filter(move |a| a.channel == channel)
    }
    /// One-line status for header, tray and tooltips.
    pub fn status(&self) -> &'static str {
        match self.phase {
            Phase::Starting => "Starting",
            Phase::Paused => "Link paused",
            Phase::Retrying => "Waiting for PipeWire",
            Phase::Running if !self.studio => "Connect BEACN Studio",
            Phase::Running if !self.audio_ready => "Starting Studio audio",
            Phase::Running if self.local_output => "Playing on this PC",
            Phase::Running if !self.host => "Audio linked; BEACN App offline",
            Phase::Running => "Link active",
        }
    }
}

#[derive(Clone, Debug)]
pub enum LinkCommand {
    /// Read-only preflight. A positive result is a count, never an apply permit.
    #[cfg(feature = "blood-monitor")]
    CheckMap(Box<map::DropCheck>, SyncSender<Result<usize, map::Rejection>>),
    /// Compare a captured move with the graph without applying it.
    #[cfg(feature = "blood-monitor")]
    ObserveMap(Box<map::DropCheck>, SyncSender<Result<map::RouteObservation, map::Rejection>>),
    #[cfg(feature = "guarded-map")]
    GuardedMap(map::guarded::Request),
    /// Only the in-memory worker accepts these requests.
    #[cfg(all(feature = "blood-monitor", feature = "perf-harness"))]
    TrialMap(Box<map::trial::Request>),
    Connect,
    Pause,
    /// Assign an application key to Link In 1..4, or 0 for desktop output.
    Assign(String, u8),
    /// Set a Link In channel's send level: linear volume 0..1 and/or mute.
    Level {
        channel: u8,
        volume: Option<f32>,
        mute: Option<bool>,
    },
    AutoConnect(bool),
    /// Make a desktop output (node.name) the default.
    DefaultOutput(String),
    /// Set a desktop output's own volume (linear 0..1) and/or mute.
    OutputLevel {
        name: String,
        volume: Option<f32>,
        mute: Option<bool>,
    },
    /// Place one application (key) on a channel or device, or `None` to
    /// unlink it.
    Place(String, Option<Target>),
    /// Place every application at once (a device becomes the sound output).
    PlaceAll(Option<Target>),
    /// An application's own volume (linear, up to 1.5) and/or mute.
    AppLevel {
        key: String,
        volume: Option<f32>,
        mute: Option<bool>,
    },
    /// Put an application back exactly as it was (undo): its placement and
    /// remembered channel.
    Restore {
        key: String,
        pinned: Option<Target>,
        remembered: Option<u8>,
    },
}

/// Write a small state file atomically: temp file in the same directory,
/// fsync the contents, rename into place, then best-effort fsync the directory.
fn save_atomic(path: &std::path::Path, temp_name: &str, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("No LinX settings directory.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = parent.join(format!(".{temp_name}-{}", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temp).map_err(|e| e.to_string())?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&temp, path).map_err(|e| e.to_string())?;
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Per-application channel memory: `~/.config/linx/channels`.
pub struct ChannelStore {
    path: Option<PathBuf>,
}
impl ChannelStore {
    pub fn user() -> Self {
        Self {
            path: crate::preferences::Preferences::user_path()
                .and_then(|p| p.parent().map(|d| d.join("channels"))),
        }
    }
    pub fn load(&self) -> BTreeMap<String, u8> {
        let Some(path) = &self.path else {
            return BTreeMap::new();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        parse_channels(&text)
    }
    pub fn save(&self, channels: &BTreeMap<String, u8>) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("No LinX settings directory.")?;
        save_atomic(path, "channels", format_channels(channels).as_bytes())
    }
}
pub fn format_channels(channels: &BTreeMap<String, u8>) -> String {
    let mut out = String::from("linx-channels=1\n");
    for (key, channel) in channels {
        let hex: String = key.bytes().map(|b| format!("{b:02x}")).collect();
        out.push_str(&format!("{channel}\t{hex}\n"));
    }
    out
}
pub fn parse_channels(text: &str) -> BTreeMap<String, u8> {
    let mut lines = text.lines();
    if lines.next() != Some("linx-channels=1") {
        return BTreeMap::new();
    }
    lines
        .filter_map(|line| {
            let (channel, hex) = line.split_once('\t')?;
            let channel: u8 = channel.parse().ok().filter(|c| (1..=CHANNELS).contains(c))?;
            if hex.len() % 2 != 0 {
                return None;
            }
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
                .collect::<Option<Vec<_>>>()?;
            Some((String::from_utf8(bytes).ok()?, channel))
        })
        .collect()
}

/// Per-application placements on devices of this PC (or a channel kept
/// while sound plays locally): `~/.config/linx/placements`.
pub struct PlacementStore {
    path: Option<PathBuf>,
}
impl PlacementStore {
    pub fn user() -> Self {
        Self {
            path: crate::preferences::Preferences::user_path()
                .and_then(|p| p.parent().map(|d| d.join("placements"))),
        }
    }
    pub fn load(&self) -> (BTreeMap<String, Target>, BTreeSet<String>) {
        self.path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse_placements(&text))
            .unwrap_or_default()
    }
    pub fn save(&self, placements: &BTreeMap<String, Target>, released: &BTreeSet<String>) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("No LinX settings directory.")?;
        save_atomic(path, "placements", format_placements(placements, released).as_bytes())
    }
}
fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}
fn unhex(hex: &str) -> Option<String> {
    if hex.is_empty() || hex.len() % 2 != 0 {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}
/// Placements, then applications released from a device while closed
/// (`released\t-\t<key>`).
pub fn format_placements(placements: &BTreeMap<String, Target>, released: &BTreeSet<String>) -> String {
    let mut out = String::from("linx-placements=1\n");
    for key in released {
        out.push_str(&format!("released\t-\t{}\n", hex(key)));
    }
    for (key, target) in placements {
        match target {
            Target::Channel(c) => out.push_str(&format!("channel\t{c}\t{}\n", hex(key))),
            Target::Device(name) => {
                out.push_str(&format!("device\t{}\t{}\n", hex(name), hex(key)))
            }
        }
    }
    out
}
pub fn parse_placements(text: &str) -> (BTreeMap<String, Target>, BTreeSet<String>) {
    let mut lines = text.lines();
    let (mut placements, mut released) = (BTreeMap::new(), BTreeSet::new());
    if lines.next() != Some("linx-placements=1") {
        return (placements, released);
    }
    for line in lines {
        let mut parts = line.split('\t');
        let (Some(kind), Some(value), Some(key)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Some(key) = unhex(key) else { continue };
        match kind {
            "channel" => {
                if let Some(c) = value.parse().ok().filter(|c| (1..=CHANNELS).contains(c)) {
                    placements.insert(key, Target::Channel(c));
                }
            }
            "device" => {
                if let Some(name) = unhex(value) {
                    placements.insert(key, Target::Device(name));
                }
            }
            "released" => {
                released.insert(key);
            }
            _ => {}
        }
    }
    (placements, released)
}

/// Sound outputs the user hid from LinX's lists (by node.name):
/// `~/.config/linx/hidden-outputs`. Hiding only affects LinX's menus.
pub struct HiddenOutputs {
    path: Option<PathBuf>,
}
impl HiddenOutputs {
    pub fn user() -> Self {
        Self {
            path: crate::preferences::Preferences::user_path()
                .and_then(|p| p.parent().map(|d| d.join("hidden-outputs"))),
        }
    }
    pub fn load(&self) -> std::collections::BTreeSet<String> {
        self.path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| parse_hidden(&text))
            .unwrap_or_default()
    }
    pub fn save(&self, hidden: &std::collections::BTreeSet<String>) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("No LinX settings directory.")?;
        save_atomic(path, "hidden-outputs", format_hidden(hidden).as_bytes())
    }

    /// Publish the new menu only after the settings file has been replaced.
    pub fn set_hidden(
        &self,
        current: &mut BTreeSet<String>,
        name: &str,
        hide: bool,
    ) -> Result<(), String> {
        let next = changed_hidden(current, name, hide);
        self.save(&next)?;
        *current = next;
        Ok(())
    }
}

fn changed_hidden(current: &BTreeSet<String>, name: &str, hide: bool) -> BTreeSet<String> {
    let mut next = current.clone();
    if hide {
        next.insert(name.to_owned());
    } else {
        next.remove(name);
    }
    next
}
pub fn format_hidden(hidden: &std::collections::BTreeSet<String>) -> String {
    let mut out = String::from("linx-hidden-outputs=1\n");
    for name in hidden {
        out.push_str(&hex(name));
        out.push('\n');
    }
    out
}
pub fn parse_hidden(text: &str) -> std::collections::BTreeSet<String> {
    let mut lines = text.lines();
    if lines.next() != Some("linx-hidden-outputs=1") {
        return Default::default();
    }
    lines.filter_map(unhex).collect()
}

const TICK: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(2);

#[cfg(feature = "blood-monitor")]
enum FeedOwner {
    Reader(mpsc::Sender<BTreeSet<String>>),
    #[cfg(feature = "blood-control")]
    Control { outputs: map::guarded::OutputOwner, shortcut: map::guarded::Shortcut },
}

pub struct LinkWorker {
    #[cfg(feature = "blood-monitor")]
    monitor: Option<(JoinHandle<()>, FeedOwner)>,
    tx: SyncSender<LinkCommand>,
    latest: Arc<Mutex<Arc<LinkView>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl LinkWorker {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::sync_channel::<LinkCommand>(16);
        let latest = Arc::new(Mutex::new(Arc::new(LinkView::default())));
        let stop = Arc::new(AtomicBool::new(false));
        let view = latest.clone();
        let ending = stop.clone();
        let thread = thread::spawn(move || run(rx, view, ending));
        Self {
            #[cfg(feature = "blood-monitor")]
            monitor: None,
            tx,
            latest,
            stop,
            thread: Some(thread),
        }
    }
    /// In-memory Link view for the opt-in private UI benchmark. It never
    /// constructs LinkService or reads/writes LinX settings.
    #[cfg(feature = "perf-harness")]
    pub fn synthetic(initial: LinkView) -> Self {
        let (tx, rx) = mpsc::sync_channel::<LinkCommand>(16);
        let latest = Arc::new(Mutex::new(Arc::new(initial)));
        let stop = Arc::new(AtomicBool::new(false));
        let view = latest.clone();
        let ending = stop.clone();
        let thread = thread::spawn(move || synthetic_run(rx, view, ending));
        Self {
            #[cfg(feature = "blood-monitor")]
            monitor: None,
            tx, latest, stop, thread: Some(thread)
        }
    }
    pub fn view(&self) -> LinkView {
        self.latest.lock().map(|v| (**v).clone()).unwrap_or_default()
    }
    /// Shared immutable view: cheap to poll from UI loops when the graph
    /// has not changed.
    pub fn view_arc(&self) -> Arc<LinkView> {
        self.latest.lock().map(|v| v.clone()).unwrap_or_default()
    }
    pub fn send(&self, command: LinkCommand) -> Result<(), String> {
        self.tx.try_send(command).map_err(|e| match e {
            TrySendError::Full(_) => "LinX is busy; try again.".into(),
            TrySendError::Disconnected(_) => "LinX stopped. Reopen the app.".into(),
        })
    }
    /// Joins the worker; LinX's channels are released before this returns.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        #[cfg(feature = "blood-monitor")]
        if let Some((monitor, _)) = self.monitor.take() {
            let _ = monitor.join();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(feature = "perf-harness")]
impl LinkView {
    // Shared by the standalone GPUI fixture and the isolated Blood trial.
    // No LinkService, device or configuration access.
    fn set_fixture_level(&mut self, edit: LinkCommand) {
        match edit {
            LinkCommand::Level { channel, volume, mute } => {
                if let Some(level) = channel.checked_sub(1).and_then(|i| self.levels.get_mut(i as usize)) {
                    if let Some(volume) = volume { level.volume = volume; level.known = true; }
                    if let Some(mute) = mute { level.mute = mute; level.known = true; }
                }
            }
            LinkCommand::OutputLevel { name, volume, mute } => {
                if self.default_output.as_deref() == Some(name.as_str()) {
                    if let Some(volume) = volume {
                        self.output_volume = Some(volume.clamp(0.0, 1.0));
                    }
                    if let Some(mute) = mute {
                        self.output_mute = mute;
                    }
                }
            }
            LinkCommand::AppLevel { key, volume, mute } => {
                if let Some(app) = self.apps.iter_mut().find(|app| app.key == key) {
                    if let Some(volume) = volume { app.volume = Some((volume.clamp(0.0, 1.5) * 1000.0).round() as u16); }
                    if let Some(mute) = mute { app.mute = mute; }
                }
            }
            _ => unreachable!("fixture level command"),
        }
    }
}

#[cfg(feature = "perf-harness")]
fn synthetic_run(
    rx: mpsc::Receiver<LinkCommand>,
    latest: Arc<Mutex<Arc<LinkView>>>,
    ending: Arc<AtomicBool>,
) {
    #[cfg(feature = "blood-monitor")]
    let mut trial = map::trial::Session::default();
    while !ending.load(Ordering::Acquire) {
        let Ok(command) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
        let Ok(shared) = latest.lock() else { continue };
        let mut view = (**shared).clone();
        match command {
            #[cfg(feature = "guarded-map")]
            LinkCommand::GuardedMap(request) => {
                request.reply(map::guarded::Status::Rejected(map::Rejection::Unavailable), None);
                continue;
            }
            #[cfg(feature = "blood-monitor")]
            LinkCommand::TrialMap(request) => {
                let receipt = trial.execute(&request, &mut view, Instant::now());
                drop(shared);
                if let Ok(mut shared) = latest.lock() {
                    *shared = Arc::new(view);
                    request.respond(receipt);
                }
                continue;
            }
            #[cfg(feature = "blood-monitor")]
            LinkCommand::CheckMap(_, reply) => {
                // The UI benchmark has no PipeWire graph to verify.
                let _ = reply.try_send(Err(map::Rejection::Unavailable));
                continue;
            }
            #[cfg(feature = "blood-monitor")]
            LinkCommand::ObserveMap(_, reply) => {
                let _ = reply.try_send(Err(map::Rejection::Unavailable));
                continue;
            }
            edit @ (LinkCommand::Level { .. } | LinkCommand::OutputLevel { .. } | LinkCommand::AppLevel { .. }) => {
                view.set_fixture_level(edit);
            }
            LinkCommand::Connect => { view.phase = Phase::Running; view.message = None; }
            LinkCommand::Pause => { view.phase = Phase::Paused; }
            LinkCommand::Assign(key, channel) => {
                if let Some(app) = view.apps.iter_mut().find(|app| app.key == key) {
                    app.channel = channel;
                    app.remembered = (channel > 0).then_some(channel);
                }
            }
            LinkCommand::AutoConnect(value) => view.auto_connect = value,
            LinkCommand::DefaultOutput(name) => view.default_output = Some(name),
            LinkCommand::Place(key, target) => {
                if let Some(app) = view.apps.iter_mut().find(|app| app.key == key) {
                    app.pinned = target;
                }
            }
            LinkCommand::PlaceAll(target) => {
                for app in &mut view.apps {
                    app.pinned = target.clone();
                    if let Some(Target::Channel(channel)) = target { app.channel = channel; }
                    if target.is_none() { app.channel = 0; }
                }
            }
            LinkCommand::Restore { key, pinned, remembered } => {
                if let Some(app) = view.apps.iter_mut().find(|app| app.key == key) {
                    app.pinned = pinned;
                    app.remembered = remembered;
                    app.channel = remembered.unwrap_or(0);
                }
            }
        }
        drop(shared);
        if let Ok(mut shared) = latest.lock() {
            *shared = Arc::new(view);
        }
    }
}
impl Drop for LinkWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

// Keep both failures until their respective stores succeed. A later
// success may retire our own warning, but never an unrelated command error.
#[derive(Default)]
struct SaveFailures {
    channels: Option<String>,
    placements: Option<String>,
}

impl SaveFailures {
    fn warning(&self) -> Option<&String> {
        self.placements.as_ref().or(self.channels.as_ref())
    }

    fn update(
        &mut self,
        message: &mut Option<String>,
        channels: Option<Result<(), String>>,
        placements: Option<Result<(), String>>,
    ) {
        let showing = message.is_some() && message.as_ref() == self.warning();
        let failed = matches!(channels, Some(Err(_))) || matches!(placements, Some(Err(_)));
        if let Some(result) = channels {
            self.channels = result.err().map(|e| format!("Could not save channel choices: {e}"));
        }
        if let Some(result) = placements {
            self.placements = result.err().map(|e| format!("Could not save placements: {e}"));
        }
        if showing || failed {
            *message = self.warning().cloned();
        }
    }
}

fn run(rx: mpsc::Receiver<LinkCommand>, latest: Arc<Mutex<Arc<LinkView>>>, ending: Arc<AtomicBool>) {
    let mut preferences = crate::preferences::Preferences::user_path()
        .ok_or_else(|| "No user configuration directory.".to_string())
        .and_then(crate::preferences::Preferences::load);
    let mut view = LinkView {
        auto_connect: preferences.as_ref().map(|(_, enabled)| *enabled).unwrap_or(true),
        ..Default::default()
    };
    if let Err(error) = &preferences {
        view.message = Some(error.clone());
    }
    let store = ChannelStore::user();
    let mut remembered = store.load();
    let placements = PlacementStore::user();
    let (mut pinned, mut released) = placements.load();
    let mut service: Option<LinkService> = None;
    // Connect at launch only when automatic connection is enabled.
    let mut want = view.auto_connect;
    if !want {
        view.phase = Phase::Paused;
    }
    let mut retry_at = Instant::now();
    let mut next_tick = Instant::now();
    #[cfg(feature = "guarded-map")]
    let mut routes = map::guarded::Session::default();
    // Keep unsaved state across ticks. A later move cannot claim success
    // just because an earlier failed save left the in-memory copy current.
    let mut unsaved = SaveFailures::default();
    let publish = |view: &LinkView| {
        let mut latest = latest.lock().ok()?;
        let published = Arc::new(view.clone());
        *latest = published.clone();
        Some(published)
    };
    while !ending.load(Ordering::Acquire) {
        let wait = next_tick.saturating_duration_since(Instant::now());
        #[cfg(feature = "guarded-map")]
        let wait = routes.delay(wait);
        let received = rx.recv_timeout(wait);
        // Validate the desktop request before it can interrupt routing.
        // Reuse the native commands and report only the published outcome.
        #[cfg(feature = "blood-control")]
        let (received, desktop) = match received {
            Ok(LinkCommand::GuardedMap(request)) if request.is_desktop() => {
                match routes.desktop_command(&request, &view) {
                    Some(command) => (Ok(command), Some(request)),
                    None => (Err(mpsc::RecvTimeoutError::Timeout), None),
                }
            }
            other => (other, None),
        };
        #[cfg(feature = "guarded-map")]
        if matches!(&received, Ok(LinkCommand::Pause | LinkCommand::Assign(..) |
            LinkCommand::DefaultOutput(_) | LinkCommand::Place(..) |
            LinkCommand::PlaceAll(_) | LinkCommand::Restore { .. })) {
            routes.interrupt(service.as_mut());
        }
        #[cfg(feature = "blood-control")]
        if matches!(&received, Ok(LinkCommand::Level { .. } | LinkCommand::OutputLevel { .. } |
            LinkCommand::AppLevel { .. })) {
            routes.interrupt_level(service.as_mut());
        }
        match received {
            Ok(command) => match command {
                #[cfg(feature = "guarded-map")]
                LinkCommand::GuardedMap(request) => {
                    routes.start(request, &view, service.as_mut());
                }
                #[cfg(all(feature = "blood-monitor", feature = "perf-harness"))]
                LinkCommand::TrialMap(request) => {
                    request.deny();
                    if Instant::now() < next_tick { continue; }
                }
                #[cfg(feature = "blood-monitor")]
                LinkCommand::CheckMap(check, reply) => {
                    let result = service.as_mut()
                        .ok_or(map::Rejection::Unavailable)
                        .and_then(|s| check.validate(&view, s));
                    let _ = reply.try_send(result);
                    // A preflight must not save preferences, drive a routing
                    // cycle early or publish a speculative view.
                    if Instant::now() < next_tick { continue; }
                }
                #[cfg(feature = "blood-monitor")]
                LinkCommand::ObserveMap(check, reply) => {
                    let result = service.as_mut()
                        .ok_or(map::Rejection::Unavailable)
                        .and_then(|s| s.routing_snapshot().map_err(|_| map::Rejection::Unavailable))
                        .and_then(|routing| check.observe(&view, &routing));
                    let _ = reply.try_send(result);
                    if Instant::now() < next_tick { continue; }
                }
                LinkCommand::Connect => {
                    want = true;
                    retry_at = Instant::now();
                    view.message = None;
                }
                LinkCommand::Pause => {
                    #[cfg(feature = "guarded-map")]
                    routes.disconnected();
                    want = false;
                    if let Some(s) = service.take() {
                        remembered = s.remembered().clone();
                        pinned = s.pinned().clone();
                        released = s.released().clone();
                    }
                    view.phase = Phase::Paused;
                    view.message = Some("Link paused. Applications use your normal output.".into());
                }
                LinkCommand::Assign(key, channel) => {
                    let result = match service.as_mut() {
                        Some(s) => s.assign(&key, channel),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::Level {
                    channel,
                    volume,
                    mute,
                } => {
                    let result = match service.as_mut() {
                        Some(s) => s.set_level(channel, volume, mute),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::DefaultOutput(name) => {
                    let result = match service.as_mut() {
                        Some(s) => s.set_default_output(&name),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::OutputLevel { name, volume, mute } => {
                    // Dragging a fader sends many; a stale one is not worth a message.
                    if let Some(s) = service.as_mut() {
                        let _ = s.set_output_level(&name, volume, mute);
                    }
                }
                LinkCommand::Place(key, target) => {
                    let result = match service.as_mut() {
                        Some(s) => s.place(&key, target),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::PlaceAll(target) => {
                    let result = match service.as_mut() {
                        Some(s) => s.place_all(target),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::AppLevel { key, volume, mute } => {
                    // Scrolling sends many; a stale one is not worth a message.
                    if let Some(s) = service.as_mut() {
                        let _ = s.set_app_level(&key, volume, mute);
                    }
                }
                LinkCommand::Restore { key, pinned, remembered } => {
                    let result = match service.as_mut() {
                        Some(s) => s.restore(&key, pinned, remembered),
                        None => Err("Connect LinX first.".into()),
                    };
                    view.message = result.err();
                }
                LinkCommand::AutoConnect(enabled) => {
                    view.auto_connect = enabled;
                    view.message = match preferences.as_mut() {
                        Ok((store, _)) => store.save(enabled).err(),
                        Err(error) => Some(error.clone()),
                    };
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        #[cfg(feature = "guarded-map")]
        if routes.waiting(service.as_mut()) { continue; }
        let due = Instant::now() >= next_tick || service.is_none();
        #[cfg(feature = "guarded-map")]
        let due = due && !routes.publishing();
        if due {
            next_tick = Instant::now() + TICK;
            if want && service.is_none() && Instant::now() >= retry_at {
                match LinkService::connect(remembered.clone(), pinned.clone(), released.clone()) {
                    Ok(s) => {
                        eprintln!("LinX connected");
                        #[cfg(feature = "blood-monitor")]
                        {
                            view.graph_epoch += 1;
                        }
                        service = Some(s);
                    }
                    Err(error) => {
                        eprintln!("LinX connect failed: {error}");
                        view.phase = Phase::Retrying;
                        view.audio_error = Some(error);
                        retry_at = Instant::now() + RETRY;
                    }
                }
            } else if let Some(s) = service.as_mut() {
                if let Err(error) = s.tick() {
                    // PipeWire went away: release and reconnect automatically.
                    #[cfg(feature = "guarded-map")]
                    routes.disconnected();
                    eprintln!("LinX lost PipeWire: {error}");
                    remembered = s.remembered().clone();
                    pinned = s.pinned().clone();
                    released = s.released().clone();
                    service = None;
                    view.phase = Phase::Retrying;
                    view.audio_error = Some(error);
                    retry_at = Instant::now() + RETRY;
                }
            }
        }
        if let Some(s) = service.as_ref() {
            let save_channels = s.remembered() != &remembered;
            let save_placements = s.pinned() != &pinned || s.released() != &released;
            #[cfg(feature = "guarded-map")]
            let save_channels = save_channels || (unsaved.channels.is_some() && routes.confirming());
            #[cfg(feature = "guarded-map")]
            let save_placements = save_placements || (unsaved.placements.is_some() && routes.confirming());
            if save_channels || save_placements {
                let channels = save_channels.then(|| {
                    remembered = s.remembered().clone();
                    store.save(&remembered)
                });
                let devices = save_placements.then(|| {
                    pinned = s.pinned().clone();
                    released = s.released().clone();
                    placements.save(&pinned, &released)
                });
                unsaved.update(&mut view.message, channels, devices);
            }
            #[cfg(feature = "guarded-map")]
            routes.refresh_undo(s);
            fill(&mut view, s);
        } else {
            view.apps.clear();
            view.outputs.clear();
            view.default_output = None;
            view.local_output = false;
            view.output_volume = None;
            view.output_mute = false;
            view.meters = Default::default();
            view.out_meters = Default::default();
            view.levels = Default::default();
            view.audio_ready = false;
            view.studio = false;
            view.transport = Transport::Off;
            view.control = Control::Absent;
            view.host = false;
            view.last_reply = None;
            view.beacn = Beacn::default();
            view.link_out = LinkOut::default();
        }
        #[cfg(feature = "blood-control")]
        {
            view.guarded_undo = if unsaved.warning().is_some() {
                None
            } else {
                routes.undo_id()
            };
        }
        let _published = publish(&view);
        #[cfg(feature = "blood-control")]
        if let Some(request) = desktop {
            request.desktop_published(_published.as_ref());
        }
        #[cfg(feature = "guarded-map")]
        routes.published(unsaved.warning().is_none(), _published.as_ref());
    }
    #[cfg(feature = "guarded-map")]
    routes.disconnected();
    drop(service); // releases channels; streams return to desktop output
    view.phase = Phase::Paused;
    view.apps.clear();
    view.meters = Default::default();
    view.out_meters = Default::default();
    view.last_reply = None;
    view.beacn = Beacn::default();
    view.link_out = LinkOut::default();
    let _ = publish(&view);
}

fn fill(view: &mut LinkView, service: &LinkService) {
    let state = service.state();
    view.phase = Phase::Running;
    view.studio = state.studio;
    view.transport = state.bus.transport;
    view.audio_ready = state.bus.complete();
    view.audio_error = state.bus.error.clone();
    view.control = state.control;
    view.host = state.host;
    view.control_error = state.control_error.clone();
    view.exchanges = state.exchanges;
    view.last_reply = state.last_reply;
    view.beacn = state.beacn.clone();
    view.link_out = state.bus.link_out.clone();
    view.levels = state.bus.levels;
    // The desktop's own outputs, then LinX as one device: choosing it means
    // the whole LinX setup, not one channel.
    view.outputs = state
        .outputs
        .iter()
        .filter(|o| !is_linx_output(&o.name))
        .map(|o| OutputChoice {
            name: o.name.clone(),
            description: o.description.clone(),
            #[cfg(feature = "blood-monitor")]
            object: Some((o.node, o.serial)),
        })
        .collect();
    if let Some(linx) = state.outputs.iter().find(|o| is_linx_output(&o.name)) {
        view.outputs.push(OutputChoice {
            name: linx.name.clone(),
            description: LINX_OUTPUT.into(),
            #[cfg(feature = "blood-monitor")]
            object: None,
        });
    }
    view.default_output = match &state.default_output {
        Some(name) if is_linx_output(name) => view
            .outputs
            .iter()
            .find(|o| is_linx_output(&o.name))
            .map(|o| o.name.clone()),
        other => other.clone(),
    };
    view.local_output = state.local_output;
    let active_output = state.default_output.as_ref().and_then(|name| {
        state.outputs.iter().find(|o| &o.name == name)
    });
    view.output_volume = active_output.and_then(|o| o.volume);
    view.output_mute = active_output.is_some_and(|o| o.mute);
    view.apps = state
        .apps
        .iter()
        .map(|a| LinkApp {
            key: a.key.clone(),
            name: a.name.clone(),
            channel: a.channel,
            remembered: a.remembered,
            pinned: a.pinned.clone(),
            running: a.running,
            streams: a.streams.len(),
            icon: a.icon.clone(),
            binary: a.binary.clone(),
            volume: a.volume,
            mute: a.mute,
        })
        .collect();
    #[cfg(feature = "blood-monitor")]
    {
        let index = view.map.updated(
            view,
            state.bus.generation,
            state.apps.iter().map(|app| {
                let streams = app.streams.iter().map(|s| (s.node, s.serial)).collect();
                (app.key.as_str(), streams)
            }),
        );
        #[cfg(feature = "guarded-map")]
        let index = {
            let mut index = index;
            index.origin.clone_from(service.map_origin());
            #[cfg(feature = "blood-control")]
            {
                index.stream_levels = state.apps.iter().flat_map(|app| &app.streams)
                    .filter_map(|s| Some(((s.node, s.serial), (s.volume?, s.mute))))
                    .collect();
            }
            index
        };
        view.map = Arc::new(index);
    }
    for channel in 1..=CHANNELS {
        view.meters[channel as usize - 1] = service.meter(channel);
        view.out_meters[channel as usize - 1] = service.out_meter(channel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "perf-harness")]
    #[test]
    fn compact_benchmark_matches_blood_inventory_without_shrinking_the_picker() {
        for active in [false, true] {
            let v = synthetic_fixture(4, active);
            assert_eq!(v.apps.len(), 4);
            assert_eq!(v.outputs.len(), 2);
            assert_eq!(v.outputs[0].description, "Speakers");
            assert_eq!(v.outputs[1].description, "Headset");
            for (i, app) in v.apps.iter().enumerate() {
                assert_eq!(app.name, ["Firefox", "Spotify", "Discord", "Steam"][i]);
                assert_eq!(app.volume, Some([800, 650, 750, 900][i]));
                assert_eq!(app.channel as usize, i + 1);
                assert_eq!(app.remembered, Some(app.channel));
                assert_eq!(app.running, active);
                assert!(!app.mute);
            }
            let large = synthetic_fixture(32, active);
            assert_eq!((large.apps.len(), large.outputs.len()), (32, 6));
            assert_eq!(large.apps[0].channel, 0);
        }
    }

    #[test]
    fn successful_saves_retire_only_their_own_warnings() {
        let mut unsaved = SaveFailures::default();
        let mut message = None;
        unsaved.update(&mut message, Some(Err("first".into())), Some(Err("second".into())));
        assert_eq!(message.as_deref(), Some("Could not save placements: second"));
        unsaved.update(&mut message, None, Some(Ok(())));
        assert_eq!(message.as_deref(), Some("Could not save channel choices: first"));
        message = Some("Device disconnected".into());
        unsaved.update(&mut message, Some(Ok(())), None);
        assert!(unsaved.warning().is_none());
        assert_eq!(message.as_deref(), Some("Device disconnected"));
    }

    #[test]
    fn placements_round_trip_and_ignore_bad_lines() {
        let placements = BTreeMap::from([
            ("Spotify".to_string(), Target::Device("alsa_output.pci-0000.analog-stereo".into())),
            ("Game\tX".to_string(), Target::Channel(3)),
        ]);
        let released: BTreeSet<String> = ["Discord".to_string()].into();
        assert_eq!(parse_placements(&format_placements(&placements, &released)), (placements, released));
        assert!(parse_placements("other=1\nchannel\t1\t41").0.is_empty());
        let (parsed, released) = parse_placements(
            "linx-placements=1\nchannel\t9\t41\ndevice\tzz\t41\nwhat\t1\t41\nchannel\t2\t42\nreleased\t-\t43\n",
        );
        assert_eq!(parsed, BTreeMap::from([("B".to_string(), Target::Channel(2))]));
        assert_eq!(released, BTreeSet::from(["C".to_string()]));
    }
    #[test]
    fn hidden_outputs_round_trip_and_ignore_bad_lines() {
        let hidden: std::collections::BTreeSet<String> =
            ["alsa_output.hdmi-stereo".to_owned(), "odd\tname".to_owned()].into();
        assert_eq!(parse_hidden(&format_hidden(&hidden)), hidden);
        assert!(parse_hidden("something-else=1\n6869").is_empty());
        assert_eq!(parse_hidden("linx-hidden-outputs=1\nzz\n686\naé1\n6869\n").len(), 1);
    }
    #[test]
    fn visibility_save_error_keeps_the_published_menu() {
        let store = HiddenOutputs { path: None };
        let mut hidden = BTreeSet::from(["Headset".to_owned()]);
        let before = hidden.clone();
        assert!(store.set_hidden(&mut hidden, "Headset", false).is_err());
        assert!(store.set_hidden(&mut hidden, "Speakers", true).is_err());
        assert_eq!(hidden, before);
    }
    #[test]
    fn channel_memory_round_trips_and_ignores_bad_lines() {
        let channels = BTreeMap::from([
            ("Firefox".to_string(), 2u8),
            ("Tab\tName ü".to_string(), 4u8),
        ]);
        let text = format_channels(&channels);
        assert_eq!(parse_channels(&text), channels);
        assert!(parse_channels("other=1\n2\t41\n").is_empty());
        let parsed = parse_channels("linx-channels=1\n9\t41\n2\tzz\n3\t41\nnot a line\n");
        assert_eq!(parsed, BTreeMap::from([("A".to_string(), 3u8)]));
        // A damaged key with a wide character once stopped the loader.
        let parsed = parse_channels("linx-channels=1\n3\ta\u{e9}1\n2\t42\n");
        assert_eq!(parsed, BTreeMap::from([("B".to_string(), 2u8)]));
    }
}
