//! Optional Linux StatusNotifierItem. Bus work never runs on the render thread.
use crate::icon::{self, Status};
use ksni::blocking::TrayMethods;
use std::sync::{Arc, Mutex};

pub const SHOW: u8 = 1;
pub const STOP: u8 = 2;
pub const QUIT: u8 = 4;
/// A sound output was picked; read it with [`Tray::take_output`].
pub const OUTPUT: u8 = 8;
/// "Sound map" was chosen.
pub const MAP: u8 = 16;
#[cfg(feature = "blood-monitor")]
pub const REOPEN_MONITOR: u8 = 32;

#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub struct Actions {
    pub flags: u8,
    pub map_token: Option<String>,
    pub show_token: Option<String>,
}

impl Actions {
    fn record(&mut self, flags: u8) {
        self.flags |= flags;
    }

    fn record_token(&mut self, flag: u8, token: Option<String>) {
        self.flags |= flag;
        match flag {
            MAP => self.map_token = token,
            SHOW => self.show_token = token,
            _ => {}
        }
    }

    fn drain(&mut self) -> Actions {
        std::mem::take(self)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct View {
    status: Status,
    running: bool,
    #[cfg(feature = "blood-monitor")]
    reopen_monitor: bool,
    /// Desktop outputs as (node.name, description), and the default's name.
    outputs: Vec<(String, String)>,
    default_output: Option<String>,
}
struct Item {
    view: View,
    actions: Arc<Mutex<Actions>>,
    availability: Arc<Mutex<Option<bool>>>,
    /// Output picked from the "Sound output" submenu.
    chosen: Arc<Mutex<Option<String>>>,
}
/// xdg-activation token of the click being handled, if the tray host gave
/// one. KDE may deliver it a moment after the click event starts.
fn click_token() -> Option<String> {
    if let Some(token) = ksni::current_xdg_activation_token() {
        return Some(token);
    }
    std::thread::sleep(std::time::Duration::from_millis(1));
    ksni::current_xdg_activation_token()
}
impl Item {
    fn remember_click_token(&mut self, flag: u8) {
        // Query ksni before acquiring the shared batch lock: its token lookup
        // can wait briefly for the host to publish the token.
        let token = click_token();
        self.actions.lock().unwrap().record_token(flag, token);
    }
    fn queue_action(&self, flag: u8) {
        self.actions.lock().unwrap().record(flag);
    }
}
impl ksni::Tray for Item {
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        // ksni keeps the item alive for re-registration. That alone does
        // not give a hidden primary a usable tray.
        *self.availability.lock().unwrap() = Some(false);
        true
    }
    fn watcher_online(&self) {
        *self.availability.lock().unwrap() = Some(true);
    }
    fn id(&self) -> String {
        "beacn-linx".into()
    }
    fn title(&self) -> String {
        format!("LinX · {}", self.view.status.label())
    }
    fn status(&self) -> ksni::Status {
        if self.view.status == Status::Error {
            ksni::Status::NeedsAttention
        } else {
            ksni::Status::Active
        }
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 22, 32, 64]
            .into_iter()
            .map(|size| {
                let image = icon::raster(self.view.status, size);
                let data = image
                    .rgba
                    .chunks_exact(4)
                    .flat_map(|p| [p[3], p[0], p[1], p[2]])
                    .collect();
                ksni::Icon {
                    width: size as i32,
                    height: size as i32,
                    data,
                }
            })
            .collect()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "LinX".into(),
            description: self.view.status.label().into(),
            ..Default::default()
        }
    }
    fn attention_icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon_pixmap()
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.remember_click_token(SHOW);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{RadioGroup, RadioItem, StandardItem, SubMenu};
        let mut items: Vec<ksni::MenuItem<Self>> = vec![
            StandardItem {
                label: self.view.status.label().into(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Open LinX".into(),
                activate: Box::new(|item: &mut Self| {
                    item.remember_click_token(SHOW);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Sound map".into(),
                enabled: self.view.running,
                activate: Box::new(|item: &mut Self| {
                    item.remember_click_token(MAP);
                }),
                ..Default::default()
            }
            .into(),
        ];
        #[cfg(feature = "blood-monitor")]
        if self.view.reopen_monitor {
            items.push(
                StandardItem {
                    label: "Reopen read-only monitor".into(),
                    activate: Box::new(|item: &mut Self| item.queue_action(REOPEN_MONITOR)),
                    ..Default::default()
                }
                .into(),
            );
        }
        if !self.view.outputs.is_empty() {
            let names: Vec<String> = self.view.outputs.iter().map(|(n, _)| n.clone()).collect();
            let selected = self
                .view
                .default_output
                .as_ref()
                .and_then(|d| names.iter().position(|n| n == d))
                .unwrap_or(usize::MAX);
            items.push(
                SubMenu {
                    label: "Sound output".into(),
                    submenu: vec![RadioGroup {
                        selected,
                        select: Box::new(move |item: &mut Self, index| {
                            if let Some(name) = names.get(index) {
                                *item.chosen.lock().unwrap() = Some(name.clone());
                                item.queue_action(OUTPUT);
                            }
                        }),
                        options: self
                            .view
                            .outputs
                            .iter()
                            .map(|(_, description)| RadioItem {
                                label: description.replace('_', "__"),
                                ..Default::default()
                            })
                            .collect(),
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        items.extend([
            StandardItem {
                label: "Stop link".into(),
                enabled: self.view.running,
                activate: Box::new(|item: &mut Self| {
                    item.queue_action(STOP);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|item: &mut Self| {
                    item.queue_action(QUIT);
                }),
                ..Default::default()
            }
            .into(),
        ]);
        items
    }
}
pub struct Tray {
    view: Arc<Mutex<Option<View>>>,
    actions: Arc<Mutex<Actions>>,
    chosen: Arc<Mutex<Option<String>>>,
    availability: Arc<Mutex<Option<bool>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Default for Tray {
    fn default() -> Self {
        Self::spawn()
    }
}
impl Tray {
    pub fn spawn() -> Self {
        let initial = View {
            status: Status::Disconnected,
            running: false,
            #[cfg(feature = "blood-monitor")]
            reopen_monitor: false,
            outputs: Vec::new(),
            default_output: None,
        };
        let view = Arc::new(Mutex::new(Some(initial.clone())));
        let actions = Arc::new(Mutex::new(Actions::default()));
        let availability = Arc::new(Mutex::new(None));
        let chosen = Arc::new(Mutex::new(None));
        let (state, pending, ready, pick) = (
            view.clone(),
            actions.clone(),
            availability.clone(),
            chosen.clone(),
        );
        let thread = std::thread::spawn(move || {
            let handle = match (Item {
                view: initial.clone(),
                actions: pending,
                availability: ready.clone(),
                chosen: pick,
            })
            .spawn()
            {
                Ok(handle) => handle,
                Err(_) => {
                    *ready.lock().unwrap() = Some(false);
                    return;
                }
            };
            // A watcher callback may have run while spawn was returning.
            ready.lock().unwrap().get_or_insert(true);
            let mut previous = initial;
            loop {
                let current = state.lock().unwrap().clone();
                let Some(current) = current else {
                    break;
                };
                if handle.is_closed() {
                    *ready.lock().unwrap() = Some(false);
                    break;
                }
                if previous != current {
                    let next = current.clone();
                    handle.update(|item| item.view = next);
                    previous = current;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            handle.shutdown().wait();
        });
        Self {
            view,
            actions,
            chosen,
            availability,
            thread: Some(thread),
        }
    }
    pub fn update(&self, status: Status, running: bool) {
        if let Some(view) = self.view.lock().unwrap().as_mut() {
            view.status = status;
            view.running = running;
        }
    }
    #[cfg(feature = "blood-monitor")]
    pub fn set_reopen_monitor(&self, available: bool) {
        if let Some(view) = self.view.lock().unwrap().as_mut() {
            view.reopen_monitor = available;
        }
    }
    /// Desktop outputs for the "Sound output" submenu, as (node.name,
    /// description), and the current default's name. Empty hides the menu.
    pub fn set_outputs(&self, outputs: Vec<(String, String)>, default_output: Option<String>) {
        if let Some(view) = self.view.lock().unwrap().as_mut() {
            view.outputs = outputs;
            view.default_output = default_output;
        }
    }
    /// The output picked from the submenu since the last call.
    pub fn take_output(&self) -> Option<String> {
        self.chosen.lock().unwrap().take()
    }
    pub fn actions(&self) -> u8 {
        self.take_actions().flags
    }
    /// Drain action flags and their matching activation tokens in one batch.
    pub fn take_actions(&self) -> Actions {
        self.actions.lock().unwrap().drain()
    }
    pub fn available(&self) -> Option<bool> {
        *self.availability.lock().unwrap()
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        *self.view.lock().unwrap() = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_and_show_tokens_stay_with_their_action_flags() {
        let mut pending = Actions::default();
        pending.record_token(MAP, Some("map-token".into()));
        pending.record_token(SHOW, Some("show-token".into()));

        assert_eq!(
            pending.drain(),
            Actions {
                flags: MAP | SHOW,
                map_token: Some("map-token".into()),
                show_token: Some("show-token".into()),
            }
        );
    }

    #[test]
    fn each_action_keeps_its_latest_token_including_none() {
        let mut pending = Actions::default();
        pending.record_token(MAP, Some("older-map".into()));
        pending.record_token(MAP, Some("latest-map".into()));
        pending.record_token(SHOW, Some("show-token".into()));
        pending.record_token(SHOW, None);

        assert_eq!(
            pending.drain(),
            Actions {
                flags: MAP | SHOW,
                map_token: Some("latest-map".into()),
                show_token: None,
            }
        );
    }

    #[test]
    fn a_drained_batch_is_not_returned_twice() {
        let mut pending = Actions::default();
        pending.record_token(MAP, Some("map-token".into()));
        assert_eq!(pending.drain().map_token.as_deref(), Some("map-token"));
        assert_eq!(pending.drain(), Actions::default());
    }
}
