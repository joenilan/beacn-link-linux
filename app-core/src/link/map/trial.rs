//! Opt-in Sound Map control trial. Only the synthetic worker executes a
//! request. This module has no graph writer, settings store or LinkService.
use super::{
    Destination, DropCheck, LinkCommand, LinkView, LinkWorker, Phase, Rejection, Selection,
};
use crate::link::{LinkApp, Target};
use std::{
    collections::BTreeMap,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use Rejection::*;

mod levels;
mod wire;
pub use wire::Trial;

const DEADLINE: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    pin: Option<Target>,
    remembered: Option<u8>,
    channel: u8,
}

impl From<&LinkApp> for Route {
    fn from(app: &LinkApp) -> Self {
        Self {
            pin: app.pinned.clone(),
            remembered: app.remembered,
            channel: app.channel,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Routes {
    apps: BTreeMap<u32, Route>,
    default: Option<String>,
    local: bool,
}

impl Routes {
    fn read(v: &LinkView, check: &DropCheck) -> Result<Self, Rejection> {
        if v.phase != Phase::Running {
            return Err(Unavailable);
        }
        if !Arc::ptr_eq(&v.map.owner, &check.owner)
            || v.graph_epoch != check.epoch
            || v.map.epoch != check.epoch
            || v.map.generation != check.generation
        {
            return Err(StaleGraph);
        }
        let mut apps = BTreeMap::new();
        for app in &v.apps {
            let id = v.map.row(&app.key);
            if check.rows.contains(&id) && apps.insert(id, Route::from(app)).is_some() {
                return Err(ChangedApps);
            }
        }
        if apps.len() != check.rows.len() || (check.everything && apps.len() != v.apps.len()) {
            return Err(ChangedApps);
        }
        Ok(Self {
            apps,
            default: v.default_output.clone(),
            local: v.local_output,
        })
    }

    // A local output used on either side of the move must still be the same
    // instance, including the old default or pin needed for restoration.
    fn outputs(&self, v: &LinkView) -> Result<BTreeMap<String, u32>, Rejection> {
        let mut found = BTreeMap::new();
        let pins = self.apps.values().filter_map(|route| match &route.pin {
            Some(Target::Device(name)) => Some(name),
            _ => None,
        });
        for name in self.default.iter().chain(pins) {
            let id = v.map.output(name);
            if id == 0
                && !v
                    .outputs
                    .iter()
                    .any(|o| o.object.is_none() && o.name == *name)
            {
                return Err(ChangedOutput);
            }
            found.insert(name.clone(), id);
        }
        Ok(found)
    }
}

#[derive(Clone, Debug)]
struct Move {
    check: DropCheck,
    before: Routes,
    after: Routes,
    outputs: BTreeMap<String, u32>,
}

impl Move {
    fn capture(view: &LinkView, check: DropCheck) -> Result<Self, Rejection> {
        let before = Routes::read(view, &check)?;
        let mut after = before.clone();
        let device = match check.destination {
            Destination::Output(id) => Some(
                view.map
                    .outputs
                    .iter()
                    .find(|(_, o)| o.id == id)
                    .map(|(name, _)| name.clone())
                    .ok_or(InvalidTarget)?,
            ),
            _ => None,
        };
        if check.everything && check.destination != Destination::Unlink {
            let studio = || {
                view.outputs
                    .iter()
                    .find(|o| o.object.is_none())
                    .map(|o| o.name.clone())
            };
            after.default = Some(device.clone().or_else(studio).ok_or(InvalidTarget)?);
            after.local = device.is_some();
        }
        for app in &view.apps {
            let Some(route) = after.apps.get_mut(&view.map.row(&app.key)) else {
                continue;
            };
            // A selected app already on the destination stays untouched.
            // In particular, following the local default is not a device pin.
            if !check.everything {
                let displayed = crate::link::monitor::placement(view, app);
                let target = match check.destination {
                    Destination::Output(_) => (0, device.as_deref()),
                    Destination::Link(n) => (n, None),
                    Destination::Studio => (route.remembered.unwrap_or(1), None),
                    Destination::Unlink => (0, None),
                };
                if displayed == target {
                    continue;
                }
            }
            route.pin = None;
            match check.destination {
                Destination::Unlink => {
                    route.remembered = None;
                    route.channel = 0;
                }
                Destination::Output(_) => {
                    if !check.everything {
                        route.pin = device.clone().map(Target::Device);
                    }
                    route.channel = 0;
                }
                Destination::Studio if check.everything => {
                    // Changing the desktop default does not assign previously
                    // unassigned apps. They continue to follow that default.
                    route.channel = route.remembered.unwrap_or(0);
                }
                Destination::Link(_) | Destination::Studio => {
                    let channel = match check.destination {
                        Destination::Link(n) => n,
                        _ => route.remembered.unwrap_or(1),
                    };
                    route.channel = channel;
                    route.remembered = Some(channel);
                    if after.local {
                        route.pin = Some(Target::Channel(channel));
                    }
                }
            }
        }
        let mut outputs = before.outputs(view)?;
        outputs.extend(after.outputs(view)?);
        Ok(Self {
            check,
            before,
            after,
            outputs,
        })
    }

    fn validate(&self, view: &LinkView, undo: bool) -> Result<(), Rejection> {
        if !undo {
            self.check.resolve_view(view)?;
        }
        // Moving to a device can repaginate the map. Undo uses the exact
        // affected identities and after-state, not the old visual positions.
        let expected = if undo { &self.after } else { &self.before };
        if &Routes::read(view, &self.check)? != expected {
            return Err(ChangedPlacement);
        }
        self.validate_outputs(view)?;
        let restoring_studio = self.after.local && !self.before.local
            || self.before.apps.values().any(|route| route.channel != 0);
        if undo && restoring_studio && !(view.studio && view.audio_ready) {
            return Err(Unavailable);
        }
        Ok(())
    }

    fn validate_outputs(&self, view: &LinkView) -> Result<(), Rejection> {
        let mut outputs = self.before.outputs(view)?;
        outputs.extend(self.after.outputs(view)?);
        if outputs != self.outputs {
            return Err(ChangedOutput);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum Action {
    Adjust(levels::Adjustment),
    Drop(Move),
    Undo(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Confirmed,
    Unchanged,
    Rejected(Rejection),
    Incomplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub id: u64,
    pub outcome: Outcome,
    pub undo: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Request {
    id: u64,
    expires: Instant,
    action: Action,
    reply: mpsc::SyncSender<Receipt>,
}

impl Request {
    pub(in crate::link) fn respond(&self, receipt: Receipt) {
        let _ = self.reply.try_send(receipt);
    }

    pub(in crate::link) fn deny(&self) {
        self.respond(Receipt {
            id: self.id,
            outcome: Outcome::Rejected(Unavailable),
            undo: None,
        });
    }
}

#[derive(Default)]
pub(in crate::link) struct Session {
    last: u64,
    undo: Option<(u64, Move)>,
    // Fixture output levels belong to a device instance, never a page slot.
    local_levels: BTreeMap<u32, (Option<f32>, bool)>,
}

impl Session {
    pub(in crate::link) fn execute(
        &mut self,
        request: &Request,
        view: &mut LinkView,
        now: Instant,
    ) -> Receipt {
        self.run(request, view, now, apply_fixture)
    }

    fn run(
        &mut self,
        request: &Request,
        view: &mut LinkView,
        now: Instant,
        apply: impl FnOnce(&mut LinkView, &Routes),
    ) -> Receipt {
        let id = request.id;
        let mut receipt = Receipt {
            id,
            outcome: Outcome::Rejected(InvalidRequest),
            undo: self.undo.as_ref().map(|u| u.0),
        };
        if id <= self.last {
            return receipt;
        }
        self.last = id;
        if now >= request.expires {
            receipt.outcome = Outcome::Rejected(Expired);
            return receipt;
        }
        let (plan, undo) = match &request.action {
            Action::Adjust(edit) => {
                receipt.outcome = edit.apply(view).unwrap_or_else(Outcome::Rejected);
                return receipt;
            }
            Action::Drop(plan) => (plan, false),
            Action::Undo(original) => match &self.undo {
                Some((key, plan)) if key == original => (plan, true),
                _ => {
                    receipt.outcome = Outcome::Rejected(NothingToUndo);
                    return receipt;
                }
            },
        };
        if let Err(reason) = plan.validate(view, undo) {
            receipt.outcome = Outcome::Rejected(reason);
            if undo {
                self.undo = None;
                receipt.undo = None;
            }
            return receipt;
        }
        if plan.before == plan.after {
            receipt.outcome = Outcome::Unchanged;
            return receipt;
        }
        let wanted = if undo { &plan.before } else { &plan.after };
        let old_output = levels::local_token(view);
        let old_level = (view.output_volume, view.output_mute);
        apply(view, wanted);
        let new_output = levels::local_token(view);
        if new_output != old_output {
            if let Some(id) = old_output {
                self.local_levels.insert(id, old_level);
            }
            // A newly selected synthetic device starts at half amplitude.
            (view.output_volume, view.output_mute) = match new_output {
                Some(id) => self
                    .local_levels
                    .get(&id)
                    .copied()
                    .unwrap_or((Some(0.5), false)),
                None => (None, false),
            };
        }
        // Never infer completion from successful enqueue or the number of
        // writes. Re-read the entire affected set, even on a partial restore.
        let observed = Routes::read(view, &plan.check);
        let complete = observed.as_ref() == Ok(wanted) && plan.validate_outputs(view).is_ok();
        receipt.outcome = if complete {
            Outcome::Confirmed
        } else {
            Outcome::Incomplete
        };
        self.undo = (complete && !undo).then(|| (id, plan.clone()));
        receipt.undo = self.undo.as_ref().map(|u| u.0);
        receipt
    }
}

// Only in-memory test data. A hardware backend must independently observe
// stream targets and the effective default before acknowledging a request.
fn apply_fixture(view: &mut LinkView, wanted: &Routes) {
    view.default_output.clone_from(&wanted.default);
    view.local_output = wanted.local;
    for app in &mut view.apps {
        if let Some(route) = wanted.apps.get(&view.map.row(&app.key)) {
            app.pinned.clone_from(&route.pin);
            app.remembered = route.remembered;
            app.channel = route.channel;
        }
    }
}

#[cfg(test)]
mod tests;
