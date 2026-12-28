//! LinX Console for the persistent Link In channels. Each channel strip shows
//! the applications currently routed to it (read back from PipeWire) and its
//! live levels. Choosing a channel opens the application list, where any
//! application can be sent to Link In 1–4 or back to the desktop output.
#[cfg(feature = "perf-harness")]
use gpui_kit::test::TestWindowExt;
use beacn_linx_core::{
    icon::Status,
    preferences::AppearanceSettings,
    link::{LinkApp, LinkCommand, LinkView, LinkWorker, OutputChoice, Phase},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        Disableable, IconName, Sizable, Theme, ThemeMode,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    *,
};
use std::time::{Duration, Instant};

#[cfg(feature = "blood-monitor")]
mod settings;

/// How quickly an open panel and its dimmed backdrop fade in.
const OVERLAY_FADE: Duration = Duration::from_millis(160);

#[cfg(all(feature = "native-control", target_os = "linux"))]
#[path = "link_control.rs"]
mod link_control;

/// Control-safe identifier for an application key.
pub(crate) fn key_id(key: &str) -> String {
    key.bytes().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn status_of(view: &LinkView) -> Status {
    match view.phase {
        Phase::Starting => Status::Connecting,
        Phase::Paused => Status::Disconnected,
        Phase::Retrying => Status::Error,
        Phase::Running if view.studio && view.audio_ready => Status::Connected,
        Phase::Running => Status::WaitingAudio,
    }
}

/// App-wide owner of the Link worker and tray icon. LinX keeps routing while
/// its window is closed; the tray reopens it.
pub(crate) struct LinkCore {
    pub(crate) worker: LinkWorker,
    /// Arguments used for launch at login.
    login_args: Vec<String>,
    /// Started hidden and no window shown yet.
    hidden_since: Option<std::time::Instant>,
    autostart: bool,
    #[cfg(feature = "blood-monitor")]
    settings: Option<settings::Panel>,
    #[cfg(all(feature = "status-tray", target_os = "linux"))]
    tray: Option<beacn_linx_core::tray::Tray>,
    /// Single-instance guard; later launches ask through it to show.
    instance: Option<crate::single_instance::Instance>,
    pub(crate) updates: crate::updates::Updates,
    /// A newer version announced this session and not yet looked at.
    update_unseen: bool,
    /// Sound outputs hidden from the Sound output panel and tray menu.
    pub(crate) hidden_outputs: std::collections::BTreeSet<String>,
    /// The console window, once opened.
    pub(crate) console_window: Option<AnyWindowHandle>,
    /// The console window is being opened (window creation is asynchronous).
    pub(crate) console_opening: bool,
    console_activation: Option<String>,
    #[cfg(feature = "blood-control")]
    blood_desktop: bool,
    #[cfg(feature = "blood-control")]
    blood_console: bool,
    /// Show the console minimized once it opens (no tray at login).
    console_minimize_on_open: bool,
    /// The Sound map overlay, while open.
    pub(crate) map_window: Option<AnyWindowHandle>,
    /// The Sound map window is being opened (window creation is asynchronous).
    pub(crate) map_opening: Option<crate::sound_map::MapLaunch>,
    /// One graphical primary owns the theme, accents and Sound Map layout.
    pub(crate) appearance: AppearanceSettings,
    /// The Sound map draws light (flat backdrop, no shadows or flowing
    /// cables): the software renderer, or slow frames measured when it last
    /// opened.
    pub(crate) map_light: bool,
    /// Keep a fixed animation workload in the private four-app comparison.
    #[cfg(feature = "perf-harness")]
    pub(crate) benchmark_full_map: bool,
    #[cfg(feature = "perf-harness")]
    benchmark_mixer_start: Option<Instant>,
    /// The open Sound map should fade out and close.
    pub(crate) map_close_requested: bool,
    /// Opening/rendering timings for the private UI benchmark only.
    #[cfg(feature = "perf-harness")]
    pub(crate) map_open_started: Option<std::time::Instant>,
    #[cfg(feature = "perf-harness")]
    pub(crate) map_window_ready_ms: Option<f64>,
    #[cfg(feature = "perf-harness")]
    pub(crate) map_first_frame_ms: Option<f64>,
    #[cfg(feature = "perf-harness")]
    pub(crate) map_fade_done_ms: Option<f64>,
    /// The system-wide Sound map shortcut.
    hotkey: Option<crate::hotkey::Hotkey>,
}
impl Global for LinkCore {}
impl LinkCore {
    fn set_login(&mut self, enabled: bool, background: bool) -> Result<(), String> {
        let mut args = self.login_args.clone();
        if background {
            args.push("--headless".into());
        }
        beacn_linx_core::autostart::set(enabled, &args)?;
        self.autostart = enabled;
        #[cfg(feature = "blood-monitor")]
        if let Some(panel) = &mut self.settings {
            panel.background = enabled && background;
        }
        Ok(())
    }

    fn has_pending_or_external_window(&self) -> bool {
        #[cfg(feature = "blood-control")]
        if self.blood_console {
            return true;
        }
        self.console_opening || self.map_opening.is_some()
    }

    pub(crate) fn map_active(&self) -> bool {
        #[cfg(feature = "blood-control")]
        if self.worker.blood_map_active() {
            return true;
        }
        self.map_window.is_some() || self.map_opening.is_some()
    }

    #[cfg(feature = "blood-control")]
    pub(crate) fn toggle_blood_map(&mut self, token: &mut Option<String>) -> bool {
        if !self.worker.toggle_blood_map(token) {
            return false;
        }
        // HELLO can arrive between primary ticks. A shortcut accepted
        // now takes precedence over the original, still deferred Show.
        if self.blood_console && self.console_opening {
            self.console_activation = None;
        }
        true
    }

    pub(crate) fn toggle_output_visibility(&mut self, name: &str) {
        let view = self.worker.view_arc();
        let hide = !self.hidden_outputs.contains(name);
        if (hide && view.default_output.as_deref() == Some(name))
            || view.outputs.iter().filter(|o| o.name == name).count() != 1
        {
            return;
        }
        let store = beacn_linx_core::link::HiddenOutputs::user();
        if let Err(error) = store.set_hidden(&mut self.hidden_outputs, name, hide) {
            eprintln!("LinX could not save output visibility: {error}");
            return;
        }
        #[cfg(feature = "blood-monitor")]
        self.worker.publish_hidden_outputs(&self.hidden_outputs);
    }

    pub(crate) fn stop(cx: &mut App) {
        if cx.has_global::<LinkCore>() {
            let core = cx.global_mut::<LinkCore>();
            core.worker.stop();
            #[cfg(feature = "blood-control")]
            core.appearance.detach();
            #[cfg(feature = "blood-monitor")]
            { core.settings = None; }
        }
    }
}

#[derive(Default)]
struct ChannelMeter {
    slot: Option<usize>,
    freshness: beacn_link_protocol::metering::Freshness,
    ballistics: crate::meter::Ballistics,
    display: Option<crate::meter::Display>,
}

pub struct LinkInterface {
    pub(crate) view: LinkView,
    native_icon: Option<Status>,
    pub(crate) search: Entity<InputState>,
    pub(crate) channel: u8,
    pub(crate) settings: bool,
    pub(crate) updates_open: bool,
    /// The "Sound output" panel (desktop default output) is open.
    pub(crate) outputs_open: bool,
    /// The Sound output panel shows every output with hide/show buttons.
    pub(crate) outputs_edit: bool,
    pub(crate) catalog_open: bool,
    /// Overlay panel currently drawn, kept through its fade-out (see
    /// OVERLAY_FADE), and when that fade started and when the panel opened.
    shown_overlay: Option<u8>,
    overlay_opened: Option<Instant>,
    overlay_closing: Option<Instant>,
    /// Rows of the open application picker, in a fixed order: applications
    /// that start or stop playing while it is open never move a row.
    picker: Vec<LinkApp>,
    /// Channel the picker order was built for.
    picker_for: Option<u8>,
    #[cfg(feature = "perf-harness")]
    pub(crate) benchmark_scroll: ScrollHandle,
    #[cfg(feature = "perf-harness")]
    benchmark_offsets: Option<Vec<f32>>,
    pub(crate) appearance: crate::appearance::Appearance,
    pub(crate) feedback: Option<String>,
    meters: [ChannelMeter; 4],
    /// What the Studio sends back on each pair (Windows: Link In 1..4).
    out_meters: [ChannelMeter; 4],
    /// Level just set from the UI, shown until PipeWire echoes it.
    pending_levels: [Option<(crate::console::Level, Instant)>; 4],
    /// Active desktop output level just set from the UI.
    pending_output: Option<(String, crate::console::Level, Instant)>,
    _poll: Task<()>,
    #[cfg(all(feature = "native-control", target_os = "linux"))]
    control: crate::control::Control,
}

impl LinkInterface {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Closing never stops routing: to the tray when there is one,
        // otherwise minimized to the dock. Quit is explicit.
        window.on_window_should_close(cx, |window, cx| close_requested(window, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find an application"));
        cx.subscribe_in(&search, window, |_, _, _: &InputEvent, _, cx| cx.notify())
            .detach();
        #[cfg(all(feature = "native-control", target_os = "linux"))]
        let controlled_window = window.window_handle();
        let poll = cx.spawn(async move |weak, cx| {
            loop {
                // Fast polling only while a meter can move.
                let active = weak
                    .update(cx, |this, _| {
                        this.view.phase == Phase::Running
                            && this.view.apps.iter().any(|a| a.running && a.channel > 0)
                    })
                    .unwrap_or(false);
                cx.background_executor()
                    .timer(Duration::from_millis(if active { 33 } else { 100 }))
                    .await;
                if weak.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
                #[cfg(all(feature = "ui-qualification", target_os = "linux"))]
                cx.update(|cx| {
                    for handle in cx.windows() {
                        let _ = handle.update(cx, |_, window, cx| {
                            crate::diagnostics::capture(window, cx);
                        });
                    }
                });
                #[cfg(all(feature = "native-control", target_os = "linux"))]
                cx.update(|cx| {
                    let request = weak
                        .update(cx, |this, _| this.control.take())
                        .ok()
                        .flatten();
                    if let Some(request) = request {
                        let _ = controlled_window.update(cx, |_, window, cx| {
                            link_control::dispatch(&weak, request, window, cx)
                        });
                    }
                });
            }
        });
        let saved = cx.global::<LinkCore>().appearance.current();
        Self {
            view: cx.global::<LinkCore>().worker.view(),
            native_icon: None,
            search,
            channel: 1,
            settings: false,
            updates_open: false,
            outputs_open: false,
            outputs_edit: false,
            catalog_open: false,
            shown_overlay: None,
            overlay_opened: None,
            overlay_closing: None,
            picker: Vec::new(),
            picker_for: None,
            #[cfg(feature = "perf-harness")]
            benchmark_scroll: ScrollHandle::new(),
            #[cfg(feature = "perf-harness")]
            benchmark_offsets: None,
            appearance: crate::appearance::Appearance { light: saved.light, accent: saved.accent },
            feedback: None,
            meters: Default::default(),
            out_meters: Default::default(),
            pending_levels: [None; 4],
            pending_output: None,
            _poll: poll,
            #[cfg(all(feature = "native-control", target_os = "linux"))]
            control: crate::control::Control::from_configuration()
                .expect("configured native control endpoint"),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let next = cx.global::<LinkCore>().worker.view();
        let mut changed = next.phase != self.view.phase
            || next.apps != self.view.apps
            || next.studio != self.view.studio
            || next.audio_ready != self.view.audio_ready
            || next.control != self.view.control
            || next.message != self.view.message
            || next.audio_error != self.view.audio_error
            || next.auto_connect != self.view.auto_connect
            || next.levels != self.view.levels
            || next.outputs != self.view.outputs
            || next.default_output != self.view.default_output
            || next.local_output != self.view.local_output
            || next.output_volume != self.view.output_volume
            || next.output_mute != self.view.output_mute;
        let style = cx.global::<LinkCore>().appearance.current();
        if style.light != self.appearance.light || style.accent != self.appearance.accent {
            self.appearance = crate::appearance::Appearance { light: style.light, accent: style.accent };
            changed = true;
        }
        for pending in &mut self.pending_levels {
            if pending.is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(1500)) {
                *pending = None;
                changed = true;
            }
        }
        if self.pending_output.as_ref().is_some_and(|(_, _, at)| at.elapsed() > Duration::from_millis(1500)) {
            self.pending_output = None;
            changed = true;
        }
        let now = Instant::now();
        #[cfg(feature = "perf-harness")]
        let fixture = cx.global::<LinkCore>().benchmark_mixer_start.map(|start| {
            let tick = now.duration_since(start).as_millis() as u64 / 33 + 1;
            crate::perf_harness::mixer_readings(tick, &next)
        });
        #[cfg(feature = "perf-harness")]
        if let Some(offsets) = self.benchmark_offsets.as_mut() {
            let y = f32::from(self.benchmark_scroll.offset().y);
            if offsets.last() != Some(&y) {
                offsets.push(y);
            }
        }
        for (index, meter) in self.meters.iter_mut().enumerate() {
            let slot = next.meters[index].as_ref();
            let key = slot.map(|s| std::sync::Arc::as_ptr(s) as usize);
            if key != meter.slot {
                *meter = ChannelMeter {
                    slot: key,
                    ..Default::default()
                };
            }
            // Only meter channels that carry an application.
            let used = next.apps.iter().any(|a| a.channel as usize == index + 1);
            let reading = slot.filter(|_| used).and_then(|s| s.read());
            #[cfg(feature = "perf-harness")]
            let reading = fixture.as_ref().map(|bank| bank[index]).or(reading);
            let sample = meter.freshness.accept(reading, now);
            let display = meter
                .ballistics
                .update(sample.map(|r| (r.peak, r.rms)), now);
            changed |= display != meter.display;
            meter.display = display;
        }
        for (index, meter) in self.out_meters.iter_mut().enumerate() {
            let slot = next.out_meters[index].as_ref();
            let key = slot.map(|s| std::sync::Arc::as_ptr(s) as usize);
            if key != meter.slot {
                *meter = ChannelMeter {
                    slot: key,
                    ..Default::default()
                };
            }
            let reading = slot.and_then(|s| s.read());
            #[cfg(feature = "perf-harness")]
            let reading = fixture.as_ref().map(|bank| bank[index + 4]).or(reading);
            let sample = meter.freshness.accept(reading, now);
            let display = meter
                .ballistics
                .update(sample.map(|r| (r.peak, r.rms)), now);
            changed |= display != meter.display;
            meter.display = display;
        }
        self.view = next;
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn send(&mut self, command: LinkCommand, cx: &mut Context<Self>) {
        self.feedback = cx.global::<LinkCore>().worker.send(command).err();
        cx.notify();
    }

    /// Current level for a channel's fader, preferring a just-set value.
    fn level(&self, channel: u8) -> Option<crate::console::Level> {
        let index = channel as usize - 1;
        if let Some((level, _)) = self.pending_levels[index] {
            return Some(level);
        }
        let reported = self.view.levels[index];
        (self.view.phase == Phase::Running && reported.known)
            .then(|| crate::console::Level::from_linear(reported.volume, reported.mute))
    }

    fn set_level(&mut self, channel: u8, volume: Option<f32>, mute: Option<bool>, cx: &mut Context<Self>) {
        let Some(mut level) = self.level(channel) else {
            return;
        };
        if let Some(volume) = volume {
            level.db = crate::console::Level::from_linear(volume, level.muted).db;
        }
        if let Some(mute) = mute {
            level.muted = mute;
        }
        self.pending_levels[channel as usize - 1] = Some((level, Instant::now()));
        // Faders send many updates; a full queue just drops this one.
        let _ = cx
            .global::<LinkCore>()
            .worker
            .send(LinkCommand::Level { channel, volume, mute });
        cx.notify();
    }

    /// Whether the current default output is a device on this PC (not LinX).
    fn local_output_choice(&self) -> Option<OutputChoice> {
        let name = self.view.default_output.as_deref()?;
        self.view
            .outputs
            .iter()
            .find(|o| o.name == name && o.description != beacn_linx_core::link::LINX_OUTPUT)
            .cloned()
    }

    /// Active desktop output level, preferring a just-set value until
    /// PipeWire echoes it.
    fn output_level(&self) -> crate::console::Level {
        let name = self.view.default_output.as_deref().unwrap_or("");
        if let Some((pending_name, level, at)) = &self.pending_output {
            if pending_name == name && at.elapsed() < Duration::from_millis(1500) {
                return *level;
            }
        }
        self.view
            .output_volume
            .map(|volume| crate::console::Level::from_linear(volume, self.view.output_mute))
            .unwrap_or(crate::console::Level {
                db: 0.0,
                muted: self.view.output_mute,
            })
    }

    fn set_output_level(&mut self, volume: Option<f32>, mute: Option<bool>, cx: &mut Context<Self>) {
        let Some(output) = self.local_output_choice() else {
            return;
        };
        let mut level = self.output_level();
        if let Some(volume) = volume {
            level.db = crate::console::Level::from_linear(volume, level.muted).db;
        }
        if let Some(mute) = mute {
            level.muted = mute;
        }
        self.pending_output = Some((output.name.clone(), level, Instant::now()));
        let _ = cx
            .global::<LinkCore>()
            .worker
            .send(LinkCommand::OutputLevel {
                name: output.name,
                volume,
                mute,
            });
        cx.notify();
    }

    /// Keep the picker's rows in step with the applications without
    /// reordering them while it is open.
    fn sync_picker(&mut self) {
        if !self.catalog_open {
            self.picker.clear();
            self.picker_for = None;
        } else if self.picker_for != Some(self.channel) {
            self.picker = picker_order(&self.view.apps, self.channel);
            self.picker_for = Some(self.channel);
        } else {
            merge_picker(&mut self.picker, &self.view.apps);
        }
    }

    pub(crate) fn filtered_apps(&self, cx: &App) -> Vec<LinkApp> {
        let filter = self.search.read(cx).value().to_lowercase();
        let rows = if self.picker_for.is_some() {
            self.picker.clone()
        } else {
            picker_order(&self.view.apps, self.channel)
        };
        rows.into_iter()
            .filter(|a| filter.is_empty() || a.name.to_lowercase().contains(&filter))
            .collect()
    }

    /// A closed application has no stream to report its new channel; show
    /// the choice LinX will apply when it plays again.
    fn picked(&mut self, key: &str, channel: u8) {
        if let Some(row) = self.picker.iter_mut().find(|a| a.key == key && a.streams == 0) {
            row.channel = channel;
            row.remembered = (channel > 0).then_some(channel);
        }
    }

    fn row(&self, app: &LinkApp, cx: &mut Context<Self>) -> AnyElement {
        let p = self.appearance.colors();
        let id = key_id(&app.key);
        let status = match (app.channel, app.running, app.streams) {
            (0, _, 0) => "Desktop output · closed".to_owned(),
            (n, _, 0) => format!("{} · closed", crate::console::link_name(n)),
            (0, true, _) => "Playing · desktop output".to_owned(),
            (0, false, _) => "Desktop output".to_owned(),
            (n, true, _) => format!("{} · playing", crate::console::link_name(n)),
            (n, false, _) => crate::console::link_name(n),
        };
        // Opened from a channel's box (target 1..4): one action per row, for
        // that channel. Opened from Manage (target 0): every channel, per row.
        let target = self.channel;
        let mut chips = div().flex().items_center().gap(px(4.));
        if target == 0 {
            for channel in [1, 2, 3, 4, 0u8] {
                let key = app.key.clone();
                let current = app.channel == channel;
                let color = if channel == 0 { p.text } else { p.channels[channel as usize - 1] };
                chips = chips.child(
                    Button::new(SharedString::from(format!("route-{channel}-{id}")))
                        .ghost()
                        .small()
                        .h(px(24.))
                        .when(channel > 0, |b| b.w(px(26.)).p_0())
                        .when(channel == 0, |b| b.px(px(6.)))
                        .border_1()
                        .border_color(rgb(if current { color } else { p.line }))
                        .bg(rgb(if current { p.surface } else { p.well }))
                        .text_color(rgb(if current { color } else { p.muted }))
                        .tooltip(if channel == 0 {
                            "Return to the desktop output".to_owned()
                        } else {
                            format!("Send to {}", crate::console::link_name(channel))
                        })
                        .child(div().text_size(px(11.)).child(if channel == 0 {
                            "Off".to_owned()
                        } else {
                            channel.to_string()
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.picked(&key, channel);
                            this.send(LinkCommand::Assign(key.clone(), channel), cx)
                        })),
                );
            }
        } else {
            let key = app.key.clone();
            let here = app.channel == target;
            let (channel, label, tooltip) = if here {
                (0, "Remove", "Return to the desktop output".to_owned())
            } else if app.channel > 0 {
                (target, "Move here", format!("Move to {}", crate::console::link_name(target)))
            } else {
                (target, "Add", format!("Send to {}", crate::console::link_name(target)))
            };
            let color = p.channels[target as usize - 1];
            chips = chips.child(
                Button::new(SharedString::from(format!("route-{channel}-{id}")))
                    .ghost()
                    .small()
                    .h(px(24.))
                    .px(px(8.))
                    .border_1()
                    .border_color(rgb(if here { p.line } else { color }))
                    .bg(rgb(if here { p.well } else { p.surface }))
                    .text_color(rgb(if here { p.muted } else { color }))
                    .tooltip(tooltip)
                    .child(div().text_size(px(11.)).child(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.picked(&key, channel);
                        this.send(LinkCommand::Assign(key.clone(), channel), cx)
                    })),
            );
        }
        let accent = if app.channel > 0 {
            p.channels[app.channel as usize - 1]
        } else {
            p.muted
        };
        let key = app.key.clone();
        div()
            .id(SharedString::from(format!("app-{id}")))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(p.line))
            .when(target > 0, |row| {
                row.cursor_pointer()
                    .hover(|row| row.bg(rgb(p.surface)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(LinkCommand::Assign(key.clone(), target), cx);
                        this.catalog_open = false;
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .size_8()
                    .flex_shrink_0()
                    .rounded_md()
                    .bg(rgb(p.surface))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(accent))
                    .child(
                        app.name
                            .chars()
                            .next()
                            .unwrap_or('?')
                            .to_uppercase()
                            .to_string(),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(px(13.)).child(app.name.clone()))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.muted))
                            .child(status),
                    ),
            )
            .child(chips)
            .test_support()
            .into_any_element()
    }
}

