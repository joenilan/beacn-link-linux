//! Opt-in worker path only. The monitor and synthetic trial have no sender
//! for these commands. A receipt follows graph observation and publication.
use super::{Destination, DropCheck, LinkCommand, LinkService, LinkView, LinkWorker, Rejection};
use crate::link::Target;
use beacn_link_protocol::{
    link_bus::{RoutingSnapshot, SinkId},
    link_engine::guarded::{Change, Destination as Goal, Failure, Origin},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

#[cfg(feature = "blood-control")]
mod client;
#[cfg(all(feature = "blood-control", feature = "perf-harness"))]
pub use client::probe;
#[cfg(feature = "blood-control")]
pub(in crate::link) use client::{OutputOwner, Shortcut};
#[cfg(feature = "blood-control")]
mod mix;

const TIMEOUT: Duration = Duration::from_millis(750);
const SAMPLE: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Placement {
    local: bool,
    default: Option<String>,
    origin: Origin,
    apps: BTreeMap<u32, (u8, Option<u8>, Option<Target>)>,
}

impl Placement {
    pub(super) fn capture(v: &LinkView, rows: &BTreeSet<u32>) -> Self {
        let apps = v
            .apps
            .iter()
            .filter_map(|app| {
                let row = v.map.row(&app.key);
                rows.contains(&row)
                    .then(|| (row, (app.channel, app.remembered, app.pinned.clone())))
            })
            .collect();
        Self {
            local: v.local_output,
            default: v.default_output.clone(),
            origin: Self::selected(v, rows, &v.map.origin),
            apps,
        }
    }

    fn selected(v: &LinkView, rows: &BTreeSet<u32>, origin: &Origin) -> Origin {
        origin.selected(
            v.map
                .apps
                .values()
                .filter(|app| rows.contains(&app.id))
                .flat_map(|app| app.streams.iter().copied()),
        )
    }
}

impl DropCheck {
    pub(super) fn intent(
        &self,
        v: &LinkView,
        s: &RoutingSnapshot,
    ) -> Result<(BTreeSet<String>, Goal), Rejection> {
        self.resolve(v, s.graph())?;
        if Placement::capture(v, &self.rows) != self.placement
            || Placement::selected(v, &self.rows, &Origin::capture(s)) != self.placement.origin
        {
            return Err(Rejection::ChangedPlacement);
        }
        let default = s.effective_default().ok_or(Rejection::Unavailable)?;
        if v.local_output {
            let name = v
                .default_output
                .as_deref()
                .ok_or(Rejection::ChangedOutput)?;
            let output = v.map.outputs.get(name).ok_or(Rejection::ChangedOutput)?;
            if output.object != (default.node, default.serial) {
                return Err(Rejection::ChangedOutput);
            }
        } else if s.channel(1) != Some(default) {
            return Err(Rejection::ChangedOutput);
        }
        let goal = match self.destination {
            Destination::Unlink => Goal::Unlink,
            Destination::Studio => Goal::Studio,
            Destination::Link(n) => Goal::Link(n),
            Destination::Output(id) => {
                let output = v
                    .map
                    .outputs
                    .values()
                    .find(|o| o.id == id)
                    .ok_or(Rejection::ChangedOutput)?;
                Goal::Device(SinkId {
                    node: output.object.0,
                    serial: output.object.1,
                })
            }
        };
        let keys = v
            .apps
            .iter()
            .filter(|app| self.rows.contains(&v.map.row(&app.key)))
            .map(|app| app.key.clone())
            .collect();
        Ok((keys, goal))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Confirmed,
    Unchanged,
    Busy,
    Rejected(Rejection),
    Incomplete,
    SaveFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receipt {
    pub id: u64,
    pub status: Status,
    pub undo: Option<u64>,
}

#[derive(Debug, Clone)]
enum Action {
    Move(Box<DropCheck>),
    Undo(u64),
    #[cfg(feature = "blood-control")]
    Level(Arc<mix::Edit>),
    #[cfg(feature = "blood-control")]
    Desktop(client::desktop::Change),
}

#[derive(Debug, Clone)]
enum Reply {
    Direct(mpsc::SyncSender<Receipt>),
    #[cfg(feature = "blood-control")]
    Client(client::Port),
}

#[derive(Debug, Clone)]
pub struct Request {
    action: Action,
    id: u64,
    deadline: Instant,
    reply: Reply,
}

impl Request {
    fn is_level(&self) -> bool {
        #[cfg(feature = "blood-control")]
        if matches!(self.action, Action::Level(_)) {
            return true;
        }
        false
    }

    pub(in crate::link) fn reply(&self, status: Status, undo: Option<u64>) {
        self.respond(status, undo, None);
    }

    fn respond(&self, status: Status, undo: Option<u64>, _published: Option<&Arc<LinkView>>) {
        let receipt = Receipt {
            id: self.id,
            status,
            undo,
        };
        match &self.reply {
            Reply::Direct(tx) => {
                let _ = tx.try_send(receipt);
            }
            #[cfg(feature = "blood-control")]
            Reply::Client(port) => port.respond(receipt, _published.cloned()),
        }
    }

    fn check_open(&self) -> Result<(), Rejection> {
        match &self.reply {
            Reply::Direct(_) => Ok(()),
            #[cfg(feature = "blood-control")]
            Reply::Client(port) => port.check_open(),
        }
    }
}

impl LinkWorker {
    fn guarded_request(&self, id: u64, action: Action) -> Result<mpsc::Receiver<Receipt>, String> {
        let (reply, result) = mpsc::sync_channel(1);
        self.send(LinkCommand::GuardedMap(Request {
            action,
            id,
            deadline: Instant::now() + TIMEOUT,
            reply: Reply::Direct(reply),
        }))?;
        Ok(result)
    }

    pub fn request_map_move(
        &self,
        id: u64,
        check: DropCheck,
    ) -> Result<mpsc::Receiver<Receipt>, String> {
        self.guarded_request(id, Action::Move(Box::new(check)))
    }

    pub fn request_map_undo(
        &self,
        id: u64,
        original: u64,
    ) -> Result<mpsc::Receiver<Receipt>, String> {
        self.guarded_request(id, Action::Undo(original))
    }
}

struct Pending {
    request: Request,
    change: Work,
}

enum Work {
    Route(Change),
    #[cfg(feature = "blood-control")]
    Level(beacn_link_protocol::link_engine::guarded::LevelChange),
}

impl Work {
    fn reconcile(&self, service: &mut LinkService) {
        match self {
            Self::Route(change) => service.reconcile_incomplete(change),
            #[cfg(feature = "blood-control")]
            Self::Level(_) => service.refresh_levels(),
        }
    }
}

#[derive(Default)]
pub(in crate::link) struct Session {
    last: u64,
    // Direct callers and each console lifetime number requests independently.
    #[cfg(feature = "blood-control")]
    client: Option<(std::sync::Weak<()>, u64)>,
    pending: Option<Pending>,
    undo: Option<(u64, Change)>,
    completed: Option<(Request, Status)>,
}

fn failure(error: Failure) -> Status {
    match error {
        Failure::Unchanged => Status::Unchanged,
        Failure::Unavailable => Status::Rejected(Rejection::Unavailable),
        Failure::Stale => Status::Rejected(Rejection::ChangedPlacement),
        Failure::Expired => Status::Rejected(Rejection::Expired),
        Failure::Incomplete => Status::Incomplete,
    }
}

impl Session {
    pub(in crate::link) fn refresh_undo(&mut self, service: &LinkService) {
        if self
            .undo
            .as_ref()
            .is_some_and(|(_, change)| !change.can_offer_undo(service))
        {
            self.undo = None;
        }
    }

    pub(in crate::link) fn undo_id(&self) -> Option<u64> {
        self.undo.as_ref().map(|(id, _)| *id)
    }

    fn admit(&mut self, req: &Request) -> bool {
        if let Err(reason) = req.check_open() {
            let undo = if reason == Rejection::ChangedOutput {
                self.undo_id()
            } else {
                None
            };
            req.reply(Status::Rejected(reason), undo);
            return false;
        }
        let last = &mut self.last;
        #[cfg(feature = "blood-control")]
        let last = if let Reply::Client(port) = &req.reply {
            // Reopening from the tray creates a fresh pair. Wait for any
            // older write to settle, then retire its undo and sequence.
            if !self
                .client
                .as_ref()
                .is_some_and(|(owner, _)| owner.ptr_eq(&port.lifetime))
            {
                if self.pending.is_some()
                    || self.completed.is_some()
                    || self
                        .client
                        .as_ref()
                        .is_some_and(|(owner, _)| owner.upgrade().is_some())
                {
                    req.reply(Status::Busy, None);
                    return false;
                }
                self.undo = None;
                self.client = Some((port.lifetime.clone(), 0));
            }
            &mut self.client.as_mut().unwrap().1
        } else {
            last
        };
        if req.id <= *last {
            req.reply(Status::Rejected(Rejection::InvalidRequest), self.undo_id());
            return false;
        }
        *last = req.id;
        if self.pending.is_some() {
            req.reply(Status::Busy, None);
            return false;
        }
        if Instant::now() >= req.deadline {
            req.reply(Status::Rejected(Rejection::Expired), self.undo_id());
            return false;
        }
        true
    }

    pub(in crate::link) fn start(
        &mut self,
        req: Request,
        v: &LinkView,
        service: Option<&mut LinkService>,
    ) {
        if !self.admit(&req) {
            return;
        }
        let begin = || {
            let service = service.ok_or(Status::Rejected(Rejection::Unavailable))?;
            let snapshot = service
                .routing_snapshot()
                .map_err(|_| Status::Rejected(Rejection::Unavailable))?;
            if Instant::now() >= req.deadline {
                return Err(Status::Rejected(Rejection::Expired));
            }
            req.check_open().map_err(Status::Rejected)?;
            match &req.action {
                #[cfg(feature = "blood-control")]
                Action::Desktop(_) => Err(Status::Rejected(Rejection::InvalidRequest)),
                #[cfg(feature = "blood-control")]
                Action::Level(edit) => {
                    let (target, property) = edit.intent(v).map_err(Status::Rejected)?;
                    req.check_open().map_err(Status::Rejected)?;
                    service
                        .begin_level_change(&snapshot, target, property, req.deadline)
                        .map(Work::Level)
                        .map_err(failure)
                }
                Action::Move(check) => {
                    let (keys, goal) = check.intent(v, &snapshot).map_err(Status::Rejected)?;
                    req.check_open().map_err(Status::Rejected)?;
                    #[cfg(feature = "blood-control")]
                    if check.output_menu {
                        return service
                            .begin_output_switch(&snapshot, keys, goal, req.deadline)
                            .map(Work::Route)
                            .map_err(failure);
                    }
                    service
                        .begin_map_move(&snapshot, keys, check.everything, goal, req.deadline)
                        .map(Work::Route)
                        .map_err(failure)
                }
                Action::Undo(id) => {
                    if Some(*id) != self.undo_id() {
                        return Err(Status::Rejected(Rejection::NothingToUndo));
                    }
                    let (_, old) = self
                        .undo
                        .take()
                        .ok_or(Status::Rejected(Rejection::NothingToUndo))?;
                    service
                        .begin_map_undo(old, &snapshot, req.deadline)
                        .map(Work::Route)
                        .map_err(failure)
                }
            }
        };
        match begin() {
            Err(status @ (Status::Unchanged | Status::Incomplete)) if req.is_level() => {
                self.completed = Some((req, status));
            }
            Err(Status::Incomplete) => {
                self.undo = None;
                self.completed = Some((req, Status::Incomplete));
            }
            Err(status) => req.reply(status, self.undo_id()),
            Ok(change) => {
                if !req.is_level() {
                    self.undo = None;
                }
                self.pending = Some(Pending {
                    request: req,
                    change,
                });
            }
        }
    }

    pub(in crate::link) fn delay(&self, ordinary: Duration) -> Duration {
        match &self.pending {
            Some(p) => SAMPLE.min(p.request.deadline.saturating_duration_since(Instant::now())),
            None => ordinary,
        }
    }

    pub(in crate::link) fn interrupt(&mut self, service: Option<&mut LinkService>) {
        self.undo = None;
        if let Some(p) = self.pending.take() {
            if let Some(service) = service {
                p.change.reconcile(service);
            }
            p.request.reply(Status::Incomplete, None);
        }
    }

    // A concurrent GPUI fader wins. A mixer edit never consumes route undo.
    #[cfg(feature = "blood-control")]
    pub(in crate::link) fn interrupt_level(&mut self, service: Option<&mut LinkService>) {
        if self.pending.as_ref().is_some_and(|p| p.request.is_level()) {
            if let Some(p) = self.pending.take() {
                if let Some(service) = service {
                    p.change.reconcile(service);
                }
                p.request.reply(Status::Incomplete, self.undo_id());
            }
        }
    }

    // While a group is settling, do not run the maintenance pass that would
    // learn a half-applied desktop move as the new remembered policy.
    pub(in crate::link) fn waiting(&mut self, service: Option<&mut LinkService>) -> bool {
        let Some(p) = self.pending.as_ref() else {
            return false;
        };
        let Some(service) = service else {
            self.interrupt(None);
            return false;
        };
        let result = if Instant::now() >= p.request.deadline {
            Err(Failure::Incomplete)
        } else {
            service
                .routing_snapshot()
                .map_err(|_| Failure::Unavailable)
                .and_then(|s| {
                    if Instant::now() >= p.request.deadline {
                        Err(Failure::Incomplete)
                    } else {
                        match &p.change {
                            Work::Route(change) => service.finish_map_change(change, s),
                            #[cfg(feature = "blood-control")]
                            Work::Level(change) => service.finish_level_change(change, s),
                        }
                    }
                })
        };
        if result == Ok(false) {
            return true;
        }
        let Some(p) = self.pending.take() else {
            return false;
        };
        let status = if result == Ok(true) {
            if let (Action::Move(_), Work::Route(change)) = (&p.request.action, p.change) {
                self.undo = Some((p.request.id, change));
            }
            Status::Confirmed
        } else {
            p.change.reconcile(service);
            Status::Incomplete
        };
        self.completed = Some((p.request, status));
        false
    }

    pub(in crate::link) fn publishing(&self) -> bool {
        self.completed.is_some()
    }

    pub(in crate::link) fn confirming(&self) -> bool {
        matches!(&self.completed, Some((req, Status::Confirmed)) if !req.is_level())
    }

    pub(in crate::link) fn published(&mut self, saved: bool, view: Option<&Arc<LinkView>>) {
        if let Some((req, status)) = self.completed.take() {
            if req.is_level() {
                req.respond(
                    if view.is_some() {
                        status
                    } else {
                        Status::Incomplete
                    },
                    self.undo_id(),
                    view,
                );
            } else if status == Status::Incomplete || view.is_none() {
                self.undo = None;
                req.reply(Status::Incomplete, None);
            } else if !saved {
                self.undo = None;
                req.reply(Status::SaveFailed, None);
            } else {
                req.respond(status, self.undo_id(), view);
            }
        }
    }

    pub(in crate::link) fn disconnected(&mut self) {
        self.interrupt(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(id: u64, deadline: Instant) -> (Request, mpsc::Receiver<Receipt>) {
        let (reply, result) = mpsc::sync_channel(1);
        (
            Request {
                action: Action::Undo(1),
                id,
                deadline,
                reply: Reply::Direct(reply),
            },
            result,
        )
    }

    #[test]
    fn expired_and_replayed_ids_are_refused_even_without_a_service() {
        let mut session = Session::default();
        let v = LinkView::default();
        for (id, deadline, reason) in [
            (0, Instant::now(), Rejection::InvalidRequest),
            (2, Instant::now(), Rejection::Expired),
            (2, Instant::now() + TIMEOUT, Rejection::InvalidRequest),
            (1, Instant::now() + TIMEOUT, Rejection::InvalidRequest),
            (3, Instant::now() + TIMEOUT, Rejection::Unavailable),
        ] {
            let (req, reply) = request(id, deadline);
            session.start(req, &v, None);
            assert_eq!(
                reply.try_recv().unwrap(),
                Receipt {
                    id,
                    status: Status::Rejected(reason),
                    undo: None
                }
            );
            assert!(!session.publishing());
        }
    }

    #[test]
    fn a_move_receipt_waits_for_publication_and_reports_save_failure() {
        for (result, saved, published, expected) in [
            (Status::Confirmed, true, true, Status::Confirmed),
            (Status::Confirmed, false, true, Status::SaveFailed),
            (Status::Confirmed, true, false, Status::Incomplete),
            (Status::Incomplete, true, true, Status::Incomplete),
            (Status::Incomplete, false, true, Status::Incomplete),
        ] {
            let (req, reply) = request(9, Instant::now() + TIMEOUT);
            let mut session = Session {
                completed: Some((req, result)),
                ..Default::default()
            };
            assert!(session.publishing());
            assert_eq!(reply.try_recv(), Err(mpsc::TryRecvError::Empty));
            let view = Arc::new(LinkView::default());
            session.published(saved, published.then_some(&view));
            assert_eq!(
                reply.try_recv().unwrap(),
                Receipt {
                    id: 9,
                    status: expected,
                    undo: None
                }
            );
            assert!(!session.publishing());
        }
    }
}
