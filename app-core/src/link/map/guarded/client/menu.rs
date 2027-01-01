//! The primary GPUI thread is the only writer of hidden-outputs. Preferences
//! never enter the audio command queue and never grant or consume route undo.
use super::*;
use crate::link::{FeedOwner, HiddenOutputs};

type Hidden = Arc<BTreeSet<String>>;
type Published = Arc<Mutex<Hidden>>;

// Version by allocation, even if a hide and show return to the same set.
// No lock is held across settings I/O, an audio write or socket delivery.
#[derive(Clone, Debug)]
pub(super) struct Ticket {
    latest: Published,
    shown: Hidden,
}

impl Ticket {
    pub(super) fn current(&self) -> bool {
        self.latest
            .lock()
            .is_ok_and(|now| Arc::ptr_eq(&now, &self.shown))
    }
}

pub(in crate::link) struct OutputOwner {
    latest: Published,
    rx: Mutex<mpsc::Receiver<Proposal>>,
}

pub(super) struct Menu {
    ticket: Ticket,
    tx: mpsc::SyncSender<Proposal>,
}

impl Menu {
    pub(super) fn pair(hidden: &BTreeSet<String>) -> (OutputOwner, Self) {
        let shown = Arc::new(hidden.clone());
        let latest = Arc::new(Mutex::new(shown.clone()));
        let (tx, rx) = mpsc::sync_channel(1);
        let owner = OutputOwner {
            latest: latest.clone(),
            rx: Mutex::new(rx),
        };
        (
            owner,
            Self {
                ticket: Ticket { latest, shown },
                tx,
            },
        )
    }

    pub(super) fn sync(&mut self, encoder: &mut Encoder) -> io::Result<()> {
        let current = self
            .ticket
            .latest
            .lock()
            .map_err(|_| io::Error::other("LinX output settings unavailable"))?
            .clone();
        if !Arc::ptr_eq(&current, &self.ticket.shown) {
            self.ticket.shown = current;
            encoder.set_hidden((*self.ticket.shown).clone());
        }
        Ok(())
    }

    pub(super) fn initial(&self) -> BTreeSet<String> {
        (*self.ticket.shown).clone()
    }

    pub(super) fn switch(&self, view: &LinkView, b: &[u8]) -> Result<Action, Rejection> {
        let name = view.output_choice(b)?;
        if !self.ticket.current() || self.ticket.shown.contains(name) {
            return Err(Rejection::ChangedOutput);
        }
        let destination = match b[4] {
            13 => Destination::Output(view.map.output(name)),
            14 => Destination::Studio,
            _ => return Err(Rejection::InvalidTarget),
        };
        let check = view.capture_map_action(
            usize::from(b[6]),
            crate::link::map::Selection::Everything,
            destination,
            true,
        )?;
        check.resolve_view(view)?;
        Ok(Action::Move(Box::new(check)))
    }

    pub(super) fn ticket(&self) -> Ticket {
        self.ticket.clone()
    }
}

pub(super) struct Choice {
    view: Arc<LinkView>,
    packet: [u8; 44],
    name: String,
    hide: bool,
}

impl Choice {
    fn matches(&self, v: &LinkView) -> bool {
        Arc::ptr_eq(&self.view.map.owner, &v.map.owner)
            && self.view.graph_epoch == v.graph_epoch
            && self.view.map.generation == v.map.generation
            && self.view.default_output == v.default_output
            && self.view.local_output == v.local_output
            && self.view.map.origin.selected(std::iter::empty())
                == v.map.origin.selected(std::iter::empty())
            && v.output_choice(&self.packet) == Ok(self.name.as_str())
    }

    pub(super) fn confirmed(&self, menu: &Menu, latest: &LinkView) -> bool {
        self.matches(latest)
            && menu.ticket.current()
            && menu.ticket.shown.contains(&self.name) == self.hide
    }
}

struct Proposal {
    id: u64,
    deadline: Instant,
    ticket: Ticket,
    choice: Arc<Choice>,
    port: Port,
}

impl OutputOwner {
    pub(in crate::link) fn publish(&self, hidden: &BTreeSet<String>) {
        if let Ok(mut latest) = self.latest.lock() {
            *latest = Arc::new(hidden.clone());
        }
    }

    pub(super) fn poll(
        &self,
        current: &mut BTreeSet<String>,
        view: impl FnOnce() -> Arc<LinkView>,
        save: impl FnOnce(&mut BTreeSet<String>, &str, bool) -> Result<(), String>,
    ) -> bool {
        let Some(p) = self.rx.lock().ok().and_then(|rx| rx.try_recv().ok()) else {
            return false;
        };
        let v = view();
        let choice = &p.choice;
        let status = if p.port.check_open().is_err()
            || !p.ticket.current()
            || *current != *p.ticket.shown
            || !choice.matches(&v)
        {
            Status::Rejected(Rejection::ChangedOutput)
        } else if Instant::now() >= p.deadline {
            Status::Rejected(Rejection::Expired)
        } else if current.contains(&choice.name) == choice.hide {
            Status::Unchanged
        } else if save(current, &choice.name, choice.hide).is_err() {
            Status::SaveFailed
        } else {
            self.publish(current);
            Status::Confirmed
        };
        // Publish the successful save before notifying the bridge. The
        // bridge must also send that menu before forwarding the receipt.
        p.port.respond(
            Receipt {
                id: p.id,
                status,
                undo: v.guarded_undo,
            },
            Some(v),
        );
        status == Status::Confirmed
    }
}

impl LinkWorker {
    /// Called on the same primary UI tick that updates the console and tray.
    pub fn poll_blood_outputs(&self, hidden: &mut BTreeSet<String>) -> bool {
        let Some((_, FeedOwner::Control { outputs, .. })) = &self.monitor else {
            return false;
        };
        outputs.poll(
            hidden,
            || self.view_arc(),
            |current, name, hide| HiddenOutputs::user().set_hidden(current, name, hide),
        )
    }
}

impl Client {
    pub(super) fn visibility(
        &mut self,
        b: &[u8],
        now: Instant,
        port: Port,
        rx: mpsc::Receiver<Delivery>,
    ) -> Option<[u8; 32]> {
        let (revision, current) = self.frames.back()?;
        let id = field(b, 8);
        let reject = |reason| Some(answer(id, *revision, Status::Rejected(reason), self.undo));
        let Some(menu) = &self.menu else {
            return reject(Rejection::Unavailable);
        };
        if field(b, 16) != *revision || !menu.ticket.current() {
            return reject(Rejection::StalePage);
        }
        let name = match current.output_choice(b) {
            Ok(name) => name.to_owned(),
            Err(e) => return reject(e),
        };
        let choice = Arc::new(Choice {
            view: current.clone(),
            packet: b.try_into().unwrap(),
            name,
            hide: matches!(b[4], 9 | 11),
        });
        let proposal = Proposal {
            id,
            deadline: now + TIMEOUT,
            ticket: menu.ticket(),
            choice: choice.clone(),
            port,
        };
        match menu.tx.try_send(proposal) {
            Ok(()) => {
                self.pending = Some(Waiting {
                    id,
                    undo: false,
                    desktop: None,
                    level: None,
                    visibility: Some(choice),
                    since: now,
                    rx,
                    delivery: None,
                });
                None
            }
            Err(mpsc::TrySendError::Full(_)) => {
                Some(answer(id, *revision, Status::Busy, self.undo))
            }
            Err(mpsc::TrySendError::Disconnected(_)) => reject(Rejection::Unavailable),
        }
    }
}

#[cfg(test)]
mod tests;