/// The picker's order when it opens: applications on the chosen channel
/// first, then playing ones, then by name. The manager (channel 0) lists
/// linked applications first.
fn picker_order(apps: &[LinkApp], channel: u8) -> Vec<LinkApp> {
    let mut rows = apps.to_vec();
    if channel == 0 {
        rows.sort_by_key(|a| (a.channel == 0, !a.running, a.name.to_lowercase()));
    } else {
        rows.sort_by_key(|a| (a.channel != channel, !a.running, a.name.to_lowercase()));
    }
    rows
}

/// Update rows in place; an application that closed keeps its row (marked
/// closed, still assignable), and one that appeared goes to the end.
fn merge_picker(rows: &mut Vec<LinkApp>, apps: &[LinkApp]) {
    for row in rows.iter_mut() {
        match apps.iter().find(|a| a.key == row.key) {
            Some(app) => *row = app.clone(),
            None if row.streams > 0 => {
                row.running = false;
                row.streams = 0;
            }
            None => {}
        }
    }
    let mut added: Vec<LinkApp> = apps
        .iter()
        .filter(|a| !rows.iter().any(|r| r.key == a.key))
        .cloned()
        .collect();
    added.sort_by_key(|a| a.name.to_lowercase());
    rows.extend(added);
}

/// Invisible edges and corners for resizing the undecorated window.
fn resize_handles() -> Vec<AnyElement> {
    const EDGE: f32 = 5.0;
    const CORNER: f32 = 12.0;
    let handle = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
        div()
            .id(id)
            .absolute()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
    };
    vec![
        handle("resize-top", ResizeEdge::Top, CursorStyle::ResizeUpDown)
            .top_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)).into_any_element(),
        handle("resize-bottom", ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
            .bottom_0().left(px(CORNER)).right(px(CORNER)).h(px(EDGE)).into_any_element(),
        handle("resize-left", ResizeEdge::Left, CursorStyle::ResizeLeftRight)
            .left_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)).into_any_element(),
        handle("resize-right", ResizeEdge::Right, CursorStyle::ResizeLeftRight)
            .right_0().top(px(CORNER)).bottom(px(CORNER)).w(px(EDGE)).into_any_element(),
        handle("resize-top-left", ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight)
            .top_0().left_0().size(px(CORNER)).into_any_element(),
        handle("resize-top-right", ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
            .top_0().right_0().size(px(CORNER)).into_any_element(),
        handle("resize-bottom-left", ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft)
            .bottom_0().left_0().size(px(CORNER)).into_any_element(),
        handle("resize-bottom-right", ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight)
            .bottom_0().right_0().size(px(CORNER)).into_any_element(),
    ]
}

