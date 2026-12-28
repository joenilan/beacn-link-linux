//! Optional one-way display feed. The normal Link worker is the only owner of
//! PipeWire, Studio and settings. Never put a sender for LinkCommand here.
use super::{LinkApp, LinkView, LinkWorker, Phase, Target};
use beacn_link_protocol::metering::{Freshness, Mailbox, Reading};
use std::{
    collections::BTreeSet,
    io,
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};

// LXV2, little endian. See experiments/blood-console/console/monitor.blood.
// One datagram is a complete snapshot, so skipped frames cannot mix two graphs.
const HEADER: usize = 216;
const PAGE: usize = 512;
const OUTPUT: usize = 48;
const OUTPUT_LABEL: usize = OUTPUT - 4;
// The trailing NUL stays at 43 for earlier readers. When byte 5 has
// OUTPUT_INFO, labels end by 41 and byte 42 holds current/hidden bits.
const OUTPUT_FLAGS: usize = OUTPUT_LABEL - 2;
const OUTPUT_INFO: u8 = 4;
const STUDIO_PRESENT: u8 = 8;
const STUDIO_CURRENT: u8 = 16;
const STUDIO_HIDDEN: u8 = 32;
const STUDIO_READY: u8 = 64;
const MIXER_INFO: u8 = 128;
const MAX_PAGES: usize = 64;
const PERIOD: Duration = Duration::from_millis(33);

