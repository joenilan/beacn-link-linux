//! Explicit Pause/Connect proposals from the opt-in desktop. They use the
//! same bounded queue as all guarded actions. The worker rechecks the
//! original session immediately before dispatching its normal command.
use super::*;
use crate::link::Phase;

#[derive(Debug, Clone)]
pub(in crate::link::map::guarded) struct Change {
    owner: Arc<()>,
    epoch: u64,
    from: Phase,
}

impl Change {
    pub(super) fn capture(view: &LinkView, packet: &[u8]) -> Result<Self, Rejection> {
        if packet[5..8] != [0; 3] || packet[24..] != [0; 20] {
            return Err(Rejection::InvalidRequest);
        }
        match (packet[4], view.phase) {
            (21, Phase::Running) | (22, Phase::Paused | Phase::Retrying) => {}
            _ => return Err(Rejection::StalePage),
        }
        Ok(Self {
            owner: view.map.owner.clone(),
            epoch: view.graph_epoch,
            from: view.phase,
        })
    }

    fn command(&self, view: &LinkView) -> Result<LinkCommand, Rejection> {
        if !Arc::ptr_eq(&self.owner, &view.map.owner)
            || self.epoch != view.graph_epoch
            || self.from != view.phase
        {
            return Err(Rejection::StaleGraph);
        }
        Ok(if self.from == Phase::Running {
            LinkCommand::Pause
        } else {
            LinkCommand::Connect
        })
    }

    pub(super) fn confirmed(&self, published: &LinkView, latest: &LinkView) -> bool {
        let paused = self.from == Phase::Running;
        let expected = if paused {
            Phase::Paused
        } else {
            Phase::Running
        };
        published.phase == expected
            && latest.phase == expected
            && Arc::ptr_eq(&self.owner, &published.map.owner)
            && Arc::ptr_eq(&self.owner, &latest.map.owner)
            && published.graph_epoch == latest.graph_epoch
            && if paused {
                published.graph_epoch == self.epoch
            } else {
                self.epoch.checked_add(1) == Some(published.graph_epoch)
            }
    }
}

impl Request {
    pub(in crate::link) fn is_desktop(&self) -> bool {
        matches!(self.action, Action::Desktop(_))
    }

    pub(in crate::link) fn desktop_published(&self, view: Option<&Arc<LinkView>>) {
        let ok = matches!(&self.action, Action::Desktop(change)
            if view.is_some_and(|v| change.confirmed(v, v)));
        self.respond(
            if ok {
                Status::Confirmed
            } else {
                Status::Incomplete
            },
            None,
            view,
        );
    }
}

impl Session {
    pub(in crate::link) fn desktop_command(
        &mut self,
        request: &Request,
        view: &LinkView,
    ) -> Option<LinkCommand> {
        let Action::Desktop(change) = &request.action else {
            return None;
        };
        if !self.admit(request) {
            return None;
        }
        match change.command(view) {
            Ok(command) => Some(command),
            Err(reason) => {
                request.reply(Status::Rejected(reason), None);
                None
            }
        }
    }
}