impl LinkInterface {
    /// LinX's own window controls: minimize and close (close keeps LinX
    /// running in the tray, or minimizes without one).
    fn window_buttons(&self) -> Div {
        let p = self.appearance.colors();
        let control = |id: &'static str, glyph: &'static str, tip: &'static str| {
            Button::new(id)
                .ghost()
                .small()
                .size(px(29.))
                .p_0()
                .ml(px(4.))
                .rounded(px(5.))
                .text_color(rgb(p.muted))
                .tooltip(tip)
                .child(div().text_size(px(13.)).child(glyph))
        };
        div()
            .flex()
            .items_center()
            .ml(px(6.))
            .pl(px(6.))
            .border_l_1()
            .border_color(rgb(p.line))
            .child(
                control("minimize-window", "—", "Minimize")
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                control("close-window", "✕", "Close (LinX keeps running)").on_click(
                    |_, window, cx| {
                        if close_requested(window, cx) {
                            window.remove_window();
                        }
                    },
                ),
            )
    }

    /// Dimmed backdrop behind a panel; clicking it closes the panel.
    fn scrim(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .absolute()
            .occlude()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .rounded(px(10.))
            .bg(rgba(if self.appearance.light { 0x1b232a40 } else { 0x0000008c }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.catalog_open = false;
                this.settings = false;
                this.updates_open = false;
                this.outputs_open = false;
                cx.notify();
            }))
    }
}

impl LinkInterface {
    /// The Settings sheet: grouped connection, appearance, updates and app
    /// guidance in a centered modal.
    fn settings_panel(
        &self,
        p: &crate::appearance::Colors,
        cx: &mut Context<Self>,
        width: f32,
        max_height: f32,
    ) -> Stateful<Div> {
        let accent = p.channels[0];
        let quit_fg = if self.appearance.light { 0xa1373d } else { 0xe58a8a };
        let autostart = cx.global::<LinkCore>().autostart;
        let headless = beacn_linx_core::autostart::headless();
        let update = cx.global::<LinkCore>().updates.view();
        let checking = update.phase == crate::updates::Phase::Checking;
        let update_dot = match &update.phase {
            crate::updates::Phase::Failed => 0xe58a8a,
            crate::updates::Phase::Available
            | crate::updates::Phase::Ready
            | crate::updates::Phase::Downloading { .. }
            | crate::updates::Phase::Installing
            | crate::updates::Phase::Installed => p.channels[3],
            crate::updates::Phase::Checking => p.channels[2],
            _ => if self.appearance.light { 0x2e8b57 } else { 0x61d889 },
        };

        let connection = settings_card(p)
            .child(setting_row(
                "Connect on launch",
                "Open the Studio link when LinX starts.",
                p,
                false,
                Switch::new("auto-connect")
                    .small()
                    .color(rgb(accent))
                    .checked(self.view.auto_connect)
                    .accessibility_label("Connect on launch")
                    .on_change(cx.listener(|this, enabled, _, cx| {
                        this.send(LinkCommand::AutoConnect(*enabled), cx)
                    })),
            ))
            .child(settings_divider(p))
            .child(setting_row(
                "Launch at login",
                "Start LinX when you sign in.",
                p,
                false,
                Switch::new("launch-at-login")
                    .small()
                    .color(rgb(accent))
                    .checked(autostart)
                    .accessibility_label("Launch at login")
                    .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                        this.feedback = cx.global_mut::<LinkCore>()
                            .set_login(*enabled, beacn_linx_core::autostart::headless()).err();
                        cx.notify();
                    })),
            ))
            .child(settings_divider(p))
            .child(setting_row(
                "Background at login",
                "Routing and tray only — about 30 MB.",
                p,
                !autostart,
                Switch::new("launch-headless")
                    .small()
                    .color(rgb(accent))
                    .checked(headless)
                    .disabled(!autostart)
                    .accessibility_label("Background at login")
                    .on_change(cx.listener(|this, headless: &bool, _, cx| {
                        this.feedback = cx.global_mut::<LinkCore>().set_login(true, *headless).err();
                        cx.notify();
                    })),
            ));

        let tip = settings_card(p).child(
            div()
                .p(px(10.))
                .flex()
                .items_start()
                .gap(px(9.))
                .child(
                    div()
                        .size(px(26.))
                        .flex_shrink_0()
                        .rounded(px(7.))
                        .bg(tint(p.channels[2], 0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("console/orbit.svg")
                                .size(px(14.))
                                .text_color(rgb(p.channels[2])),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child("Route apps from anywhere"),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(13.5))
                                .text_color(rgb(p.muted))
                                .child("Drag apps to a channel or device. Scroll an app for volume, middle-click to mute."),
                        )
                        .child(
                            div()
                                .mt(px(1.))
                                .self_start()
                                .px(px(5.))
                                .py(px(1.5))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(tint(p.line, 0.8))
                                .bg(tint(p.surface, 0.55))
                                .font_family("Consolas")
                                .text_size(px(8.5))
                                .text_color(rgb(p.muted))
                                .child("Ctrl + Alt + M"),
                        ),
                ),
        );

        let left = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(settings_label("CONNECTION", p))
            .child(connection)
            .child(div().h(px(4.)))
            .child(settings_label("SOUND MAP", p))
            .child(tip);

        let mut theme_tiles = div().flex().gap(px(6.));
        for (dark_mode, label) in [(true, "Dark"), (false, "Light")] {
            let selected = self.appearance.light != dark_mode;
            let id = if dark_mode { "theme-dark" } else { "theme-light" };
            let preview = crate::appearance::Appearance {
                light: !dark_mode,
                accent: self.appearance.accent,
            }
            .colors();
            let mut strips = div().flex().flex_1().gap(px(3.));
            for channel in 0..4 {
                strips = strips.child(
                    div()
                        .flex_1()
                        .h_full()
                        .rounded(px(2.))
                        .bg(rgb(preview.surface))
                        .overflow_hidden()
                        .child(
                            div()
                                .h(px(2.))
                                .w_full()
                                .bg(rgb(preview.channels[channel])),
                        ),
                );
            }
            let mode = if dark_mode { ThemeMode::Dark } else { ThemeMode::Light };
            theme_tiles = theme_tiles.child(
                div()
                    .id(id)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.appearance.light = !dark_mode;
                        cx.global_mut::<LinkCore>().appearance.set_light(!dark_mode);
                        Theme::change(mode, Some(window), cx);
                        Theme::update(cx, |theme| theme.window_radius = px(FRAME_RADIUS));
                        cx.notify();
                    }))
                    .test_support()
                    .child(
                        div()
                            .h(px(48.))
                            .w_full()
                            .rounded(px(8.))
                            .border(px(if selected { 1.5 } else { 1. }))
                            .border_color(if selected { tint(accent, 1.0) } else { tint(p.line, 0.85) })
                            .bg(rgb(preview.background))
                            .p(px(5.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(div().size(px(5.)).rounded_full().bg(rgb(preview.channels[0])))
                                    .child(
                                        div()
                                            .w(px(22.))
                                            .h(px(3.))
                                            .rounded(px(1.5))
                                            .bg(rgb(preview.muted)),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .w(px(14.))
                                            .h(px(3.))
                                            .rounded(px(1.5))
                                            .bg(rgb(preview.line)),
                                    ),
                            )
                            .child(strips),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.))
                            .when(selected, |row| {
                                row.child(div().size(px(4.)).rounded_full().bg(rgb(accent)))
                            })
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .when(selected, |t| t.font_weight(FontWeight::MEDIUM))
                                    .text_color(rgb(if selected { p.text } else { p.muted }))
                                    .child(label),
                            ),
                    ),
            );
        }

        let mut swatches = div().flex().items_start().justify_between().gap(px(2.));
        for option in crate::appearance::Accent::ALL {
            let selected = self.appearance.accent == option;
            let colors = crate::appearance::Appearance {
                light: self.appearance.light,
                accent: option,
            }
            .colors()
            .channels;
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("accent-{}", option.label().to_lowercase())))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.appearance.accent = option;
                        cx.global_mut::<LinkCore>().appearance.set_accent(option);
                        cx.notify();
                    }))
                    .test_support()
                    .child(
                        div()
                            .size(px(24.))
                            .rounded_full()
                            .border(px(1.5))
                            .border_color(if selected { tint(p.text, 1.0) } else { tint(p.background, 0.0) })
                            .p(px(3.))
                            .child(
                                div()
                                    .size_full()
                                    .rounded_full()
                                    .bg(linear_gradient(
                                        135.,
                                        linear_color_stop(rgb(colors[0]), 0.),
                                        linear_color_stop(rgb(colors[1]), 1.),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(if selected { p.text } else { p.muted }))
                            .child(option.label()),
                    ),
            );
        }

        let appearance = settings_card(p).child(
            div()
                .p(px(10.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(theme_tiles)
                .child(div().h(px(1.)).w_full().bg(tint(p.line, 0.55)))
                .child(swatches)
                .when(cx.global::<LinkCore>().appearance.unsaved(), |card| {
                    card.child(div().text_color(rgb(p.muted)).child("Appearance changes apply to this session only."))
                }),
        );

        let updates = settings_card(p)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .mt(px(4.))
                                    .size(px(7.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(update_dot)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child("Software update"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .line_height(px(13.))
                                            .text_color(rgb(p.muted))
                                            .child(update_status(&update)),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("check-updates")
                            .ghost()
                            .small()
                            .px(px(8.))
                            .text_color(rgb(accent))
                            .label(if checking { "Checking…" } else { "Check now" })
                            .disabled(checking)
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.global_mut::<LinkCore>().updates.check_now();
                                this.feedback = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(settings_divider(p))
            .child(setting_row(
                "Check automatically",
                "Look for new releases every six hours.",
                p,
                false,
                Switch::new("update-checks")
                    .small()
                    .color(rgb(accent))
                    .checked(update.mode == crate::updates::UpdateMode::Notify)
                    .accessibility_label("Check for updates automatically")
                    .on_change(cx.listener(|this, enabled: &bool, _, cx| {
                        let mode = if *enabled {
                            crate::updates::UpdateMode::Notify
                        } else {
                            crate::updates::UpdateMode::Off
                        };
                        this.feedback =
                            cx.global_mut::<LinkCore>().updates.set_mode(mode).err();
                        cx.notify();
                    })),
            ));

        let right = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(settings_label("APPEARANCE", p))
            .child(appearance)
            .child(div().h(px(4.)))
            .child(settings_label("UPDATES", p))
            .child(updates);

        let columns = if width >= 500. {
            div()
                .flex()
                .items_start()
                .gap(px(16.))
                .child(left.flex_1())
                .child(right.flex_1())
        } else {
            // Narrow windows: stack the groups in one scrollable column.
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(left.w_full())
                .child(right.w_full())
        };

        panel(p)
            .id("settings-panel")
            // Positioned by the centering overlay in the console; never
            // taller than the window, with the groups scrolling inside.
            .relative()
            .w(px(width))
            .max_h(px(max_height))
            .rounded(px(14.))
            .shadow(vec![BoxShadow {
                color: tint(0x000000, if self.appearance.light { 0.28 } else { 0.55 }),
                offset: point(px(0.), px(14.)),
                blur_radius: px(40.),
                spread_radius: px(0.),
                inset: false,
            }])
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(blend(p.surface, p.background, 34)), 0.),
                linear_color_stop(rgb(p.background), 1.),
            ))
            .overflow_hidden()
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(20.))
                    .pt(px(12.))
                    .pb(px(9.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .size(px(32.))
                                    .flex_shrink_0()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(tint(accent, 0.35))
                                    .bg(tint(accent, 0.13))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        svg()
                                            .path("console/sliders.svg")
                                            .size(px(16.))
                                            .text_color(rgb(accent)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child("Settings"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(rgb(p.muted))
                                            .child(format!(
                                                "LinX {} · Audio routing & appearance",
                                                env!("CARGO_PKG_VERSION")
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("close-settings")
                            .ghost()
                            .small()
                            .size(px(28.))
                            .p_0()
                            .rounded(px(8.))
                            .text_color(rgb(p.muted))
                            .icon(IconName::Close)
                            .tooltip("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.catalog_open = false;
                                this.settings = false;
                                this.updates_open = false;
                                this.outputs_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .pb(px(10.))
                    .child(columns)
                    .test_support(),
            )
            .child(
                div()
                    .id("settings-footer")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(20.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(tint(p.line, 0.6))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(10.))
                            .line_height(px(13.))
                            .text_color(rgb(p.muted))
                            .child("Apps keep their channel through pauses and restarts. Faders set what this PC sends on each Link Out; the streaming PC's mix is unchanged."),
                    )
                    .child(
                        Button::new("quit-app")
                            .ghost()
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .border_1()
                            .border_color(tint(quit_fg, 0.32))
                            .bg(tint(quit_fg, 0.08))
                            .text_color(rgb(quit_fg))
                            .label("Quit LinX")
                            .tooltip("Stop routing and quit. Closing the window keeps LinX running.")
                            .on_click(|_, _, cx| {
                                LinkCore::stop(cx);
                                cx.quit();
                            }),
                    ),
            )
    }

    /// While sound plays on a device on this PC, shows that output's volume
    /// fader and mute in place of the Link channels, with the way back to
    /// BEACN Studio.
    fn local_output_strip(&self, p: &crate::appearance::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self
            .local_output_choice()
            .map(|o| o.description)
            .unwrap_or_else(|| "this PC output".into());
        let current = self.output_level();
        let weak = cx.entity().downgrade();
        let on_level: crate::console::OnLevel = std::rc::Rc::new(move |volume, mute, _window, cx| {
            let _ = weak.update(cx, |this, cx| this.set_output_level(volume, mute, cx));
        });
        let linx = self
            .view
            .outputs
            .iter()
            .find(|o| o.description == beacn_linx_core::link::LINX_OUTPUT)
            .map(|o| o.name.clone());
        let use_linx: Option<Box<dyn Fn(&mut Window, &mut App)>> = linx.map(|name| {
            let weak = cx.entity().downgrade();
            Box::new(move |_window: &mut Window, cx: &mut App| {
                let name = name.clone();
                let _ = weak.update(cx, |this, cx| {
                    this.send(LinkCommand::DefaultOutput(name), cx);
                });
            }) as Box<dyn Fn(&mut Window, &mut App)>
        });
        crate::console::local_output(
            self.appearance.light,
            p.channels[0],
            device,
            (current, on_level),
            use_linx,
        )
    }

    /// The desktop's default output. Applications on a LinX channel stay
    /// there; everything else follows the choice.
    fn outputs_panel(&self, p: &crate::appearance::Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut list = div()
            .id("output-list")
            .max_h(px(360.))
            .overflow_y_scroll()
            .bg(rgb(p.well))
            .rounded(px(6.))
            .flex()
            .flex_col();
        let edit = self.outputs_edit;
        let hidden = cx.global::<LinkCore>().hidden_outputs.clone();
        let mut shown = 0;
        for output in &self.view.outputs {
            let current = self.view.default_output.as_deref() == Some(output.name.as_str());
            let is_hidden = hidden.contains(&output.name) && !current;
            if is_hidden && !edit {
                continue;
            }
            shown += 1;
            let name = output.name.clone();
            let id = key_id(&output.name);
            let mut row = div()
                .id(SharedString::from(format!("output-{id}")))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(p.line))
                .child(
                    div()
                        .size(px(8.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(if current { p.channels[0] } else { p.line }))
                        .when(current, |dot| dot.bg(rgb(p.channels[0]))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(rgb(if current {
                            p.text
                        } else if is_hidden {
                            p.line
                        } else {
                            p.muted
                        }))
                        .child(output.description.clone()),
                );
            if edit {
                let key = output.name.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("output-visibility-{id}")))
                        .ghost()
                        .small()
                        .h(px(22.))
                        .px(px(8.))
                        .border_1()
                        .border_color(rgb(p.line))
                        .text_color(rgb(p.muted))
                        .disabled(current)
                        .tooltip(if current {
                            "The output in use is always listed"
                        } else if is_hidden {
                            "List this output again"
                        } else {
                            "Hide this output from LinX's lists"
                        })
                        .child(div().text_size(px(10.)).child(if is_hidden { "Show" } else { "Hide" }))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            let core = cx.global_mut::<LinkCore>();
                            core.toggle_output_visibility(&key);
                            cx.notify();
                        })),
                );
            } else {
                row = row
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(p.surface)))
                    .when(current, |row| {
                        row.child(div().text_size(px(10.)).text_color(rgb(p.muted)).child("In use"))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(LinkCommand::DefaultOutput(name.clone()), cx);
                        this.outputs_open = false;
                        cx.notify();
                    }));
            }
            list = list.child(row.test_support());
        }
        let hidden_count = self.view.outputs.len() - shown;
        panel(p)
            .id("outputs-panel")
            .top(px(62.))
            .right(px(14.))
            .w(px(340.))
            .p_3()
            .gap_2()
            .child(panel_header("Sound output", "close-outputs", p, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(10.)).text_color(rgb(p.muted)).child(if edit {
                        "Hide outputs you never use. Hiding only affects LinX's lists.".to_owned()
                    } else if hidden_count > 0 {
                        format!("{hidden_count} hidden")
                    } else {
                        String::new()
                    }))
                    .child(
                        Button::new("outputs-edit")
                            .ghost()
                            .small()
                            .h(px(22.))
                            .px(px(8.))
                            .text_color(rgb(p.muted))
                            .child(div().text_size(px(10.)).child(if edit { "Done" } else { "Edit" }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.outputs_edit = !this.outputs_edit;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.muted))
                    .child(if self.view.local_output {
                        "Everything plays here, assigned applications included. Choose BEACN Studio (LinX) to return each one to its Link channel."
                    } else {
                        "BEACN Studio (LinX) keeps each application on its Link channel. Another output plays everything there."
                    }),
            )
            .child(list)
    }

    fn updates_panel(&self, p: &crate::appearance::Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::updates::{InstallKind, Phase};
        let update = cx.global::<LinkCore>().updates.view();
        let latest = update.latest.clone().unwrap_or_default();
        let mut notes = div()
            .id("update-notes")
            .max_h(px(220.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(px(6.))
            .bg(rgb(p.well))
            .text_size(px(11.))
            .text_color(rgb(p.text));
        for line in update.notes.iter().filter(|l| !l.trim().is_empty()) {
            notes = notes.child(line.clone());
        }
        let action = match update.phase {
            Phase::Available | Phase::Failed if update.ineligible.is_none() && update.latest.is_some() => {
                Some(Button::new("update-download").label("Download").on_click(cx.listener(
                    |_, _, _, cx| {
                        cx.global_mut::<LinkCore>().updates.start_download();
                        cx.notify();
                    },
                )))
            }
            Phase::Downloading { percent } => Some(
                Button::new("update-download")
                    .label(format!("Downloading… {percent}%"))
                    .disabled(true),
            ),
            Phase::Ready => Some(
                Button::new("update-install")
                    .label("Install")
                    .when(matches!(update.kind, InstallKind::Rpm | InstallKind::Deb), |b| {
                        b.tooltip("Your system asks for your password to install the package.")
                    })
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.global_mut::<LinkCore>().updates.start_install();
                        cx.notify();
                    })),
            ),
            Phase::Installing => Some(Button::new("update-install").label("Installing…").disabled(true)),
            Phase::Installed => Some(
                Button::new("update-restart")
                    .label("Restart LinX")
                    .tooltip("Routing stops for a moment while LinX restarts.")
                    .on_click(cx.listener(|_, _, window, cx| {
                        // Wayland: ask for an activation token while this
                        // click still counts, so the new LinX opens in front
                        // (KWin otherwise opens it behind other windows).
                        #[cfg(target_os = "linux")]
                        let token = crate::platform_patch::request_launch_activation_token();
                        window.activate_window();
                        cx.spawn(async move |this, cx| {
                            let mut activation = None;
                            #[cfg(target_os = "linux")]
                            for _ in 0..25 {
                                if let Ok(t) = token.try_recv() {
                                    activation = Some(t);
                                    break;
                                }
                                cx.background_executor()
                                    .timer(Duration::from_millis(20))
                                    .await;
                            }
                            let _ = this.update(cx, |this, cx| {
                                let args: Vec<String> = std::env::args().skip(1).collect();
                                match cx.global::<LinkCore>().updates.relaunch(&args, activation) {
                                    Ok(()) => {
                                        LinkCore::stop(cx);
                                        cx.quit();
                                    }
                                    Err(error) => {
                                        this.feedback = Some(error);
                                        cx.notify();
                                    }
                                }
                            });
                        })
                        .detach();
                    })),
            ),
            _ => None,
        };
        panel(p)
            .id("updates-panel")
            .top(px(62.))
            .right(px(14.))
            .w(px(380.))
            .p_4()
            .gap_3()
            .child(panel_header("Update LinX", "close-updates", p, cx))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .child(match update.phase {
                        Phase::Installed => format!("LinX {latest} is installed. Restart LinX to use it."),
                        _ if update.latest.is_some() => {
                            format!("LinX {latest} is available. You have {}.", update.current)
                        }
                        _ => update_status(&update),
                    }),
            )
            .when(!update.notes.is_empty(), |panel| panel.child(notes))
            .when_some(update.ineligible, |panel, reason| {
                panel.child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(reason))
            })
            .when_some(update.error.clone(), |panel, error| {
                panel.child(div().text_size(px(11.)).text_color(rgb(0xe58a8a)).child(error))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("update-release-page")
                            .ghost()
                            .small()
                            .label("Release page")
                            .on_click(|_, _, cx| cx.open_url(crate::updates::RELEASE_PAGE)),
                    )
                    .children(action.map(|b| b.small())),
            )
    }
}

