//! LXS1. A dedicated, per-console settings channel. The read-only monitor
//! gets a kernel-enforced one-way socket. Only the opted-in graphical
//! desktop can echo a current snapshot with a single action in byte 4.
use super::LinkCore;
use crate::updates::{Phase, UpdateMode};
use std::{io, net::Shutdown, os::unix::net::UnixDatagram};

const CONNECT: u8 = 1;
const LOGIN: u8 = 2;
const BACKGROUND: u8 = 4;
const AUTO: u8 = 8;
const EDIT: u8 = 16;

pub(super) struct Panel {
    socket: UnixDatagram,
    writable: bool,
    pub(super) background: bool,
    snapshot: [u8; 16],
    dirty: bool,
    #[cfg(feature = "blood-control")]
    pending: Option<(bool, std::time::Instant)>,
}

impl Panel {
    /// Give each viewer its own one-way settings channel, including after
    /// reopening. Never reuse a peer or accept commands from a reader.
    pub(super) fn start_monitor(
        worker: &mut super::LinkWorker,
        hidden: &std::collections::BTreeSet<String>,
    ) -> Option<Self> {
        std::env::var_os("LINX_BLOOD_MONITOR")?;
        let (panel, peer) = Self::pair(false);
        if worker.start_blood_monitor(hidden, peer) {
            panel
        } else {
            None
        }
    }

    pub(super) fn pair(writable: bool) -> (Option<Self>, Option<UnixDatagram>) {
        match Self::open(writable) {
            Ok((panel, peer)) => (Some(panel), Some(peer)),
            Err(e) => {
                eprintln!("LinX settings unavailable: {e}");
                (None, None)
            }
        }
    }

    fn open(writable: bool) -> io::Result<(Self, UnixDatagram)> {
        let (socket, peer) = UnixDatagram::pair()?;
        socket.set_nonblocking(true)?;
        let writable = writable && cfg!(feature = "blood-control");
        if !writable {
            peer.shutdown(Shutdown::Write)?;
            socket.shutdown(Shutdown::Read)?;
        }
        let panel = Self {
            socket,
            writable,
            background: beacn_linx_core::autostart::headless(),
            snapshot: [0; 16],
            dirty: false,
            #[cfg(feature = "blood-control")]
            pending: None,
        };
        Ok((panel, peer))
    }