// The graphical owner supplies an optional, per-window settings socket.
// Inherit it only in the direct child. The reader receives snapshots only.
pub(super) fn pass_settings(cmd: &mut Command, peer: Option<UnixDatagram>) -> io::Result<()> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    cmd.env_remove("LINX_SETTINGS_FD");
    let Some(peer) = peer else { return Ok(()) };
    let fd = peer.as_raw_fd();
    if fd < 3 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    cmd.env("LINX_SETTINGS_FD", fd.to_string());
    // SAFETY: the closure owns the peer through spawn. Only async-signal-safe
    // fcntl runs after fork. The parent's descriptor stays close-on-exec.
    unsafe {
        cmd.pre_exec(move || {
            unsafe extern "C" {
                fn fcntl(fd: i32, cmd: i32, ...) -> i32;
            }
            const F_SETFD: i32 = 2; // Linux
            if fcntl(peer.as_raw_fd(), F_SETFD, 0i32) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

impl LinkWorker {
    /// A closed reader may be replaced on demand. Never claim a guarded
    /// console's slot, even if its sender has already exited.
    pub fn can_reopen_blood_monitor(&self) -> bool {
        !self.stop.load(Ordering::Acquire)
            && matches!(&self.monitor, Some((task, super::FeedOwner::Reader(_))) if task.is_finished())
    }

    /// Start the opted-in reader at startup or after an explicit tray click.
    pub fn start_blood_monitor(
        &mut self,
        hidden: &BTreeSet<String>,
        settings: Option<UnixDatagram>,
    ) -> bool {
        let Some(exe) = std::env::var_os("LINX_BLOOD_MONITOR").map(PathBuf::from) else {
            return false;
        };
        if !exe.is_absolute() {
            eprintln!("LinX monitor needs an absolute path to the preview executable");
            return false;
        }
        if self.stop.load(Ordering::Acquire)
            || (self.monitor.is_some() && !self.can_reopen_blood_monitor())
        {
            return false;
        }
        let latest = self.latest.clone();
        let stop = self.stop.clone();
        let (preferences, updates) = std::sync::mpsc::channel();
        let hidden = hidden.clone();
        let task = move || -> io::Result<()> {
            let (tx, rx) = UnixDatagram::pair()?;
            tx.set_nonblocking(true)?;
            // No listening socket, filesystem snapshot, session token or PCM.
            let mut command = Command::new(exe);
            pass_settings(&mut command, settings)?;
            let mut child = command
                .env_remove("LINX_BLOOD_MONITOR")
                .env_remove("LINX_BLOOD_CONTROL")
                .env_remove("LINX_MAP_CONTROL")
                .env_remove("LINX_MAP_TRIAL")
                .env("LINX_MONITOR_READER", "1")
                .stdin(Stdio::from(OwnedFd::from(rx)))
                .spawn()?;
            drop(command);
            let mut stream = Encoder::default();
            stream.set_hidden(hidden);
            let mut deadline = Instant::now();
            let mut result = Ok(());
            while !stop.load(Ordering::Acquire) && child.try_wait()?.is_none() {
                let Ok(view) = latest.lock().map(|v| v.clone()) else {
                    break;
                };
                if let Some(hidden) = updates.try_iter().last() {
                    stream.set_hidden(hidden);
                }
                let data = stream.frame(view, Instant::now());
                match tx.send(data) {
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
                deadline += PERIOD;
                let now = Instant::now();
                if deadline < now {
                    deadline = now + PERIOD;
                }
                thread::sleep(deadline.saturating_duration_since(now));
            }
            let _ = tx.send(b"LXBY");
            // The socket can close before the child exits. Reap that child
            // before offering another window, without blocking audio shutdown.
            while !stop.load(Ordering::Acquire) && child.try_wait()?.is_none() {
                thread::sleep(PERIOD);
            }
            result
        };
        match thread::Builder::new()
            .name("linx-blood-view".into())
            .spawn(move || {
                if let Err(e) = task() {
                    eprintln!("LinX monitor stopped: {e}");
                }
            }) {
            Ok(handle) => {
                let reader = super::FeedOwner::Reader(preferences);
                if let Some((finished, _)) = self.monitor.replace((handle, reader)) {
                    let _ = finished.join();
                }
                true
            }
            Err(e) => {
                eprintln!("LinX monitor unavailable: {e}");
                false
            }
        }
    }

    /// One-way GPUI preference updates. No control channel from the viewer.
    pub fn publish_hidden_outputs(&self, hidden: &BTreeSet<String>) {
        if let Some((_, feed)) = &self.monitor {
            match feed {
                super::FeedOwner::Reader(tx) => {
                    let _ = tx.send(hidden.clone());
                }
                #[cfg(feature = "blood-control")]
                super::FeedOwner::Control { outputs, .. } => outputs.publish(hidden),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Encoder {
    last: Option<Arc<LinkView>>,
    frame: Vec<u8>,
    revision: u64,
    control: bool,
    #[cfg(feature = "blood-control")]
    desktop: bool,
    fresh: [Freshness; 8],
    hidden: BTreeSet<String>,
    visibility_changed: bool,
}

fn text(dst: &mut [u8], value: &str) {
    let mut len = 0;
    for ch in value.chars().filter(|c| !c.is_control()) {
        if len + ch.len_utf8() >= dst.len() {
            break;
        }
        len += ch.encode_utf8(&mut dst[len..]).len();
    }
}

fn icon(app: &LinkApp) -> &str {
    [&app.icon, &app.binary]
        .into_iter()
        .map(String::as_str)
        .find(|v| {
            !v.is_empty()
                && v.len() < 48
                && !v.starts_with('.')
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
        .unwrap_or("")
}

fn slot(view: &LinkView, n: usize) -> Option<&Arc<Mailbox>> {
    if n < 4 {
        view.meters[n].as_ref()
    } else {
        view.out_meters[n - 4].as_ref()
    }
}

fn channel(n: u8) -> u8 {
    if (1..=4).contains(&n) {
        n
    } else {
        0
    }
}

// A confirmed external change wins for display only. Leave the saved
// policy intact for future streams and fall back to it for idle apps.
pub(super) fn placement<'a>(v: &'a LinkView, app: &'a LinkApp) -> (u8, Option<&'a str>) {
    #[cfg(feature = "guarded-map")]
    if let Some(target) = v.map.observed_target(&app.key) {
        use beacn_link_protocol::link_bus::RouteTarget;
        match target {
            RouteTarget::Device(id) => {
                if let Some(output) = v
                    .outputs
                    .iter()
                    .find(|o| o.object == Some((id.node, id.serial)) && v.map.output(&o.name) != 0)
                {
                    return (0, Some(&output.name));
                }
            }
            RouteTarget::Link(n) => return (channel(n), None),
            RouteTarget::FollowDefault => return (0, None),
        }
    }
    let present = |name: &str| {
        v.outputs
            .iter()
            .any(|o| o.name == name && o.object.is_some())
    };
    match &app.pinned {
        Some(Target::Device(name)) if present(name) => (0, Some(name)),
        Some(Target::Channel(n)) => (channel(*n), None),
        _ if v.local_output => (0, v.default_output.as_deref().filter(|name| present(name))),
        Some(Target::Device(_)) => (channel(app.remembered.unwrap_or(0)), None),
        None => (channel(app.remembered.unwrap_or(app.channel)), None),
    }
}

#[derive(Default)]
pub(super) struct Bank<'a> {
    pub(super) devices: Vec<&'a str>,
    pub(super) apps: Vec<(&'a LinkApp, u8)>,
}

pub(super) struct Layout<'a> {
    pub(super) banks: Vec<Bank<'a>>,
    pub(super) truncated: bool,
    counts: [u16; 4],
    active: u8,
}

// The encoder and worker validate against exactly the same page boundaries.
pub(super) fn layout(v: &LinkView) -> Layout<'_> {
    // Four badges and two device slots per visual page. Keep an app on the
    // same page as its device, duplicating that device when a page is full.
    let mut banks = vec![Bank::default()];
    let mut counts = [0u16; 4];
    let mut active = 0u8;
    let mut truncated = false;
    for app in &v.apps {
        let (route, device) = placement(v, app);
        if route != 0 {
            let i = usize::from(route - 1);
            counts[i] = counts[i].saturating_add(1);
            if app.playing_on(route) {
                active |= 1 << i;
            }
        }
        let page = banks.iter().position(|b| {
            b.apps.len() < 4 && device.is_none_or(|d| b.devices.len() < 2 || b.devices.contains(&d))
        });
        let idx = match page {
            Some(i) => i,
            None if banks.len() < MAX_PAGES => {
                banks.push(Bank::default());
                banks.len() - 1
            }
            None => {
                truncated = true;
                continue;
            }
        };
        let bank = &mut banks[idx];
        let key = if let Some(d) = device {
            if !bank.devices.contains(&d) {
                bank.devices.push(d);
            }
            5 + bank.devices.iter().position(|x| *x == d).unwrap() as u8
        } else {
            route
        };
        bank.apps.push((app, key));
    }
    for output in v.outputs.iter().filter(|o| o.object.is_some()) {
        let name = output.name.as_str();
        if banks.iter().any(|b| b.devices.contains(&name)) {
            continue;
        }
        if let Some(b) = banks.iter_mut().find(|b| b.devices.len() < 2) {
            b.devices.push(name);
        } else if banks.len() < MAX_PAGES {
            banks.push(Bank {
                devices: vec![name],
                ..Default::default()
            });
        } else {
            truncated = true;
            break;
        }
    }
    Layout {
        banks,
        truncated,
        counts,
        active,
    }
}

#[cfg(test)]
fn inventory(v: &LinkView) -> Vec<u8> {
    inventory_with_visibility(v, &BTreeSet::new(), false)
}

fn inventory_with_visibility(v: &LinkView, hidden: &BTreeSet<String>, _control: bool) -> Vec<u8> {
    let mut header = [0u8; HEADER];
    header[..4].copy_from_slice(b"LXV2");
    header[4] = match v.phase {
        Phase::Starting => 1,
        Phase::Running => 2,
        Phase::Paused => 3,
        Phase::Retrying => 4,
    };
    header[5] = u8::from(v.local_output) | OUTPUT_INFO | MIXER_INFO;
    // LXV2 display metadata in the first meter's padding. The status and
    // count can change without invalidating a drag or authorizing a command.
    // Older readers skip these bytes and older senders leave them zero.
    header[49] = match (v.host, v.studio) {
        (true, _) => 3,
        (false, true) => 2,
        (false, false) => 1,
    };
    let linked = v.apps.iter().filter(|a| a.channel > 0).count();
    header[50..52].copy_from_slice(&u16::try_from(linked).unwrap_or(u16::MAX).to_le_bytes());
    // Reuse the reserved padding between send level fields. The active
    // device token still lives in its output record, even on a later page.
    if v.phase == Phase::Running && v.local_output {
        if let Some(volume) = v.output_volume.filter(|v| v.is_finite() && *v >= 0.) {
            let linear = (volume.min(1.) * u16::MAX as f32).round() as u16;
            header[18..20].copy_from_slice(&linear.to_le_bytes());
            header[26] = 1 | (u8::from(v.output_mute) << 1);
        }
    }
    let current = v.default_output.as_deref();
    let mut grouped = v.outputs.iter().filter(|o| o.object.is_none());
    if let Some(studio) = grouped.next().filter(|studio| {
        grouped.next().is_none()
            && !studio.name.is_empty()
            && v.outputs.iter().filter(|o| o.name == studio.name).count() == 1
    }) {
        header[5] |= STUDIO_PRESENT;
        if current == Some(studio.name.as_str()) {
            header[5] |= STUDIO_CURRENT;
        } else if hidden.contains(&studio.name) {
            header[5] |= STUDIO_HIDDEN;
        }
        if v.studio && v.audio_ready {
            header[5] |= STUDIO_READY;
        }
    }
    for (i, level) in v.levels.iter().enumerate() {
        let at = 16 + i * 8;
        if v.phase == Phase::Running
            && level.known
            && level.volume.is_finite()
            && level.volume >= 0.
        {
            header[at] = 1;
            header[at + 1] = u8::from(level.mute);
            header[at + 4..at + 8].copy_from_slice(&level.volume.clamp(0., 1.).to_le_bytes());
        }
    }
    let Layout {
        banks,
        truncated,
        counts,
        active,
    } = layout(v);
    header[5] |= u8::from(truncated) << 1;
    header[7] = active;
    header[6] = banks.len() as u8;
    for (i, n) in counts.iter().enumerate() {
        header[8 + i * 2..10 + i * 2].copy_from_slice(&n.to_le_bytes());
    }
    let mut bytes = Vec::from(header);
    for bank in banks {
        let mut page = [0u8; PAGE];
        for (i, name) in bank.devices.iter().enumerate() {
            if let Some(o) = v
                .outputs
                .iter()
                .find(|o| o.name == *name && o.object.is_some())
            {
                let record = &mut page[i * OUTPUT..(i + 1) * OUTPUT];
                text(&mut record[..OUTPUT_FLAGS], &o.description);
                if record[0] == 0 {
                    text(&mut record[..OUTPUT_FLAGS], "Output");
                }
                let id = v.map.output(name);
                // An ambiguous name has no authority to identify the
                // default, hide a row or select a replacement.
                if id != 0 && current == Some(*name) {
                    record[OUTPUT_FLAGS] = 1;
                } else if id != 0 && hidden.contains(*name) {
                    record[OUTPUT_FLAGS] = 2;
                }
                record[OUTPUT_LABEL..].copy_from_slice(&id.to_le_bytes());
            }
        }
        for (i, (app, key)) in bank.apps.iter().enumerate() {
            let at = 96 + i * 104;
            page[at] = *key;
            page[at + 1] = 1 | (u8::from(app.running) << 1) | (u8::from(app.mute) << 2);
            page[at + 2] = app.volume.map_or(255, |v| ((v.min(1000) + 5) / 10) as u8);
            // Don't invite a group edit when only some streams have Props.
            #[cfg(feature = "blood-control")]
            if _control && !v.map.levels_known(&app.key) {
                page[at + 2] = 255;
            }
            page[at + 3] = channel(app.remembered.unwrap_or(0));
            let id = v.map.row(&app.key);
            page[at + 4..at + 8].copy_from_slice(&id.to_le_bytes());
            text(&mut page[at + 8..at + 56], &app.name);
            text(&mut page[at + 56..at + 104], icon(app));
        }
        bytes.extend_from_slice(&page);
    }
    bytes
}

fn write_meter(dst: &mut [u8], reading: Option<Reading>) {
    // Bytes 1..4 belong to the display header, not the level samples.
    dst[0] = 0;
    dst[4..].fill(0);
    if let Some(r) = reading {
        dst[0] = 1;
        for (chunk, n) in dst[4..]
            .chunks_exact_mut(4)
            .zip(r.peak.into_iter().chain(r.rms))
        {
            chunk.copy_from_slice(&n.to_le_bytes());
        }
    }
}

impl Encoder {
    #[cfg(feature = "blood-control")]
    pub(super) fn for_control() -> Self {
        Self {
            control: true,
            ..Self::default()
        }
    }

    #[cfg(feature = "blood-control")]
    pub(super) fn enable_desktop(&mut self) {
        self.desktop = true;
        // Re-encode even if only the negotiated capability has changed.
        self.visibility_changed = true;
    }

    // Bytes 42 and 43 are reserved padding in the fourth send. A shortcut
    // wakes the active window without becoming an inventory revision.
    #[cfg(feature = "blood-control")]
    pub(super) fn control_frame(&mut self, view: Arc<LinkView>, now: Instant, parity: u8) -> &[u8] {
        self.frame(view, now);
        self.frame[43] = parity;
        &self.frame
    }

    #[cfg(feature = "perf-harness")]
    pub(super) fn hidden(&self) -> &BTreeSet<String> {
        &self.hidden
    }

    pub(super) fn set_hidden(&mut self, hidden: BTreeSet<String>) {
        if self.hidden != hidden {
            self.hidden = hidden;
            self.visibility_changed = true;
        }
    }

    pub(super) fn frame(&mut self, view: Arc<LinkView>, now: Instant) -> &[u8] {
        if self.visibility_changed
            || !self
                .last
                .as_ref()
                .is_some_and(|prev| Arc::ptr_eq(prev, &view))
        {
            for n in 0..8 {
                let old = self.last.as_deref().and_then(|v| slot(v, n));
                if !matches!((old, slot(&view,n)), (Some(a),Some(b)) if Arc::ptr_eq(a,b)) {
                    self.fresh[n] = Freshness::default();
                }
            }
            let next = inventory_with_visibility(&view, &self.hidden, self.control);
            // This bit can retire a stale prompt even when GPUI canceled
            // undo without changing any visible app or device.
            #[cfg(feature = "blood-control")]
            let next = if self.control {
                let mut next = next;
                next[27] = u8::from(view.guarded_undo.is_some());
                next[34] = if self.desktop { 3 } else { 1 }; // levels, desktop lifecycle
                next[35] = 1; // guarded output menu supported
                next[42] = 2; // LXK2 window ownership and acknowledgements
                next[43] = self.frame.get(43).copied().unwrap_or(0);
                next
            } else {
                next
            };
            self.visibility_changed = false;
            #[cfg(feature = "blood-control")]
            let private_change = self.control
                && self.last.as_ref().is_some_and(|prev| {
                    !Arc::ptr_eq(prev, &view)
                        && (!prev.same_routes(&view)
                            || prev.map.stream_levels != view.map.stream_levels
                            || prev.output_volume != view.output_volume)
                });
            #[cfg(not(feature = "blood-control"))]
            let private_change = false;
            if private_change
                || self.frame.get(..48) != next.get(..48)
                || self.frame.get(HEADER..) != next.get(HEADER..)
            {
                self.revision += 1;
            }
            self.frame = next;
            self.frame[208..216].copy_from_slice(&self.revision.to_le_bytes());
            self.last = Some(view.clone());
        }
        // Local playback hides the four mixer strips, but the map can still
        // have live, individually routed sends. Byte 7 spans every page.
        let active = self.frame[7];
        for n in 0..8 {
            let sample = slot(&view, n)
                .filter(|_| {
                    view.phase == Phase::Running
                        && (n >= 4 || !view.local_output || active & (1 << n) != 0)
                })
                .and_then(|m| m.read());
            let at = 48 + n * 20;
            write_meter(
                &mut self.frame[at..at + 20],
                self.fresh[n].accept(sample, now),
            );
        }
        &self.frame
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::link::{OutputChoice, LINX_OUTPUT};

    pub(in crate::link) fn stamp(v: &mut LinkView) {
        v.map = Arc::new(v.map.updated(
            v,
            77,
            v.apps.iter().map(|app| {
                let n: u32 = app.key.strip_prefix("key-").unwrap().parse().unwrap();
                (app.key.as_str(), vec![(n + 10, u64::from(n) + 100)])
            }),
        ));
    }

    fn stamped_inventory(view: &mut LinkView) -> Vec<u8> {
        stamp(view);
        inventory(view)
    }

    #[test]
    fn each_stereo_pair_expires_independently_and_local_playback_keeps_returns() {
        use beacn_link_protocol::metering::SyntheticMeter;
        let mut sources: [SyntheticMeter; 8] = Default::default();
        let mut view = sample();
        view.meters = std::array::from_fn(|i| Some(sources[i].reader()));
        view.out_meters = std::array::from_fn(|i| Some(sources[4 + i].reader()));
        let reading = |i: usize, sequence| {
            let peak = (i + 1) as f32 / 8.;
            Reading {
                sequence,
                peak: [peak, peak / 2.],
                rms: [peak / 4., peak / 8.],
                frames: 128,
            }
        };
        for (i, source) in sources.iter_mut().enumerate() {
            source.publish(reading(i, 2));
        }
        let check = |frame: &[u8], mask: u8| {
            for i in 0..8 {
                let slot = &frame[48 + i * 20..68 + i * 20];
                let present = mask & (1 << i) != 0;
                assert_eq!(slot[0], u8::from(present), "pair {i}");
                let sample = reading(i, 2);
                for (bytes, value) in slot[4..]
                    .chunks_exact(4)
                    .zip(sample.peak.into_iter().chain(sample.rms))
                {
                    assert_eq!(
                        f32::from_le_bytes(bytes.try_into().unwrap()),
                        if present { value } else { 0. },
                        "pair {i}"
                    );
                }
            }
        };
        let start = Instant::now();
        let mut encoder = Encoder::default();
        let view = Arc::new(view);
        check(encoder.frame(view.clone(), start), 0xff);
        for (i, source) in sources.iter_mut().enumerate() {
            if i != 2 && i != 7 {
                source.publish(reading(i, 4));
            }
        }
        let now = start + Duration::from_millis(251);
        check(encoder.frame(view.clone(), now), 0b0111_1011);
        let mut local = (*view).clone();
        local.local_output = true;
        sources[7].publish(reading(7, 4));
        check(encoder.frame(Arc::new(local), now), 0xf0);
        let mut paused = (*view).clone();
        paused.phase = Phase::Paused;
        check(encoder.frame(Arc::new(paused), now), 0);
    }

    #[test]
    fn a_single_observed_send_survives_a_local_default_and_expires_on_its_own() {
        use beacn_link_protocol::metering::SyntheticMeter;
        let mut v = sample();
        v.local_output = true;
        v.default_output = Some("Speakers".into());
        v.output_mute = true;
        for app in &mut v.apps {
            app.channel = 0;
        }
        let mut meters: [SyntheticMeter; 4] = Default::default();
        v.meters = std::array::from_fn(|i| Some(meters[i].reader()));
        let reading = Reading {
            sequence: 2,
            peak: [0.6, 0.8],
            rms: [0.2, 0.3],
            frames: 128,
        };
        for source in &mut meters {
            source.publish(reading);
        }
        let mut encoder = Encoder::default();
        let now = Instant::now();
        let check = |frame: &[u8], active: u8, present: u8| {
            assert_eq!(frame[5] & 1, 1);
            assert_eq!(frame[7], active);
            assert_eq!([frame[48], frame[68], frame[88], frame[108]], [0, present, 0, 0]);
        };
        v.apps[0].pinned = Some(Target::Channel(2));
        v.apps[0].remembered = Some(2);
        check(encoder.frame(Arc::new(v.clone()), now), 0, 0);
        v.apps[0].channel = 2;
        let current = Arc::new(v.clone());
        let frame = encoder.frame(current.clone(), now);
        check(frame, 2, 1);
        assert_eq!(frame[HEADER + 96], 2);
        assert_eq!(&frame[76..80], &0.8f32.to_le_bytes());
        let later = now + Duration::from_millis(251);
        check(encoder.frame(current.clone(), later), 2, 0);
        meters[1].publish(Reading { sequence: 4, ..reading });
        check(encoder.frame(current, later), 2, 1);
        v.apps[0].mute = true;
        check(encoder.frame(Arc::new(v.clone()), later), 0, 0);
        // Another app on the second page keeps the same aggregate send live.
        v.apps[4].channel = 2;
        v.apps[4].pinned = Some(Target::Channel(2));
        check(encoder.frame(Arc::new(v.clone()), later), 2, 1);
        v.apps[4].volume = Some(0);
        check(encoder.frame(Arc::new(v.clone()), later), 0, 0);
        v.apps[4].volume = Some(300);
        v.apps[4].running = false;
        check(encoder.frame(Arc::new(v), later), 0, 0);
    }

    #[test]
    fn local_status_and_link_count_survive_meter_writes_without_changing_route_identity() {
        let mut encoder = Encoder::default();
        let mut view = sample();
        view.local_output = true;
        view.host = true;
        view.apps[0].channel = 0;
        let now = Instant::now();
        let view = Arc::new(view);
        let first = encoder.frame(view.clone(), now).to_vec();
        assert_eq!(&first[48..52], &[0, 3, 6, 0]);
        assert_eq!(&encoder.frame(view.clone(), now)[48..52], &[0, 3, 6, 0]);
        let mut offline = (*view).clone();
        offline.host = false;
        let next = encoder.frame(Arc::new(offline.clone()), now);
        assert_eq!(&next[48..52], &[0, 2, 6, 0]);
        assert_eq!(&first[208..216], &next[208..216]);
        offline.studio = false;
        assert_eq!(encoder.frame(Arc::new(offline), now)[49], 1);
    }

    pub(in crate::link) fn sample() -> LinkView {
        let mut v = LinkView {
            phase: Phase::Running,
            studio: true,
            audio_ready: true,
            ..Default::default()
        };
        for (i, n) in ["Speakers", "Headset", "HDMI", "Monitor", LINX_OUTPUT]
            .into_iter()
            .enumerate()
        {
            v.outputs.push(OutputChoice {
                name: n.into(),
                description: n.into(),
                object: (n != LINX_OUTPUT).then_some((i as u32, 900 + i as u64)),
            });
        }
        for (i, (name, icon)) in [
            ("Music", "spotify"),
            ("Voice", "discord"),
            ("Browser", "firefox"),
            ("Player", "vlc"),
            ("Games", "steam"),
            ("Recorder", "obs"),
            ("Editor", "code"),
        ]
        .into_iter()
        .enumerate()
        {
            v.apps.push(LinkApp {
                key: format!("key-{i}"),
                name: name.into(),
                channel: (i % 4 + 1) as u8,
                remembered: Some((i % 4 + 1) as u8),
                pinned: None,
                running: i != 6,
                streams: 1,
                icon: icon.into(),
                binary: String::new(),
                volume: Some(850),
                mute: false,
            });
        }
        v.apps[3].pinned = Some(Target::Device("Speakers".into()));
        v.apps[5].pinned = Some(Target::Device("Headset".into()));
        for (i, level) in v.levels.iter_mut().enumerate() {
            level.known = true;
            level.volume = [0.5, 0.25, 1., 0.1][i];
        }
        stamp(&mut v);
        v
    }

    #[test]
    fn multiple_pages_keep_devices_and_channel_totals() {
        let v = sample();
        let data = inventory(&v);
        assert_eq!(&data[..8], b"LXV2\x02\xcc\x02\x07");
        assert_eq!(data.len(), HEADER + 2 * PAGE);
        assert_eq!(&data[8..16], &[2, 0, 1, 0, 2, 0, 0, 0]);
        assert_eq!(&data[HEADER..HEADER + 8], b"Speakers");
        assert_eq!(&data[HEADER + PAGE..HEADER + PAGE + 7], b"Headset");
        assert_eq!(data[HEADER + 96 + 104 * 3], 5);
        assert_eq!(data[HEADER + PAGE + 96 + 104], 5);
        assert!(!data.windows(5).any(|s| s == b"key-0"));
    }

    #[test]
    fn row_ids_survive_reorder_but_not_removal() {
        let mut v = sample();
        let old = v.map.row("key-0");
        v.apps.swap(0, 4);
        stamp(&mut v);
        assert_eq!(v.map.row("key-0"), old);
        let app = v.apps.remove(4);
        stamp(&mut v);
        v.apps.push(app);
        stamp(&mut v);
        assert_ne!(v.map.row("key-0"), old);
    }

    fn output_id(data: &[u8], page: usize, slot: usize) -> u32 {
        let at = HEADER + page * PAGE + slot * OUTPUT + OUTPUT_LABEL;
        u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn preferences_refresh_the_same_snapshot_and_do_not_duplicate_current_outputs() {
        let mut v = sample();
        v.apps[4].pinned = Some(Target::Device("Speakers".into()));
        v.outputs[1].description = "Speakers".into();
        v.default_output = Some(LINX_OUTPUT.into());
        let v = Arc::new(v);
        let mut stream = Encoder::default();
        let now = Instant::now();
        let before = stream.frame(v.clone(), now).to_vec();
        assert_eq!(before[5] & STUDIO_CURRENT, STUDIO_CURRENT);
        stream.set_hidden(BTreeSet::from([LINX_OUTPUT.into()]));
        assert_eq!(stream.frame(v.clone(), now), before);
        stream.set_hidden(BTreeSet::from([LINX_OUTPUT.into(), "Speakers".into()]));
        let hidden = stream.frame(v.clone(), now);
        assert_eq!(hidden[208], 2);
        assert_eq!(hidden[5] & STUDIO_HIDDEN, 0);
        for page in [0, 1] {
            assert_eq!(hidden[HEADER + page * PAGE + OUTPUT_FLAGS], 2);
            assert_eq!(output_id(hidden, page, 0), output_id(&before, 0, 0));
        }
        assert_eq!(hidden[HEADER + PAGE + OUTPUT + OUTPUT_FLAGS], 0);
        let mut local = (*v).clone();
        local.default_output = Some("Speakers".into());
        local.local_output = true;
        let local = stream.frame(Arc::new(local), now);
        assert_eq!(local[208], 3);
        assert_eq!(local[5] & (STUDIO_CURRENT | STUDIO_HIDDEN), STUDIO_HIDDEN);
        for page in [0, 1] {
            assert_eq!(local[HEADER + page * PAGE + OUTPUT_FLAGS], 1);
        }
    }

    #[test]
    fn ambiguous_studio_and_local_output_have_no_command_identity() {
        let mut v = sample();
        v.outputs.last_mut().unwrap().name = "Speakers".into();
        v.default_output = Some("Speakers".into());
        let bytes = stamped_inventory(&mut v);
        assert_eq!(bytes[5] & STUDIO_PRESENT, 0);
        assert_eq!(bytes[HEADER + OUTPUT_FLAGS], 0);
        assert_eq!(output_id(&bytes, 0, 0), 0);
    }

    #[test]
    fn instance_survives_reorder_and_repeated_pages_but_not_replacement() {
        let mut v = sample();
        // Same visible name, different node.name and instance.
        v.outputs[1].description = "Speakers".into();
        v.apps[4].pinned = Some(Target::Device("Speakers".into()));
        let first = stamped_inventory(&mut v);
        let speaker = output_id(&first, 0, 0);
        let headset = output_id(&first, 1, 1);
        assert_ne!(speaker, 0);
        assert_ne!(speaker, headset);
        assert_eq!(output_id(&first, 1, 0), speaker);
        v.outputs.swap(0, 1);
        v.apps[0].icon = "another-icon".into();
        v.outputs[1].description = "Renamed".into();
        let reordered = stamped_inventory(&mut v);
        assert_eq!(output_id(&reordered, 0, 0), speaker);
        assert_eq!(output_id(&reordered, 1, 1), headset);
        v.outputs[1].object = Some((0, 1234));
        let replaced = stamped_inventory(&mut v);
        let replacement = output_id(&replaced, 0, 0);
        assert_ne!(replacement, speaker);
        assert_eq!(output_id(&replaced, 1, 0), replacement);
        let removed = v.outputs.remove(1);
        stamp(&mut v);
        v.outputs.push(removed);
        assert_ne!(output_id(&stamped_inventory(&mut v), 0, 0), replacement);
    }

    #[test]
    fn reconnect_renews_app_and_output_ids_even_if_disconnect_was_skipped() {
        let mut v = sample();
        let mut encoder = Encoder::default();
        let now = Instant::now();
        let before = encoder.frame(Arc::new(v.clone()), now).to_vec();
        v.graph_epoch += 1;
        stamp(&mut v);
        let after = encoder.frame(Arc::new(v), now);
        assert_ne!(output_id(&before, 0, 0), output_id(after, 0, 0));
        assert_ne!(
            &before[HEADER + 100..HEADER + 104],
            &after[HEADER + 100..HEADER + 104]
        );
        assert_ne!(&before[208..216], &after[208..216]);
    }

    #[test]
    fn ambiguous_names_and_missing_serials_are_display_only() {
        let mut v = sample();
        v.outputs[0].description = "🎚".repeat(32);
        let first = stamped_inventory(&mut v);
        assert_eq!(first[HEADER + OUTPUT_LABEL - 1], 0);
        assert!(std::str::from_utf8(&first[HEADER..HEADER + OUTPUT_LABEL]).is_ok());
        let speaker = output_id(&first, 0, 0);
        let mut duplicate = v.outputs[0].clone();
        duplicate.object = Some((32, 1234));
        v.outputs.push(duplicate);
        assert_eq!(output_id(&stamped_inventory(&mut v), 0, 0), 0);
        v.outputs.pop();
        assert_ne!(output_id(&stamped_inventory(&mut v), 0, 0), speaker);
        v.outputs[0].object = Some((0, 0));
        let unknown = stamped_inventory(&mut v);
        assert_eq!(output_id(&unknown, 0, 0), 0);
        assert_ne!(unknown[HEADER], 0);
    }

    #[test]
    fn placement_resolves_missing_outputs_and_local_mode() {
        let mut v = sample();
        v.apps[3].pinned = Some(Target::Device("Absent".into()));
        assert_eq!(placement(&v, &v.apps[3]), (4, None));
        v.local_output = true;
        v.default_output = Some("HDMI".into());
        assert_eq!(placement(&v, &v.apps[3]), (0, Some("HDMI")));
        assert_eq!(placement(&v, &v.apps[5]), (0, Some("Headset")));
        assert_eq!(inventory(&v)[7], 0);
    }

    #[test]
    fn revision_only_changes_when_visible_inventory_changes() {
        let mut v = sample();
        let mut stream = Encoder::default();
        let now = Instant::now();
        let rev = |b: &[u8]| u64::from_le_bytes(b[208..216].try_into().unwrap());
        assert_eq!(rev(stream.frame(Arc::new(v.clone()), now)), 1);
        v.exchanges += 1;
        assert_eq!(rev(stream.frame(Arc::new(v.clone()), now)), 1);
        v.apps[2].running = false;
        assert_eq!(rev(stream.frame(Arc::new(v), now)), 2);
    }

    #[test]
    fn bounded_labels_icons_capacity_and_missing_samples() {
        let mut v = sample();
        v.apps[0].icon = "../no".into();
        v.apps[0].name = "🎚".repeat(40);
        v.apps = vec![v.apps[0].clone(); 4 * MAX_PAGES + 1];
        for (i, app) in v.apps.iter_mut().enumerate() {
            app.key = format!("key-{i}");
        }
        stamp(&mut v);
        let data = inventory(&v);
        assert_eq!(data.len(), HEADER + PAGE * MAX_PAGES);
        assert_eq!(data[5] & 2, 2);
        assert!(std::str::from_utf8(&data[HEADER + 104..HEADER + 152]).is_ok());
        assert_eq!(data[HEADER + 152], 0);
        let mut dst = [0u8; 20];
        write_meter(
            &mut dst,
            Some(Reading {
                sequence: 2,
                peak: [0.0, 0.5],
                rms: [0.0, 0.25],
                frames: 128,
            }),
        );
        assert_eq!(&dst[8..12], &0.5f32.to_le_bytes());
        assert_eq!(&dst[16..20], &0.25f32.to_le_bytes());
        write_meter(&mut dst, None);
        assert_eq!(dst, [0u8; 20]);
    }

    // Explicit private-display integration probe. No worker or PipeWire client.
    #[test]
    #[ignore = "needs a private compositor and the preview binary"]
    fn private_window() {
        let exe = PathBuf::from(std::env::var_os("LINX_TEST_PREVIEW").unwrap());
        assert!(exe.is_absolute());
        let (tx, rx) = UnixDatagram::pair().unwrap();
        tx.set_nonblocking(true).unwrap();
        let mut child = Command::new(exe)
            .env_remove("LINX_BLOOD_MONITOR")
            .env_remove("LINX_BLOOD_CONTROL")
            .env_remove("LINX_MAP_TRIAL")
            .env_remove("LINX_MAP_CONTROL")
            .env("LINX_MONITOR_READER", "1")
            .stdin(Stdio::from(OwnedFd::from(rx)))
            .spawn()
            .unwrap();
        let mut view = sample();
        let mut bytes = inventory(&view);
        for frame in 0..300u32 {
            if let Some(result) = child.try_wait().unwrap() {
                panic!("preview exited early at {frame}: {result}");
            }
            if frame == 180 {
                view.outputs.remove(0);
                view.apps[0].name = "Radio".into();
                view.apps[0].icon = "vlc".into();
                bytes = stamped_inventory(&mut view);
            }
            if !(215..247).contains(&frame) {
                bytes[208] = if frame < 180 { 1 } else { 2 };
                for n in 0..8 {
                    let p = 0.5 + 0.45 * (frame as f32 * 0.2 + n as f32).sin();
                    let at = 48 + n * 20;
                    write_meter(
                        &mut bytes[at..at + 20],
                        Some(Reading {
                            sequence: frame * 2,
                            peak: [p, p * 0.8],
                            rms: [p * 0.5, p * 0.4],
                            frames: 128,
                        }),
                    );
                }
                if let Err(err) = tx.send(&bytes) {
                    assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
                }
            }
            thread::sleep(PERIOD);
        }
        tx.send(b"LXBY").unwrap();
        assert!(child.wait().unwrap().success());
    }
}