/// Header button text while an update needs attention.
fn update_badge(update: &crate::updates::UpdateView) -> Option<String> {
    use crate::updates::Phase;
    let latest = update.latest.as_deref()?;
    Some(match update.phase {
        Phase::Available | Phase::Ready => format!("Update {latest}"),
        Phase::Downloading { percent } => format!("Downloading {percent}%"),
        Phase::Installing => "Installing…".to_owned(),
        Phase::Installed => "Restart to update".to_owned(),
        Phase::Failed => "Update failed".to_owned(),
        _ => return None,
    })
}

fn update_status(update: &crate::updates::UpdateView) -> String {
    use crate::updates::Phase;
    match (&update.phase, &update.latest) {
        (Phase::Checking, _) => "Checking for updates…".to_owned(),
        (Phase::UpToDate, _) => format!("LinX {} is up to date.", update.current),
        (Phase::Failed, _) => update.error.clone().unwrap_or_else(|| "Update check failed.".to_owned()),
        (_, Some(latest)) => format!("LinX {latest} is available."),
        _ => format!("LinX {}", update.current),
    }
}

fn tint(color: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(color).into();
    c.a = a;
    c
}

fn blend(foreground: u32, background: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        let a = ((foreground >> shift) & 0xff) * percent;
        let b = ((background >> shift) & 0xff) * (100 - percent);
        (a + b) / 100
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn settings_label(title: &'static str, p: &crate::appearance::Colors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(
            div()
                .w(px(10.))
                .h(px(1.5))
                .rounded(px(1.))
                .bg(rgb(p.channels[0])),
        )
        .child(
            crate::ui::tracked(title, 9., 1.15)
                .text_color(rgb(p.muted)),
        )
}

fn settings_card(p: &crate::appearance::Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(tint(p.line, 0.75))
        .bg(tint(p.well, 0.82))
        .overflow_hidden()
}

fn settings_divider(p: &crate::appearance::Colors) -> Div {
    div()
        .h(px(1.))
        .mx(px(12.))
        .bg(tint(p.line, 0.5))
}

fn setting_row(
    title: &'static str,
    detail: &'static str,
    p: &crate::appearance::Colors,
    dimmed: bool,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(12.))
        .py(px(7.))
        .when(dimmed, |row| row.opacity(0.45))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(13.))
                        .text_color(rgb(p.muted))
                        .child(detail),
                ),
        )
        .child(control)
}

fn panel(p: &crate::appearance::Colors) -> Div {
    div()
        .absolute()
        // Block clicks from reaching the console beneath the panel.
        .occlude()
        .flex()
        .flex_col()
        .bg(rgb(p.background))
        .border_1()
        .border_color(rgb(p.line))
        .rounded(px(10.))
        .shadow_lg()
}

fn panel_header(
    title: &str,
    close_id: &'static str,
    p: &crate::appearance::Colors,
    cx: &mut Context<LinkInterface>,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text))
                .child(title.to_owned()),
        )
        .child(
            Button::new(close_id)
                .ghost()
                .small()
                .size(px(24.))
                .p_0()
                .text_color(rgb(p.muted))
                .icon(IconName::Close)
                .tooltip("Close")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.catalog_open = false;
                    this.settings = false;
                    this.updates_open = false;
                    this.outputs_open = false;
                    cx.notify();
                })),
        )
}