    fn publish(&mut self, flags: u8, phase: u8, result: Option<u8>) -> io::Result<()> {
        if result.is_some()
            || self.snapshot[..4] != *b"LXS1"
            || self.snapshot[5..7] != [flags, phase]
        {
            let seq = u64::from_le_bytes(self.snapshot[8..].try_into().unwrap());
            self.snapshot[..4].copy_from_slice(b"LXS1");
            self.snapshot[5..8].copy_from_slice(&[flags, phase, result.unwrap_or(0)]);
            self.snapshot[8..].copy_from_slice(&(seq + 1).to_le_bytes());
            self.dirty = true;
        }
        if self.dirty {
            match self.socket.send(&self.snapshot) {
                Ok(_) => self.dirty = false,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    // Reject oversized, replayed or stale requests, including an old Quit.
    #[cfg(feature = "blood-control")]
    fn request(&self, flags: u8, phase: u8) -> Option<u8> {
        if !self.writable
            || self.dirty
            || self.pending.is_some()
            || self.snapshot[5..7] != [flags, phase]
        {
            return None;
        }
        let mut b = [0; 17];
        if self.socket.recv(&mut b).ok()? != 16 {
            return None;
        }
        let action = std::mem::take(&mut b[4]);
        if b[..16] != self.snapshot || flags & EDIT == 0 {
            return None;
        }
        match action {
            1 | 2 | 4 | 6 => Some(action),
            3 if flags & LOGIN != 0 => Some(action),
            5 if !matches!(phase, 1 | 5) => Some(action),
            _ => None,
        }
    }
}

impl LinkCore {
    fn settings_state(&self, panel: &Panel) -> (u8, u8) {
        let (mode, phase, busy) = self.updates.settings_status();
        let flags = CONNECT * u8::from(self.worker.view_arc().auto_connect)
            | LOGIN * u8::from(self.autostart)
            | BACKGROUND * u8::from(self.autostart && panel.background)
            | AUTO * u8::from(mode == UpdateMode::Notify)
            | EDIT * u8::from(panel.writable);
        let status = match phase {
            Phase::Downloading { .. } | Phase::Installing | Phase::Installed => 5,
            _ if busy => 1,
            Phase::Checking => 1,
            Phase::UpToDate => 2,
            Phase::Available | Phase::Ready => 3,
            Phase::Failed => 4,
            Phase::Idle => 0,
        };
        (flags, status)
    }

    pub(super) fn poll_settings(&mut self) -> bool {
        let Some(mut panel) = self.settings.take() else {
            return false;
        };
        #[cfg(feature = "blood-control")]
        let result = if panel.writable {
            if !self.blood_console || !self.blood_desktop {
                return false;
            }
            let (flags, phase) = self.settings_state(&panel);
            if let Some((wanted, at)) = panel.pending {
                if (flags & CONNECT != 0) == wanted || at.elapsed().as_secs() >= 2 {
                    panel.pending = None;
                    Some(u8::from(
                        (flags & CONNECT != 0) != wanted
                            || self.worker.view_arc().message.is_some(),
                    ))
                } else {
                    self.settings = Some(panel);
                    return false;
                }
            } else if let Some(action) = panel.request(flags, phase) {
                let ok = match action {
                    1 => {
                        let enable = flags & CONNECT == 0;
                        if self
                            .worker
                            .send(super::LinkCommand::AutoConnect(enable))
                            .is_ok()
                        {
                            panel.pending = Some((enable, std::time::Instant::now()));
                            self.settings = Some(panel);
                            return false;
                        }
                        false
                    }
                    2 | 3 => {
                        let enable = action == 3 || !self.autostart;
                        let background = panel.background ^ (action == 3);
                        let ok = self.set_login(enable, background).is_ok();
                        if ok {
                            panel.background = enable && background;
                        }
                        ok
                    }
                    4 => self
                        .updates
                        .set_mode(if flags & AUTO == 0 {
                            UpdateMode::Notify
                        } else {
                            UpdateMode::Off
                        })
                        .is_ok(),
                    5 => {
                        self.updates.check_now();
                        true
                    }
                    6 => return true, // The primary's normal stop and quit path.
                    _ => false,
                };
                Some(u8::from(!ok))
            } else {
                None
            }
        } else {
            None
        };
        #[cfg(not(feature = "blood-control"))]
        let result = None;
        let (flags, phase) = self.settings_state(&panel);
        if panel.publish(flags, phase, result).is_ok() {
            self.settings = Some(panel);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reader_only_receives_changed_settings() {
        let (mut panel, peer) = Panel::open(false).unwrap();
        peer.set_nonblocking(true).unwrap();
        panel.publish(LOGIN | AUTO, 2, None).unwrap();
        let mut b = [0; 16];
        assert_eq!(peer.recv(&mut b).unwrap(), 16);
        assert_eq!(&b[..8], b"LXS1\x00\x0a\x02\x00");
        assert!(peer.send(&b).is_err());
        panel.publish(LOGIN | AUTO, 2, None).unwrap();
        assert_eq!(
            peer.recv(&mut b).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[cfg(feature = "blood-control")]
    #[test]
    fn commands_require_the_exact_live_snapshot_and_enabled_action() {
        let (mut panel, peer) = Panel::open(true).unwrap();
        panel.publish(EDIT, 1, None).unwrap();
        let mut b = [0; 17];
        assert_eq!(peer.recv(&mut b).unwrap(), 16);
        for action in [0, 3, 5, 7, 255] {
            b[4] = action;
            peer.send(&b[..16]).unwrap();
            assert_eq!(panel.request(EDIT, 1), None);
        }
        b[4] = 6;
        peer.send(&b).unwrap();
        assert_eq!(panel.request(EDIT, 1), None);
        peer.send(&b[..16]).unwrap();
        assert_eq!(panel.request(EDIT, 1), Some(6));
        panel.publish(EDIT, 1, Some(0)).unwrap();
        peer.send(&b[..16]).unwrap();
        assert_eq!(panel.request(EDIT, 1), None);
        panel.publish(EDIT | LOGIN, 2, None).unwrap();
        b[..16].copy_from_slice(&panel.snapshot);
        b[4] = 3;
        peer.send(&b[..16]).unwrap();
        assert_eq!(panel.request(EDIT | LOGIN, 2), Some(3));
    }
}
