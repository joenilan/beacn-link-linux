//! Shared mixer packet decoding and identity/readback rules.
use super::{LinkView, Rejection};
use std::sync::Arc;

use Rejection::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Subject {
    Send(u8),
    Local(String),
    App(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Reading {
    subject: Subject,
    volume: Option<f32>,
    mute: bool,
}

#[derive(Clone, Copy, Debug)]
struct Control {
    tag: u8,
    page: usize,
    token: u32,
}

impl Control {
    fn read(self, view: &LinkView) -> Result<Reading, Rejection> {
        let page = view.map_page(self.page)?;
        let token = self.token;
        match self.tag {
            15 | 16 => {
                if self.page != 0 || !(1..=4).contains(&token) || view.local_output {
                    return Err(InvalidTarget);
                }
                let level = view.levels[token as usize - 1];
                if !view.studio
                    || !view.audio_ready
                    || !level.known
                    || !level.volume.is_finite()
                    || level.volume < 0.
                {
                    return Err(Unavailable);
                }
                Ok(Reading {
                    subject: Subject::Send(token as u8),
                    volume: Some(level.volume),
                    mute: level.mute,
                })
            }
            17 | 18 => {
                if local_token(view) != Some(token) || !page.outputs.contains(&token) {
                    return Err(ChangedOutput);
                }
                let name = view.default_output.as_ref().ok_or(ChangedOutput)?;
                let mut matches = view.outputs.iter().filter(|o| o.name == *name);
                if matches.next().and_then(|o| o.object).is_none() || matches.next().is_some() {
                    return Err(ChangedOutput);
                }
                if !view.output_volume.is_some_and(|v| v.is_finite() && v >= 0.) {
                    return Err(Unavailable);
                }
                Ok(Reading {
                    subject: Subject::Local(name.clone()),
                    volume: view.output_volume,
                    mute: view.output_mute,
                })
            }
            19 | 20 => {
                if !page.rows.contains(&token) {
                    return Err(ChangedApps);
                }
                let mut matches = view.apps.iter().filter(|a| view.map.row(&a.key) == token);
                let app = matches.next().ok_or(ChangedApps)?;
                if matches.next().is_some() || app.streams == 0 {
                    return Err(ChangedApps);
                }
                if self.tag == 19 && app.volume.is_none() {
                    return Err(Unavailable);
                }
                Ok(Reading {
                    subject: Subject::App(app.key.clone()),
                    volume: app.volume.map(|v| f32::from(v) / 1000.),
                    mute: app.mute,
                })
            }
            _ => Err(InvalidRequest),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Adjustment {
    owner: Arc<()>,
    epoch: u64,
    generation: u64,
    control: Control,
    before: Reading,
    requested_volume: Option<f32>,
    requested_mute: Option<bool>,
}

impl Adjustment {
    pub(super) fn capture(view: &LinkView, packet: &[u8]) -> Result<Self, Rejection> {
        if packet.len() != 44 {
            return Err(InvalidRequest);
        }
        let control = Control {
            tag: packet[4],
            page: usize::from(packet[6]),
            token: u32::from_le_bytes(packet[24..28].try_into().unwrap()),
        };
        if control.token == 0 || packet[7] != 0 || packet[28..].iter().any(|&v| v != 0) {
            return Err(InvalidRequest);
        }
        let value = packet[5];
        let (requested_volume, requested_mute) = match control.tag {
            // The encoded step is dB + 60. Step zero is the silent stop.
            15 | 17 if value <= 60 => (
                Some(if value == 0 {
                    0.
                } else {
                    10f32.powf((f32::from(value) - 60.) / 20.)
                }),
                None,
            ),
            19 if value <= 100 => (Some(f32::from(value) / 100.), None),
            16 | 18 | 20 if value <= 1 => (None, Some(value == 1)),
            _ => return Err(InvalidRequest),
        };
        // Reject malformed values independently of the current readback.
        let before = control.read(view)?;
        Ok(Self {
            owner: view.map.owner.clone(),
            epoch: view.graph_epoch,
            generation: view.map.generation,
            control,
            before,
            requested_volume,
            requested_mute,
        })
    }

    fn identity_matches(&self, view: &LinkView) -> bool {
        Arc::ptr_eq(&self.owner, &view.map.owner)
            && self.epoch == view.graph_epoch
            && self.epoch == view.map.epoch
            && self.generation == view.map.generation
    }

    pub(super) fn validate(&self, view: &LinkView) -> Result<(), Rejection> {
        if !self.identity_matches(view) {
            return Err(StaleGraph);
        }
        if self.control.read(view)? != self.before {
            return Err(ChangedPlacement);
        }
        Ok(())
    }

    pub(super) fn subject(&self) -> &Subject {
        &self.before.subject
    }

    /// Returns one requested property, preserving an explicit same-value edit.
    pub(super) fn requested(&self) -> (Option<f32>, Option<bool>) {
        (self.requested_volume, self.requested_mute)
    }

    #[cfg(feature = "perf-harness")]
    pub(super) fn unchanged(&self) -> bool {
        self.requested_volume
            .is_some_and(|volume| self.before.volume == Some(volume))
            || self
                .requested_mute
                .is_some_and(|mute| self.before.mute == mute)
    }

    pub(super) fn matches(&self, view: &LinkView) -> bool {
        if !self.identity_matches(view) {
            return false;
        }
        let Ok(after) = self.control.read(view) else {
            return false;
        };
        if after.subject != self.before.subject {
            return false;
        }
        match self.requested() {
            (Some(v), None) => {
                after.mute == self.before.mute
                    && after.volume.is_some_and(|actual| {
                        // PipeWire reports the amplitude to six decimal places.
                        if v == 0. {
                            actual == 0.
                        } else {
                            (v - actual).abs() <= 0.000001
                        }
                    })
            }
            (None, Some(m)) => after.mute == m && after.volume == self.before.volume,
            _ => false,
        }
    }
}

pub(super) fn local_token(view: &LinkView) -> Option<u32> {
    if !view.local_output {
        return None;
    }
    let name = view.default_output.as_deref()?;
    let token = view.map.output(name);
    (token != 0).then_some(token)
}