impl Render for LinkInterface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "perf-harness")]
        crate::perf_harness::UI_RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.sync_picker();
        let p = self.appearance.colors();
        let status = status_of(&self.view);
        if self.native_icon != Some(status) {
            crate::window_icon::update(window, status);
            self.native_icon = Some(status);
        }
        let connected = matches!(self.view.phase, Phase::Running | Phase::Retrying | Phase::Starting);
        let wanted_overlay = if self.settings {
            Some(1)
        } else if self.updates_open {
            Some(2)
        } else if self.outputs_open {
            Some(3)
        } else if self.catalog_open {
            Some(4)
        } else {
            None
        };
        match (wanted_overlay, self.shown_overlay) {
            (Some(id), Some(shown)) if id == shown => {
                // Reopened while fading out: carry on from the current opacity.
                if let Some(closed_at) = self.overlay_closing.take() {
                    let fade = OVERLAY_FADE.as_secs_f32();
                    let t_out = (closed_at.elapsed().as_secs_f32() / fade).min(1.);
                    let remaining = (1. - t_out).powi(2);
                    let t_in = 1. - (1. - remaining).cbrt();
                    self.overlay_opened = Some(
                        Instant::now()
                            .checked_sub(Duration::from_secs_f32(fade * t_in))
                            .unwrap_or_else(Instant::now),
                    );
                }
            }
            (Some(id), _) => {
                self.shown_overlay = Some(id);
                self.overlay_opened = Some(Instant::now());
                self.overlay_closing = None;
            }
            (None, Some(_)) => {
                self.overlay_closing.get_or_insert_with(Instant::now);
            }
            (None, None) => {}
        }
        if self.overlay_closing.is_some_and(|at| at.elapsed() >= OVERLAY_FADE) {
            self.shown_overlay = None;
            self.overlay_opened = None;
            self.overlay_closing = None;
        }
        let overlay_fade = match (self.shown_overlay, self.overlay_opened, self.overlay_closing) {
            (Some(_), _, Some(at)) => {
                // Closing: fade out promptly and settle smoothly to zero.
                let t = (at.elapsed().as_secs_f32() / OVERLAY_FADE.as_secs_f32()).min(1.);
                if t < 1. {
                    window.request_animation_frame();
                }
                (1. - t).powi(2)
            }
            (Some(_), Some(opened), None) => {
                let t = (opened.elapsed().as_secs_f32() / OVERLAY_FADE.as_secs_f32()).min(1.);
                if t < 1. {
                    window.request_animation_frame();
                }
                1. - (1. - t).powi(3)
            }
            _ => 1.,
        };
        let narrow = f32::from(console_width(window)) < 700.;
        let mut bank = div()
            .id("console-bank")
            .mx(px(13.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(1.));
        let count = if narrow { 2 } else { 4 };
        // Sound plays on a device on this PC: the Link channels are not in
        // use, so they are shown locked and change nothing.
        let local = self.view.local_output;
        for first in (1..=4u8).step_by(count) {
            let mut row = div().w_full().flex().flex_nowrap();
            for pair in first..first + count as u8 {
                let names: Vec<String> = self.view.apps_on(pair).map(|a| a.name.clone()).collect();
                let weak = cx.entity().downgrade();
                let on_level: crate::console::OnLevel =
                    std::rc::Rc::new(move |volume, mute, _window, cx| {
                        let _ = weak.update(cx, |this, cx| this.set_level(pair, volume, mute, cx));
                    });
                let level = self.level(pair).map(|level| (level, on_level));
                row = row.child(crate::console::strip(
                    pair,
                    names,
                    None,
                    if self.view.phase == Phase::Running {
                        "Choose application"
                    } else {
                        "Connect to link apps"
                    },
                    self.appearance.light,
                    p.channels[(pair - 1) as usize],
                    (!local).then_some(self.meters[(pair - 1) as usize].display).flatten(),
                    level,
                    self.view
                        .link_out
                        .complete()
                        .then_some(if local { None } else { self.out_meters[(pair - 1) as usize].display }),
                    cx.listener(move |this, _, _, cx| {
                        let same = this.catalog_open && this.channel == pair;
                        this.channel = pair;
                        this.catalog_open = !same;
                        this.settings = false;
                        this.updates_open = false;
                        this.outputs_open = false;
                        cx.notify();
                    }),
                ));
            }
            bank = bank.child(row);
        }
        let tool_color = if self.appearance.light { 0x43515b } else { 0xcdd1d7 };
        let mut body = div()
            .id("linx-window")
            .relative()
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .text_size(px(14.))
            .font_family("Segoe UI")
            .border_1()
            .border_color(rgb(if self.appearance.light { 0xb9c2c2 } else { 0x3b3d41 }))
            .map(|body| console_corners(body, window))
            .child(
                div()
                    .id("console-header")
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .flex_shrink_0()
                    .h(px(57.))
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .border_b_1()
                    .border_color(rgb(if self.appearance.light { 0xdce1dc } else { 0x2d2f32 }))
                    .child(
                        div()
                            .size(px(if self.appearance.light { 31. } else { 23. }))
                            .flex_shrink_0()
                            .rounded(px(7.))
                            .when(self.appearance.light, |e| e.bg(rgb(0x252b31)).p(px(5.)))
                            .child(
                                svg()
                                    .path(crate::ui::icon_path(status))
                                    .size_full()
                                    .text_color(crate::ui::color(status)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(19.))
                            .line_height(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex()
                            .children("LinX".chars().enumerate().map(|(index, ch)| {
                                div()
                                    .when(index != 0, |e| e.ml(px(-1.14)))
                                    .child(ch.to_string())
                            })),
                    )
                    .child(
                        div()
                            .ml(px(4.))
                            .pl(px(10.))
                            .border_l_1()
                            .border_color(rgb(p.line))
                            .text_size(px(9.))
                            .line_height(px(13.))
                            .text_color(rgb(p.muted))
                            .child(crate::ui::tracked("STUDIO", 9., 0.9)),
                    )
                    .child(
                        div()
                            .ml(px(8.))
                            .text_size(px(10.))
                            .text_color(rgb(p.muted))
                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                    )
                    .when(crate::updates::dev_build(), |row| {
                        row.child(
                            div()
                                .id("dev-badge")
                                .ml(px(8.))
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(rgb(0xb7791f))
                                .text_color(rgb(0x1b1408))
                                .text_size(px(9.))
                                .font_weight(FontWeight::BOLD)
                                .child(if cfg!(feature = "fast-memory-review") { "DEV · FAST MEMORY" } else { "DEV" })
                                .test_support(),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .mr(px(7.))
                            .child(div().size(px(5.)).rounded_full().bg(crate::ui::color(status)))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.muted))
                                    .child(self.view.status()),
                            ),
                    )
                    .when_some(update_badge(&cx.global::<LinkCore>().updates.view()), |row, label| {
                        let unseen = cx.global::<LinkCore>().update_unseen;
                        row.child(
                            Button::new("update")
                                .ghost()
                                .small()
                                .h(px(29.))
                                .px(px(9.))
                                .mr(px(7.))
                                .border_1()
                                .border_color(rgb(if unseen { p.channels[0] } else { p.line }))
                                .rounded(px(5.))
                                .text_color(rgb(p.channels[0]))
                                .child(div().text_size(px(12.)).child(label))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.global_mut::<LinkCore>().update_unseen = false;
                                    this.updates_open = !this.updates_open;
                                    this.outputs_open = false;
                                    this.settings = false;
                                    this.catalog_open = false;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("session")
                            .ghost()
                            .small()
                            .h(px(29.))
                            .px(px(9.))
                            .border_1()
                            .border_color(rgb(p.line))
                            .rounded(px(5.))
                            .text_color(rgb(tool_color))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        svg()
                                            .path(if connected {
                                                "console/pause.svg"
                                            } else {
                                                "console/play.svg"
                                            })
                                            .size(px(13.))
                                            .text_color(rgb(tool_color)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .child(if connected { "Pause" } else { "Connect" }),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.send(
                                    if connected { LinkCommand::Pause } else { LinkCommand::Connect },
                                    cx,
                                )
                            })),
                    )
                    .child(
                        Button::new("sound-map")
                            .ghost()
                            .small()
                            .ml(px(7.))
                            .size(px(29.))
                            .p_0()
                            .border_1()
                            .border_color(rgb(p.line))
                            .rounded(px(5.))
                            .text_color(rgb(tool_color))
                            .disabled(self.view.phase != Phase::Running)
                            .tooltip("Sound map: drag apps onto channels and devices")
                            .child(
                                svg()
                                    .path("console/orbit.svg")
                                    .size(px(15.))
                                    .text_color(rgb(tool_color)),
                            )
                            .on_click(cx.listener(|_, _, _, cx| crate::sound_map::toggle(None, cx))),
                    )
                    .child({
                        let current = self
                            .view
                            .default_output
                            .as_ref()
                            .and_then(|d| self.view.outputs.iter().find(|o| &o.name == d))
                            .map(|o| o.description.clone())
                            .unwrap_or_else(|| "Unknown".into());
                        Button::new("outputs")
                            .ghost()
                            .small()
                            .ml(px(7.))
                            .size(px(29.))
                            .p_0()
                            .border_1()
                            .border_color(rgb(p.line))
                            .rounded(px(5.))
                            .text_color(rgb(tool_color))
                            .disabled(self.view.outputs.is_empty())
                            .tooltip(format!("Sound output: {current}"))
                            .child(
                                svg()
                                    .path("console/speaker.svg")
                                    .size(px(13.))
                                    .text_color(rgb(tool_color)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.outputs_edit = false;
                                this.outputs_open = !this.outputs_open;
                                this.settings = false;
                                this.catalog_open = false;
                                this.updates_open = false;
                                cx.notify();
                            }))
                    })
                    .child(
                        Button::new("settings")
                            .ghost()
                            .small()
                            .ml(px(7.))
                            .size(px(29.))
                            .p_0()
                            .border_1()
                            .border_color(rgb(p.line))
                            .rounded(px(5.))
                            .text_color(rgb(tool_color))
                            .child(
                                svg()
                                    .path("console/sliders.svg")
                                    .size(px(13.))
                                    .text_color(rgb(tool_color)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings = !this.settings;
                                this.catalog_open = false;
                                this.updates_open = false;
                                this.outputs_open = false;
                                cx.notify();
                            })),
                    )
                    .child(self.window_buttons())
                    ),
            )
            .child(
                div()
                    .id("console-subheader")
                    .flex_shrink_0()
                    .h(px(46.))
                    .px(px(23.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(9.))
                            .text_color(rgb(p.channels[0]))
                            .child(crate::ui::tracked("LINUX SENDS", 9., 1.17)),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(p.muted))
                            .child(if self.view.host {
                                "BEACN App connected"
                            } else if self.view.studio {
                                "BEACN App not answering"
                            } else {
                                "4 stereo channels"
                            }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(if local {
                        self.local_output_strip(&p, cx).into_any_element()
                    } else {
                        bank.into_any_element()
                    }),
            )
            .child(
                div()
                    .id("console-footer")
                    .flex_shrink_0()
                    .h(px(42.))
                    .px(px(21.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(9.))
                            .text_color(rgb(p.muted))
                            .child("THIS PC")
                            .child(svg().path("console/arrow.svg").size(px(12.)).text_color(rgb(p.muted)))
                            .child("STUDIO")
                            .child(svg().path("console/arrow.svg").size(px(12.)).text_color(rgb(p.muted)))
                            .child("STREAMING PC"),
                    )
                    .child({
                        let linked = self.view.apps.iter().filter(|a| a.channel > 0).count();
                        Button::new("manage-apps")
                            .ghost()
                            .small()
                            .disabled(self.view.local_output)
                            .h(px(22.))
                            .px(px(8.))
                            .text_color(rgb(p.muted))
                            .tooltip("All applications and their channels")
                            .child(div().text_size(px(10.)).child(format!(
                                "{linked} app{} linked · Manage",
                                if linked == 1 { "" } else { "s" }
                            )))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let same = this.catalog_open && this.channel == 0;
                                this.channel = 0;
                                this.catalog_open = !same;
                                this.settings = false;
                                this.updates_open = false;
                                this.outputs_open = false;
                                cx.notify();
                            }))
                    }),
            );
        if self.shown_overlay == Some(1) {
            let w = f32::from(console_width(window));
            let h = f32::from(console_height(window));
            let panel_w = (w - 40.).min(560.).max(360.);
            let max_h = (h - 24.).max(220.);
            body = body
                .child(self.scrim("settings-scrim", cx).opacity(overlay_fade))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.settings_panel(&p, cx, panel_w, max_h).opacity(overlay_fade)),
                );
        }
        if self.shown_overlay == Some(2) {
            body = body
                .child(self.scrim("updates-scrim", cx).opacity(overlay_fade))
                .child(self.updates_panel(&p, cx).opacity(overlay_fade));
        }
        if self.shown_overlay == Some(3) {
            body = body
                .child(self.scrim("outputs-scrim", cx).opacity(overlay_fade))
                .child(self.outputs_panel(&p, cx).opacity(overlay_fade));
        }
        let notice = self
            .feedback
            .clone()
            .or_else(|| self.view.message.clone())
            .or_else(|| {
                (self.view.phase == Phase::Retrying)
                    .then(|| self.view.audio_error.clone())
                    .flatten()
            })
            .or_else(|| {
                (self.view.phase == Phase::Running && self.view.studio && !self.view.audio_ready)
                    .then(|| self.view.audio_error.clone())
                    .flatten()
            });
        if let Some(message) = notice {
            body = body.child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .pb_2()
                    .text_xs()
                    .text_color(rgb(p.muted))
                    .child(beacn_linx_core::model::label(&message)),
            );
        }
        body = body.children(resize_handles());
        if self.shown_overlay == Some(4) {
            let apps = self.filtered_apps(cx);
            let empty = apps.is_empty();
            let filtering = !self.search.read(cx).value().is_empty();
            let rows = apps.iter().map(|app| self.row(app, cx)).collect::<Vec<_>>();
            let pair = self.channel;
            let title = if pair == 0 {
                "Applications".to_owned()
            } else {
                format!("Send to {}", crate::console::link_name(pair))
            };
            body = body
                .child(self.scrim("applications-scrim", cx).opacity(overlay_fade))
                .child(
                    panel(&p)
                        .id("applications-panel")
                        .top(px(62.))
                        .left(px(14.))
                        .right(px(14.))
                        .max_h(px(470.))
                        .p_3()
                        .gap_2()
                        .child(panel_header(&title, "close-applications", &p, cx))
                        .child(
                            Input::new(&self.search)
                                .id("search-input")
                                .small()
                                .cleanable(true)
                                .prefix(gpui_kit::component::Icon::new(IconName::Search).small()),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.muted))
                                .child(if pair == 0 {
                                    "Choose each application's channel with 1–4, or Off for the desktop output."
                                } else {
                                    "Click an application to send it to this channel."
                                }),
                        )
                        .child(
                            { let list = div()
                                .id("application-list")
                                .min_h(px(52.))
                                .max_h(px(340.))
                                .overflow_y_scroll()
                                .bg(rgb(p.well))
                                .rounded(px(6.))
                                .children(rows)
                                .when(empty, |el| {
                                    el.child(div().p_3().text_xs().text_color(rgb(p.muted)).child(
                                        if self.view.phase != Phase::Running {
                                            "Connect LinX to see applications."
                                        } else if filtering {
                                            "No matching applications."
                                        } else {
                                            "Play audio in an app to see it here."
                                        },
                                    ))
                                })
                                .test_support();
                            #[cfg(feature = "perf-harness")]
                            let list = list.track_scroll(&self.benchmark_scroll);
                            list },
                        )
                        .opacity(overlay_fade),
                );
        }
        body
    }
}

