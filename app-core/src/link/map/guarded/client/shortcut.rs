//! One primary arbitrates every desktop map toggle. The guarded child
//! reports its surface lifetime separately from audio commands and receipts.
use super::*;
use crate::link::{FeedOwner, Phase};

pub(super) mod activation;

const READY: u8 = 0;
const BUTTON: u8 = 1;
const ACTIVE: u8 = 2;
const CLOSED: u8 = 3;
const FAILED: u8 = 4;

#[derive(Default)]
pub(super) enum Peer {
    #[default]
    Starting,
    Ready,
    // Failed layer setup retires Blood as a target for this connection.
    // The console can still ask the primary to show the native map.
    Native,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) peer: Peer,
    surface: bool,
    pub(super) parity: u8,
    pending: bool,
    again: bool,
    pub(super) button: bool,
    pub(super) turn: u64,
    wait_for_host: bool,
    pub(super) activation: activation::Activation,
    fallback: Option<activation::Ticket>,
}

impl State {
    pub(super) fn active(&self) -> bool {
        self.surface || self.pending
    }

    pub(super) fn route(&mut self, token: &mut Option<String>, running: bool, now: Instant) -> bool {
        if self.wait_for_host && !self.activation.ready() {
            return false;
        }
        let fresh = !self.active();
        let native = token
            .as_ref()
            .is_some_and(|t| !self.activation.ready() || !activation::valid(t));
        if !self.toggle(native, running) {
            return false;
        }
        // A close, reversal or second press cancels the original handoff.
        // Never save a token from a dismissal for a later window.
        self.activation.map = if fresh {
            // A later Map supersedes any console offer still held here.
            self.activation.cancel_show();
            token
                .take()
                .map(|t| activation::Ticket::new(self.turn, t, now))
        } else {
            None
        };
        true
    }

    fn advance(&mut self) {
        self.turn += 1;
        self.parity ^= 1;
        self.pending = true;
    }

    fn toggle(&mut self, native: bool, running: bool) -> bool {
        if !matches!(self.peer, Peer::Ready) || (!self.active() && (native || !running)) {
            return false;
        }
        if self.pending {
            self.again = !self.again;
        } else {
            self.advance();
        }
        true
    }

    pub(super) fn report(&mut self, kind: u8, parity: u8) {
        if parity > 1 {
            return;
        }
        if matches!(self.peer, Peer::Starting) {
            if kind == READY && parity == 0 {
                self.peer = Peer::Ready;
            }
            return;
        }
        if kind == BUTTON {
            self.fallback = None;
            self.button = !self.button;
            return;
        }
        if !matches!(self.peer, Peer::Ready) || parity != self.parity {
            return;
        }
        match kind {
            // ACTIVE includes dismissal until the surface has really closed.
            ACTIVE if self.pending => self.surface = true,
            CLOSED => {
                self.surface = false;
                self.activation.map = None;
            }
            FAILED if self.pending => {
                self.surface = false;
                self.peer = Peer::Native;
                // Consume a canceled open without starting a fallback.
                if !self.again {
                    self.button = !self.button;
                    if self.button {
                        self.fallback = self.activation.map.take();
                    }
                }
                self.activation.map = None;
                self.again = false;
            }
            _ => return,
        }
        self.pending = false;
        if std::mem::take(&mut self.again) {
            self.advance();
        }
    }
}

pub(in crate::link) struct Shortcut {
    state: Weak<Mutex<State>>,
    // Only this bit survives the child. Closing an already presented
    // console between two GUI polls is not a failed startup.
    presented: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Endpoint(pub(super) Arc<Mutex<State>>);

impl Shortcut {
    pub(super) fn pair() -> (Self, Endpoint) {
        let endpoint = Endpoint::default();
        let presented = endpoint.0.lock().unwrap().activation.presented.clone();
        (
            Self {
                state: Arc::downgrade(&endpoint.0),
                presented,
            },
            endpoint,
        )
    }

    pub(super) fn with(&self, f: impl FnOnce(&mut State) -> bool) -> bool {
        let Some(shared) = self.state.upgrade() else {
            return false;
        };
        shared.lock().is_ok_and(|mut state| f(&mut state))
    }
}

impl Endpoint {
    pub(super) fn require_activation(&self) {
        self.0.lock().unwrap().wait_for_host = true;
    }

    pub(super) fn report(&self, kind: u8, parity: u8) {
        if let Ok(mut state) = self.0.lock() {
            state.report(kind, parity);
        }
    }

    // Repeat the current bit in every display until the child consumes it.
    // While awaiting an acknowledgement, two more presses cancel each other.
    pub(super) fn parity(&self) -> u8 {
        self.0.lock().map_or(0, |state| state.parity)
    }
}

impl LinkWorker {
    fn map_shortcut(&self) -> Option<&Shortcut> {
        match &self.monitor {
            Some((_, FeedOwner::Control { shortcut, .. }))
                if !self.stop.load(Ordering::Acquire) =>
            {
                Some(shortcut)
            }
            _ => None,
        }
    }

    /// False leaves the original token untouched for the native map.
    pub fn toggle_blood_map(&self, token: &mut Option<String>) -> bool {
        let Some(shortcut) = self.map_shortcut() else {
            return false;
        };
        let running = self.view_arc().phase == Phase::Running;
        shortcut.with(|state| state.route(token, running, Instant::now()))
    }

    pub fn blood_map_active(&self) -> bool {
        self.map_shortcut()
            .is_some_and(|shortcut| shortcut.with(|s| s.active()))
    }

    /// Console button or a failed launch. The primary applies its normal
    /// window checks, including a native map still opening or fading out.
    pub fn take_blood_map_request(&self) -> Option<Option<String>> {
        let state = self.map_shortcut()?.state.upgrade()?;
        let mut state = state.lock().ok()?;
        std::mem::take(&mut state.button).then(|| {
            state
                .fallback
                .take()
                .and_then(|ticket| ticket.native(Instant::now()))
        })
    }

    /// None only after the child has been reaped. While starting, GPUI
    /// keeps the original Show request so it can still handle an old client.
    pub fn blood_console_ready(&self) -> Option<bool> {
        let shortcut = self.map_shortcut()?;
        let _live = shortcut.state.upgrade()?;
        Some(shortcut.presented.load(Ordering::Acquire))
    }

    pub fn blood_console_was_presented(&self) -> bool {
        self.map_shortcut()
            .is_some_and(|s| s.presented.load(Ordering::Acquire))
    }

    pub fn show_blood_console(&self, token: &mut Option<String>) -> bool {
        self.map_shortcut().is_some_and(|shortcut| {
            shortcut.with(|s| {
                if !s.activation.ready() {
                    return false;
                }
                s.activation.show(token.take(), s.turn, Instant::now());
                true
            })
        })
    }
}

#[cfg(test)]
mod tests;