// GPUI consumes a pending token synchronously in Window::activate_window.
// Scope it to this handle so another asynchronous window cannot claim it.
pub(crate) fn activate_window(window: &Window, token: Option<String>) {
    if let Some(token) = token {
        crate::platform_patch::set_pending_activation_token(token);
        window.activate_window();
        // Clear the slot on backends that did not consume it (including X11).
        crate::platform_patch::set_pending_activation_token(String::new());
    } else {
        window.activate_window();
    }
}

pub(crate) fn open_console(cx: &mut App) {
    open_console_with(None, cx);
}

fn open_console_with(token: Option<String>, cx: &mut App) {
    // A user Show supersedes the no-tray login timeout, including while
    // the first Blood frame or native window is still pending.
    cx.global_mut::<LinkCore>().hidden_since = None;
    let token = token.filter(|t| crate::single_instance::valid_token(t));
    if let Some(window) = cx.global::<LinkCore>().console_window {
        if cx.windows().contains(&window) {
            cx.global_mut::<LinkCore>().console_minimize_on_open = false;
            cx.activate(true);
            let _ = window.update(cx, |_, window, _| activate_window(window, token));
            return;
        }
        cx.global_mut::<LinkCore>().console_window = None;
    }
    let core = cx.global_mut::<LinkCore>();
    #[cfg(feature = "blood-control")]
    if core.blood_desktop
        && !core.console_minimize_on_open
        && (core.blood_console || !core.console_opening)
    {
        let mut token = token;
        if !core.blood_console {
            let (panel, peer) = settings::Panel::pair(true);
            core.blood_console = core.worker.start_blood_console(
                &core.hidden_outputs, Some(&mut core.appearance), peer,
            );
            if core.blood_console { core.settings = panel; }
            core.console_opening = core.blood_console;
        }
        if core.blood_console {
            if core.console_opening || !core.worker.show_blood_console(&mut token) {
                // Retain only the latest Show until the new owner has a
                // configured, presented console or has fully gone away.
                core.console_activation = token;
                core.console_opening = true;
            }
            return;
        }
        core.blood_desktop = false;
        return open_console_with(token, cx);
    }
    core.console_activation = token;
    if core.console_opening {
        core.console_minimize_on_open = false;
        return;
    }
    core.console_opening = true;
    let options = WindowOptions {
        // The console is designed at 788x568; the window adds the
        // client-side shadow margin around it so nothing scrolls.
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(788. + 2. * FRAME_SHADOW), px(568. + 2. * FRAME_SHADOW)),
            cx,
        ))),
        window_min_size: Some(size(
            px(420. + 2. * FRAME_SHADOW),
            px(380. + 2. * FRAME_SHADOW),
        )),
        // LinX draws its own title bar: drag the header to move,
        // its own minimize/close buttons, edges to resize.
        titlebar: Some(TitlebarOptions {
            title: Some(if crate::updates::dev_build() { if cfg!(feature = "fast-memory-review") { "LinX Dev · Fast Memory Test" } else { "LinX Dev" } } else { "LinX" }.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(WindowDecorations::Client),
        window_background: WindowBackgroundAppearance::Transparent,
        // Matches io.github.linx.desktop so docks show LinX's icon.
        app_id: Some("io.github.linx".into()),
        ..Default::default()
    };
    cx.spawn(async move |cx| {
        let opened = cx
            .open_window(options, |window, cx| {
                let view = cx.new(|cx| LinkInterface::new(window, cx));
                cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
            })
            .await;
        cx.update(|cx| {
            let core = cx.global_mut::<LinkCore>();
            core.console_opening = false;
            let token = core.console_activation.take();
            let minimize = std::mem::take(&mut core.console_minimize_on_open);
            match opened {
                Ok(handle) => {
                    let handle: AnyWindowHandle = handle.into();
                    cx.global_mut::<LinkCore>().console_window = Some(handle);
                    if minimize {
                        let _ = handle.update(cx, |_, window, _| window.minimize_window());
                    } else {
                        cx.activate(true);
                        if token.is_some() {
                            let _ = handle.update(cx, |_, window, _| activate_window(window, token));
                        }
                    }
                }
                Err(error) => eprintln!("LinX console unavailable: {error}"),
            }
        });
    })
    .detach();
}

/// Put the synthetic console in the same real picker state as list-scroll.
#[cfg(feature = "perf-harness")]
pub(crate) fn memory_probe_picker(cx: &mut App, direction: Option<f32>) -> Option<f32> {
    let handle = cx.global::<LinkCore>().console_window?.downcast::<base::Root>()?;
    let view = handle.update(cx, |root, _, _| root.view().clone().downcast::<LinkInterface>().ok()).ok()??;
    if let Some(lines) = direction {
        let any = AnyWindowHandle::from(handle);
        let _ = any.update(cx, |_, window, cx| {
            window.scroll(
                SharedString::from("application-list"),
                ScrollDelta::Pixels(point(px(0.), px(lines * 20.))),
                cx,
            );
        });
    } else {
        view.update(cx, |ui, cx| {
            ui.catalog_open = true;
            ui.channel = 1;
            cx.notify();
        });
    }
    Some(f32::from(view.read(cx).benchmark_scroll.offset().y))
}

/// Round the console body inside the frame's 1px border, square on the
/// corners the compositor has tiled (where the frame is square too).
fn console_corners(body: Stateful<Div>, window: &Window) -> Stateful<Div> {
    let tiling = match window.window_decorations() {
        Decorations::Client { tiling } => tiling,
        Decorations::Server => return body.rounded(px(FRAME_RADIUS)),
    };
    let radius = px(FRAME_RADIUS - 1.);
    body.when(!(tiling.top || tiling.left), |b| b.rounded_tl(radius))
        .when(!(tiling.top || tiling.right), |b| b.rounded_tr(radius))
        .when(!(tiling.bottom || tiling.left), |b| b.rounded_bl(radius))
        .when(!(tiling.bottom || tiling.right), |b| b.rounded_br(radius))
}

/// Corner radius of the vendored gpui-component window frame (BORDER_RADIUS).
const FRAME_RADIUS: f32 = 10.0;

/// GPUI Kit's window border draws a client-side shadow margin of this size on
/// every side on Linux (gpui-component `window_border` SHADOW_SIZE) and sets
/// the platform inset to match; elsewhere it draws none.
#[cfg(target_os = "linux")]
const FRAME_SHADOW: f32 = 20.0;
#[cfg(not(target_os = "linux"))]
const FRAME_SHADOW: f32 = 0.0;

/// Width available to the console inside the window's shadow margin.
pub(crate) fn console_width(window: &Window) -> Pixels {
    let inset = window.client_inset().unwrap_or(px(0.));
    window.viewport_size().width - inset * 2.
}
#[cfg_attr(not(feature = "native-control"), allow(dead_code))]
pub(crate) fn console_height(window: &Window) -> Pixels {
    let inset = window.client_inset().unwrap_or(px(0.));
    window.viewport_size().height - inset * 2.
}

/// Resolve window ownership before GPUI can consume the launch token.
pub fn use_blood_desktop(instance: Option<&crate::single_instance::Instance>) -> bool {
    cfg!(feature = "blood-control")
        && instance.is_some()
        && std::env::var_os("LINX_BLOOD_CONTROL").is_some()
        && std::env::var_os("LINX_BLOOD_MONITOR").is_none()
        && std::env::var("LINX_WAYLAND_ACTIVATION").as_deref() == Ok("1")
}

/// Tray-resident app: closing the window keeps LinX routing in the tray.
/// Without a tray host, closing the window quits so LinX never runs hidden.
pub fn run(
    start_hidden: bool,
    start_map: bool,
    login_args: Vec<String>,
    instance: Option<crate::single_instance::Instance>,
    blood_desktop: bool,
    startup: Option<String>,
) {
    run_primary(start_hidden, start_map, login_args, instance, blood_desktop, startup, |_| {
        (LinkWorker::spawn(), crate::updates::Updates::load())
    });
}

#[cfg(all(test, feature = "perf-harness", feature = "blood-control", feature = "status-tray"))]
mod private_desktop;

#[cfg(all(feature = "perf-harness", feature = "blood-control"))]
mod worker_benchmark;

fn run_primary(
    start_hidden: bool,
    start_map: bool,
    login_args: Vec<String>,
    instance: Option<crate::single_instance::Instance>,
    blood_desktop: bool,
    startup: Option<String>,
    services: impl FnOnce(&mut App) -> (LinkWorker, crate::updates::Updates) + 'static,
) {
    crate::shutdown::install();
    application().with_assets(crate::ui::Assets).run(move |cx| {
        init(cx);
        let appearance = if instance.is_some() {
            AppearanceSettings::user()
        } else {
            AppearanceSettings::default()
        };
        let mode = if appearance.current().light { ThemeMode::Light } else { ThemeMode::Dark };
        Theme::change(mode, None, cx);
        Theme::update(cx, |theme| theme.window_radius = px(FRAME_RADIUS));
        cx.set_quit_mode(QuitMode::Explicit);
        let (worker, updates) = services(cx);
        let hidden_outputs = beacn_linx_core::link::HiddenOutputs::user().load();
        #[cfg(feature = "blood-control")]
        let worker = {
            let mut worker = worker;
            if instance.is_some() && !blood_desktop {
                worker.start_blood_control(&hidden_outputs, None);
            }
            worker
        };
        #[cfg(not(feature = "blood-control"))]
        let _ = blood_desktop;
        #[cfg(feature = "blood-monitor")]
        let (worker, settings) = {
            let mut worker = worker;
            let panel = settings::Panel::start_monitor(&mut worker, &hidden_outputs);
            (worker, panel)
        };
        cx.set_global(LinkCore {
            worker,
            login_args,
            hidden_since: start_hidden.then(std::time::Instant::now),
            autostart: beacn_linx_core::autostart::enabled(),
            #[cfg(feature = "blood-monitor")]
            settings,
            #[cfg(all(feature = "status-tray", target_os = "linux"))]
            tray: Some(beacn_linx_core::tray::Tray::spawn()),
            instance,
            updates,
            update_unseen: false,
            hidden_outputs,
            console_window: None,
            console_opening: false,
            console_activation: None,
            #[cfg(feature = "blood-control")]
            blood_desktop,
            #[cfg(feature = "blood-control")]
            blood_console: false,
            console_minimize_on_open: false,
            map_window: None,
            map_opening: None,
            appearance,
            map_light: std::env::var("VK_DRIVER_FILES").is_ok_and(|f| f.contains("lvp_icd")),
            #[cfg(feature = "perf-harness")]
            benchmark_full_map: false,
            #[cfg(feature = "perf-harness")]
            benchmark_mixer_start: None,
            map_close_requested: false,
            #[cfg(feature = "perf-harness")]
            map_open_started: None,
            #[cfg(feature = "perf-harness")]
            map_window_ready_ms: None,
            #[cfg(feature = "perf-harness")]
            map_first_frame_ms: None,
            #[cfg(feature = "perf-harness")]
            map_fade_done_ms: None,
            hotkey: Some(crate::hotkey::Hotkey::spawn()),
        });
        cx.on_app_quit(|cx| {
            LinkCore::stop(cx);
            async {}
        })
        .detach();
        crate::app_icons::warm();
        let presses = cx
            .global_mut::<LinkCore>()
            .hotkey
            .as_mut()
            .and_then(crate::hotkey::Hotkey::take_presses);
        if let Some(mut presses) = presses {
            use futures_util::StreamExt as _;
            cx.spawn(async move |cx| {
                while presses.next().await.is_some() {
                    cx.update(|cx| {
                        if let Some(hotkey) = cx.global::<LinkCore>().hotkey.as_ref() {
                            let _ = hotkey.take();
                        }
                        let core = cx.global::<LinkCore>();
                        if core.map_active() || core.worker.view_arc().phase == Phase::Running {
                            crate::sound_map::toggle(None, cx);
                        }
                    });
                }
            })
            .detach();
        }
        cx.on_window_closed(|cx, _| {
            let open = cx.windows();
            let opening = {
                let core = cx.global_mut::<LinkCore>();
                if core.map_window.is_some_and(|w| !open.contains(&w)) {
                    core.map_window = None;
                }
                core.has_pending_or_external_window()
            };
            if cx.windows().is_empty() && !opening && !tray_available(cx) {
                LinkCore::stop(cx);
                cx.quit();
            }
        })
        .detach();
        if start_map {
            crate::sound_map::toggle(startup, cx);
        } else if !start_hidden {
            open_console_with(startup, cx);
        }
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let quit = cx.update(|cx| {
                    if crate::shutdown::requested() {
                        return true;
                    }
                    let core = cx.global_mut::<LinkCore>();
                    let changed = core.updates.poll();
                    #[cfg(feature = "blood-control")]
                    let changed = core.worker.poll_blood_outputs(&mut core.hidden_outputs) || changed;
                    #[cfg(feature = "blood-monitor")]
                    if core.poll_settings() { return true; }
                    if core.updates.take_announcement().is_some() {
                        core.update_unseen = true;
                    }
                    if changed {
                        cx.refresh_windows();
                    }
                    tray_tick(cx)
                });
                if quit {
                    let _ = cx.update(|cx| {
                        LinkCore::stop(cx);
                        cx.quit();
                    });
                    break;
                }
            }
        })
        .detach();
    });
}

/// Entry point used only by the feature-gated `--benchmark` CLI.
#[cfg(feature = "perf-harness")]
pub fn run_benchmark(scene: String, seconds: u64, app_count: usize) -> Result<(), String> {
    crate::perf_harness::require_private_session()?;
    #[cfg(feature = "blood-control")]
    if matches!(scene.as_str(), "worker-active" | "worker-idle") {
        return worker_benchmark::run(scene == "worker-active", seconds, app_count);
    }
    // A private pointer opens and dismisses the actual layer over a live
    // four-strip console. The legacy repeated-open-close timer stays separate.
    let reopen = scene == "map-reopen";
    let mixer = reopen || matches!(scene.as_str(), "mixer-active" | "mixer-idle");
    let paired_picker = scene == "picker-scroll";
    if !mixer && !paired_picker && !["map-idle", "map-active", "map-minimal", "list-scroll", "drag", "repeated-open-close", "memory-cycle"].contains(&scene.as_str()) {
        return Err(format!("unknown benchmark scene: {scene}"));
    }
    if !(5..=600).contains(&seconds) {
        return Err("benchmark duration must be 5..600 seconds".into());
    }
    if !(16..=64).contains(&app_count) && !(app_count == 4 && scene != "list-scroll") {
        return Err("use 16..64 apps for scrolling, or 4 or 16..64 for other scenes".into());
    }
    if (mixer || scene == "map-minimal") && app_count != 4 {
        return Err(format!("{scene} requires the 4-app fixture"));
    }
    if paired_picker && app_count != 32 {
        return Err("picker-scroll requires the 32-app fixture".into());
    }
    let active = !matches!(scene.as_str(), "map-idle" | "mixer-idle");
    let benchmark_full_map = reopen || (app_count == 4
        && matches!(scene.as_str(), "map-active" | "map-idle" | "map-minimal" | "drag"));
    let mut initial = beacn_linx_core::link::synthetic_fixture(app_count, active);
    if mixer {
        crate::perf_harness::configure_mixer(&mut initial);
    }
    if scene == "memory-cycle" {
        if let Ok(level) = std::env::var("LINX_MEMORY_APP_VOLUME") {
            let level = level.parse::<u16>().unwrap_or(1000).min(1000);
            for app in &mut initial.apps { app.volume = Some(level); }
        }
    }
    crate::shutdown::install();
    application().with_assets(crate::ui::Assets).run(move |cx| {
        init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |theme| theme.window_radius = px(FRAME_RADIUS));
        cx.set_quit_mode(QuitMode::Explicit);
        cx.set_global(LinkCore {
            worker: LinkWorker::synthetic(initial),
            login_args: Vec::new(),
            hidden_since: None,
            autostart: false,
            #[cfg(feature = "blood-monitor")]
            settings: None,
            #[cfg(all(feature = "status-tray", target_os = "linux"))]
            tray: None,
            instance: None,
            updates: crate::updates::Updates::isolated(),
            update_unseen: false,
            hidden_outputs: Default::default(),
            console_window: None,
            console_opening: false,
            console_activation: None,
            #[cfg(feature = "blood-control")]
            blood_desktop: false,
            #[cfg(feature = "blood-control")]
            blood_console: false,
            console_minimize_on_open: false,
            map_window: None,
            map_opening: None,
            appearance: AppearanceSettings::default(),
            benchmark_full_map,
            benchmark_mixer_start: (mixer && active).then(Instant::now),
            map_light: !benchmark_full_map && std::env::var("VK_DRIVER_FILES").is_ok_and(|f| f.contains("lvp_icd")),
            map_close_requested: false,
            #[cfg(feature = "perf-harness")]
            map_open_started: None,
            #[cfg(feature = "perf-harness")]
            map_window_ready_ms: None,
            #[cfg(feature = "perf-harness")]
            map_first_frame_ms: None,
            #[cfg(feature = "perf-harness")]
            map_fade_done_ms: None,
            hotkey: None,
        });
        cx.on_app_quit(|cx| {
            LinkCore::stop(cx);
            async {}
        }).detach();
        if scene == "memory-cycle" {
            crate::path_memory_probe::start(cx);
            return;
        }
        if scene == "map-minimal" {
            cx.global_mut::<LinkCore>().appearance.set_minimal(true);
        }
        if !benchmark_full_map && !mixer && !paired_picker {
            crate::app_icons::warm();
            let view = cx.global::<LinkCore>().worker.view_arc();
            crate::app_icons::prefetch(
                view.apps
                    .iter()
                    .map(|a| (a.icon.as_str(), a.binary.as_str(), a.name.as_str())),
            );
        }
        match scene.as_str() {
            "map-idle" | "map-active" | "map-minimal" | "drag" => crate::sound_map::toggle(None, cx),
            "list-scroll" | "picker-scroll" | "mixer-active" | "mixer-idle" | "map-reopen"
            | "repeated-open-close" => open_console(cx),
            _ => unreachable!(),
        }
        cx.spawn(async move |cx| {
            let start = std::time::Instant::now();
            let mut sampled = false;
            let mut ui_start = 0;
            let mut map_start = 0;
            let mut frame_before = None;
            #[cfg(feature = "gpui-fast")]
            let mut layout_nodes_before = None;
            let mut last_action = std::time::Instant::now();
            let mut scroll_step = 0u64;
            let mut scroll_forward = 0u64;
            let mut scroll_backward = 0u64;
            let mut max_scroll_px = 0.0f32;
            let mut picker_prepared = scene != "list-scroll" && !paired_picker;
            // The overlay handle can outlive its window until the next toggle.
            // Sample the same persistent mixer for both reopen boundaries.
            let measured_window = |cx: &App| {
                let core = cx.global::<LinkCore>();
                if reopen {
                    core.console_window
                } else {
                    core.map_window.filter(|h| cx.windows().contains(h)).or(core.console_window)
                }
            };
            if mixer {
                eprintln!("BENCH_METERS {}", serde_json::json!(crate::perf_harness::mixer_checkpoints()));
            }
            if benchmark_full_map {
                eprintln!("BENCH_PULSES {}", serde_json::json!(crate::perf_harness::pulse_checkpoints()));
            }
            eprintln!("BENCH_READY scene={scene} pid={}", std::process::id());
            loop {
                // Paired scenes use the UI clock or a private pointer.
                // The sampler only needs the two boundaries after setup.
                let wait = if (benchmark_full_map && scene != "drag") || mixer || (paired_picker && picker_prepared) {
                    let deadline = Duration::from_secs(if sampled { seconds + 3 } else { 3 });
                    deadline.saturating_sub(start.elapsed())
                } else {
                    Duration::from_millis(80)
                };
                cx.background_executor().timer(wait).await;
                let elapsed = start.elapsed();
                let finish = elapsed >= Duration::from_secs(seconds + 3)
                    && (scene != "list-scroll" || scroll_step % 16 == 0);
                let _ = cx.update(|cx| {
                    if !picker_prepared && elapsed >= Duration::from_millis(200) {
                        if let Some(handle) = cx.global::<LinkCore>().console_window.and_then(|h| h.downcast::<base::Root>()) {
                            if let Ok(view) = handle.update(cx, |root, _, _| root.view().clone().downcast::<LinkInterface>().ok()) {
                                if let Some(view) = view {
                                    view.update(cx, |ui, cx| {
                                        ui.catalog_open = true;
                                        ui.channel = if paired_picker { 0 } else { 1 };
                                        if paired_picker {
                                            ui.benchmark_offsets = Some(Vec::with_capacity(32));
                                        }
                                        cx.notify();
                                    });
                                    picker_prepared = true;
                                }
                            }
                        }
                    }
                    if !sampled && elapsed >= Duration::from_secs(3) {
                        (ui_start, map_start) = crate::perf_harness::counter_snapshot();
                        let handle = measured_window(cx);
                        if let Some(handle) = handle {
                            let _ = handle.update(cx, |_, window, _| {
                                frame_before = Some(window.frame_duration_snapshot());
                                #[cfg(feature = "gpui-fast")]
                                {
                                    window.reset_layout_stats();
                                    layout_nodes_before = Some(window.layout_node_count());
                                }
                            });
                        }
                        sampled = true;
                    }
                    if elapsed >= Duration::from_secs(3) && !finish {
                        match scene.as_str() {
                            "drag" if last_action.elapsed() >= Duration::from_millis(700) => {
                                let handle = cx.global::<LinkCore>().map_window.and_then(|h| h.downcast::<crate::sound_map::SoundMap>());
                                if let Some(handle) = handle {
                                    let points = handle.update(cx, |map, _, cx| map.benchmark_drag_points(cx));
                                    if let Ok(Some((start, end))) = points {
                                        // Dispatch outside the entity borrow: its handlers update the map.
                                        let _ = AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                                            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: start, click_count: 1, ..Default::default() }), cx);
                                            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: end, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
                                            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: end, click_count: 1, ..Default::default() }), cx);
                                        });
                                    }
                                }
                                last_action = std::time::Instant::now();
                            }
                            "list-scroll" if last_action.elapsed() >= Duration::from_millis(180) => {
                                let handle = cx.global::<LinkCore>().console_window;
                                if let Some(handle) = handle {
                                    let forward = scroll_step % 16 < 8;
                                    let lines = if forward { -6.0 } else { 6.0 };
                                    let _ = handle.update(cx, |_, window, cx| {
                                        window.scroll(SharedString::from("application-list"), ScrollDelta::Pixels(point(px(0.), px(lines * 20.))), cx);
                                    });
                                }
                                if let Some(handle) = cx.global::<LinkCore>().console_window.and_then(|h| h.downcast::<base::Root>()) {
                                    let _ = handle.update(cx, |root, _, cx| {
                                        if let Ok(ui) = root.view().clone().downcast::<LinkInterface>() {
                                            max_scroll_px = max_scroll_px.max(f32::from(ui.read(cx).benchmark_scroll.offset().y).abs());
                                        }
                                    });
                                }
                                if scroll_step % 16 < 8 { scroll_forward += 1; } else { scroll_backward += 1; }
                                scroll_step += 1;
                                last_action = std::time::Instant::now();
                            }
                            "repeated-open-close" if last_action.elapsed() >= Duration::from_millis(1400) => {
                                crate::sound_map::toggle(None, cx);
                                last_action = std::time::Instant::now();
                            }
                            _ => {}
                        }
                    }
                    if finish {
                        let (ui_end, map_end) = crate::perf_harness::counter_snapshot();
                        let view = cx.global::<LinkCore>().worker.view();
                        let mut result = serde_json::json!({
                            "scene": scene,
                            "light": cx.global::<LinkCore>().map_light,
                            "fixed_full_map": benchmark_full_map,
                            "minimal": cx.global::<LinkCore>().appearance.current().minimal,
                            "elapsed_s": elapsed.as_secs_f64(),
                            "sample_s": seconds,
                            "apps": view.apps.len(),
                            "outputs": view.outputs.len(),
                            "ui_renders": ui_end.saturating_sub(ui_start),
                            "map_renders": map_end.saturating_sub(map_start),
                            "scroll_forward": scroll_forward,
                            "scroll_backward": scroll_backward,
                            "scroll_reversed": scroll_forward > 0 && scroll_backward > 0 && max_scroll_px > 20.,
                            "max_scroll_px": max_scroll_px,
                            "backend": if cfg!(feature = "gpui-fast") { "fast-patched" } else { "default" },
                            "phase": format!("{:?}", view.phase),
                        });
                        #[cfg(feature = "perf-harness")]
                        {
                            let core = cx.global::<LinkCore>();
                            result["map_open"] = serde_json::json!({
                                "window_ms": core.map_window_ready_ms,
                                "first_frame_ms": core.map_first_frame_ms,
                                "fade_done_ms": core.map_fade_done_ms,
                            });
                        }
                        let handle = measured_window(cx);
                        if let Some(handle) = handle {
                            if let Ok(frame) = handle.update(cx, |_, window, _| {
                                let mut end = window.frame_duration_snapshot();
                                if let Some(before) = frame_before.as_ref() {
                                    let _ = end.draw_duration_histogram.subtract(&before.draw_duration_histogram);
                                    let _ = end.present_interval_histogram.subtract(&before.present_interval_histogram);
                                }
                                let draw = &end.draw_duration_histogram;
                                let present = &end.present_interval_histogram;
                                let value = serde_json::json!({
                                    "frames": draw.len(),
                                    "width": f32::from(window.viewport_size().width),
                                    "height": f32::from(window.viewport_size().height),
                                    "draw_p95_ms": if draw.is_empty() { serde_json::Value::Null } else { serde_json::json!(draw.value_at_quantile(0.95) as f64 / 1e6) },
                                    "present_p50_ms": if present.is_empty() { serde_json::Value::Null } else { serde_json::json!(present.value_at_quantile(0.5) as f64 / 1e6) },
                                    "gpu": format!("{:?}", window.gpu_specs()),
                                });
                                #[cfg(feature = "gpui-fast")]
                                {
                                    let stats = window.layout_stats();
                                    let mut value = value;
                                    value["layout_nodes_at_sample"] = serde_json::json!(layout_nodes_before);
                                    value["layout_nodes_at_end"] = serde_json::json!(window.layout_node_count());
                                    value["layout_nodes_created"] = serde_json::json!(stats.nodes_created);
                                    value["layout_nodes_reused"] = serde_json::json!(stats.nodes_reused);
                                    value["layout_nodes_freed"] = serde_json::json!(stats.nodes_freed);
                                    value["measurements_kept"] = serde_json::json!(stats.measurements_kept);
                                    value["measurements_replayed"] = serde_json::json!(stats.measurements_replayed);
                                    value["measure_calls"] = serde_json::json!(stats.measure_calls);
                                    value["layer_frames_composited"] = serde_json::json!(stats.layer_frames_composited);
                                    value["layer_frames_repainted"] = serde_json::json!(stats.layer_frames_repainted);
                                    value["views_reused"] = serde_json::json!(stats.views_reused);
                                    value["views_built"] = serde_json::json!(stats.views_built);
                                    value
                                }
                                #[cfg(not(feature = "gpui-fast"))]
                                { value }
                            }) {
                                result["render_stats"] = frame;
                            }
                        }
                        if paired_picker {
                            if let Some(handle) = cx.global::<LinkCore>().console_window.and_then(|h| h.downcast::<base::Root>()) {
                                let _ = handle.update(cx, |root, _, cx| {
                                    if let Ok(ui) = root.view().clone().downcast::<LinkInterface>() {
                                        let ui = ui.read(cx);
                                        result["offsets"] = serde_json::json!(ui.benchmark_offsets);
                                        result["rows"] = serde_json::json!(ui.picker.iter()
                                            .map(|a| (&a.name, a.channel, a.running)).collect::<Vec<_>>());
                                    }
                                });
                            }
                        }
                        eprintln!("BENCH_RESULT {result}");
                        LinkCore::stop(cx);
                        cx.quit();
                    }
                });
                if finish { break; }
            }
        }).detach();
    });
    Ok(())
}

/// Window close: true lets the window close (LinX stays in the tray);
/// without a tray the window is minimized instead so routing continues.
pub(crate) fn close_requested(window: &mut Window, cx: &mut App) -> bool {
    if tray_available(cx) {
        return true;
    }
    window.minimize_window();
    false
}

fn tray_available(cx: &App) -> bool {
    #[cfg(all(feature = "status-tray", target_os = "linux"))]
    {
        cx.global::<LinkCore>().tray.as_ref().and_then(|tray| tray.available()) == Some(true)
    }
    #[cfg(not(all(feature = "status-tray", target_os = "linux")))]
    {
        let _ = cx;
        false
    }
}

/// Started hidden: stay in the tray; without a tray host (or if none has
/// answered after a few seconds), show the window minimized instead.
fn reveal_if_no_tray(cx: &mut App) {
    let Some(since) = cx.global::<LinkCore>().hidden_since else {
        return;
    };
    let tray = {
        #[cfg(all(feature = "status-tray", target_os = "linux"))]
        {
            cx.global::<LinkCore>().tray.as_ref().and_then(|tray| tray.available())
        }
        #[cfg(not(all(feature = "status-tray", target_os = "linux")))]
        {
            Some(false)
        }
    };
    match tray {
        Some(true) => cx.global_mut::<LinkCore>().hidden_since = None,
        Some(false) => {}
        None if since.elapsed() < Duration::from_secs(4) => return,
        None => {}
    }
    if tray == Some(true) {
        return;
    }
    cx.global_mut::<LinkCore>().hidden_since = None;
    cx.global_mut::<LinkCore>().console_minimize_on_open = true;
    open_console(cx);
}

/// Only the opt-in desktop delegates the console. A hidden login creates
/// no companion until Show. Closing it leaves the primary and tray intact.
#[cfg(feature = "blood-control")]
fn poll_blood_console(cx: &mut App) -> bool {
    let core = cx.global_mut::<LinkCore>();
    if !core.blood_console {
        return false;
    }
    let ready = core.worker.blood_console_ready();
    let light = core.appearance.current().light;
    if ready.is_none() {
        core.appearance.detach();
        core.settings = None;
    } else {
        core.appearance.poll_appearance();
    }
    let next = core.appearance.current().light;
    if light != next {
        Theme::change(if next { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
        Theme::update(cx, |theme| theme.window_radius = px(FRAME_RADIUS));
    }
    let core = cx.global_mut::<LinkCore>();
    match ready {
        Some(true) if core.console_opening => {
            if core.console_activation.is_none()
                || core.worker.show_blood_console(&mut core.console_activation)
            {
                core.console_opening = false;
            }
        }
        Some(_) => {}
        None => {
            core.blood_console = false;
            let opening = std::mem::take(&mut core.console_opening);
            let token = core.console_activation.take();
            if opening && !core.worker.blood_console_was_presented() {
                // Unavailable staged host, failed spawn or missing handshake.
                // The guard is gone only after Companion reaps its child.
                core.blood_desktop = false;
                open_console_with(token, cx);
            } else {
                return cx.windows().is_empty() && cx.global::<LinkCore>().map_opening.is_none()
                    && !tray_available(cx);
            }
        }
    }
    false
}

/// Mirror status into the tray and handle its menu. True requests Quit.
fn tray_tick(cx: &mut App) -> bool {
    reveal_if_no_tray(cx);
    #[cfg(feature = "blood-control")]
    if poll_blood_console(cx) {
        return true;
    }
    #[cfg(feature = "blood-control")]
    if let Some(token) = cx.global::<LinkCore>().worker.take_blood_map_request() {
        crate::sound_map::toggle(token, cx);
    }
    // Another launch of LinX: show this window instead (a hidden login
    // launch only confirms LinX is running).
    let requests = cx
        .global::<LinkCore>()
        .instance
        .as_ref()
        .map(|i| i.requests())
        .unwrap_or_default();
    let mut show = None;
    for request in requests {
        match request {
            crate::single_instance::Request::Map(token) => crate::sound_map::toggle(token, cx),
            crate::single_instance::Request::Show(token) => show = Some(token),
            crate::single_instance::Request::Hidden => {}
        }
    }
    {
        let view = cx.global::<LinkCore>().worker.view_arc();
        crate::app_icons::prefetch(
            view.apps
                .iter()
                .map(|a| (a.icon.as_str(), a.binary.as_str(), a.name.as_str())),
        );
    }
    if let Some(token) = show {
        open_console_with(token, cx);
    }
    #[cfg(all(feature = "status-tray", target_os = "linux"))]
    {
        use beacn_linx_core::tray;
        let core = cx.global::<LinkCore>();
        let view = core.worker.view_arc();
        let Some(tray) = core.tray.as_ref() else { return false };
        tray.update(status_of(&view), view.phase == Phase::Running);
        #[cfg(feature = "blood-monitor")]
        tray.set_reopen_monitor(core.worker.can_reopen_blood_monitor());
        tray.set_outputs(
            view.outputs
                .iter()
                .filter(|o| {
                    !core.hidden_outputs.contains(&o.name)
                        || view.default_output.as_deref() == Some(o.name.as_str())
                })
                .map(|o| (o.name.clone(), o.description.clone()))
                .collect(),
            view.default_output.clone(),
        );
        let actions = tray.take_actions();
        if actions.flags & tray::STOP != 0 {
            let _ = core.worker.send(LinkCommand::Pause);
        }
        if actions.flags & tray::OUTPUT != 0 {
            if let Some(name) = tray.take_output() {
                let _ = core.worker.send(LinkCommand::DefaultOutput(name));
            }
        }
        if actions.flags & tray::QUIT != 0 {
            return true;
        }
        #[cfg(feature = "blood-monitor")]
        if actions.flags & tray::REOPEN_MONITOR != 0 && core.worker.can_reopen_blood_monitor() {
            let core = cx.global_mut::<LinkCore>();
            core.settings = settings::Panel::start_monitor(&mut core.worker, &core.hidden_outputs);
        }
        if actions.flags & tray::MAP != 0 {
            crate::sound_map::toggle(actions.map_token, cx);
        }
        if actions.flags & tray::SHOW != 0 {
            open_console_with(actions.show_token, cx);
        }
        // The tray host went away while the window was closed: quit rather
        // than keep running invisibly. A window being opened asynchronously
        // is not closed.
        let opening = cx.global::<LinkCore>().has_pending_or_external_window();
        if cx.windows().is_empty() && !opening
            && cx.global::<LinkCore>().tray.as_ref().and_then(|t| t.available()) == Some(false)
        {
            return true;
        }
    }
    #[cfg(not(all(feature = "status-tray", target_os = "linux")))]
    let _ = cx;
    false
}

#[cfg(test)]
mod tests {
    use super::{merge_picker, picker_order, LinkApp};

    fn app(key: &str, channel: u8, running: bool) -> LinkApp {
        LinkApp {
            key: key.into(),
            name: key.into(),
            channel,
            remembered: (channel > 0).then_some(channel),
            pinned: None,
            running,
            streams: 1,
            icon: String::new(),
            binary: String::new(),
            volume: None,
            mute: false,
        }
    }

    #[test]
    fn manager_lists_linked_applications_first() {
        let rows = picker_order(&[app("Brave", 0, true), app("Discord", 3, false), app("Spotify", 2, true)], 0);
        let names: Vec<_> = rows.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Spotify", "Discord", "Brave"]);
    }

    #[test]
    fn picker_rows_keep_their_place_while_apps_come_and_go() {
        let mut rows = picker_order(&[app("Brave", 0, true), app("Discord", 2, false), app("Spotify", 0, false)], 2);
        let keys = |rows: &[LinkApp]| rows.iter().map(|a| a.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&rows), ["Discord", "Brave", "Spotify"]);
        // Brave stops, Spotify starts playing, Firefox appears.
        merge_picker(&mut rows, &[app("Discord", 2, false), app("Spotify", 0, true), app("Firefox", 0, true)]);
        assert_eq!(keys(&rows), ["Discord", "Brave", "Spotify", "Firefox"]);
        assert_eq!((rows[1].streams, rows[1].running), (0, false));
        assert!(rows[2].running);
        // Brave plays again: same row, live data.
        merge_picker(&mut rows, &[app("Brave", 3, true), app("Discord", 2, false)]);
        assert_eq!(keys(&rows), ["Discord", "Brave", "Spotify", "Firefox"]);
        assert_eq!((rows[1].channel, rows[1].streams), (3, 1));
    }
}
