//! LXP1. A private socket per desktop lifetime, owned by the graphical
//! primary. Nothing here can reach an audio command, token or receipt.
use super::{Accent, AppearanceSettings, WindowStyle};
use std::{io, os::unix::net::UnixDatagram};

const THEME: u8 = 1;
const LAYOUT: u8 = 2;
const ACCENT: u8 = 4;
const SNAPSHOT: u8 = 128;

pub(super) struct Peer {
    socket: UnixDatagram,
    sequence: u64,
    sent: [u8; 16],
}

fn snapshot(style: WindowStyle, unsaved: bool, sequence: u64) -> [u8; 16] {
    let mut packet = [0; 16];
    packet[..4].copy_from_slice(b"LXP1");
    packet[4] = SNAPSHOT | u8::from(unsaved);
    packet[5] =
        u8::from(style.light) | (u8::from(style.minimal) << 1) | ((style.accent as u8) << 2);
    packet[8..].copy_from_slice(&sequence.to_le_bytes());
    packet
}

impl Peer {
    fn read(&mut self, mut style: WindowStyle) -> WindowStyle {
        let mut packet = [0u8; 17];
        // One trailing byte rejects oversize messages. Merge only edited
        // fields so an older child theme cannot revert a native layout.
        for _ in 0..64 {
            let Ok(n) = self.socket.recv(&mut packet) else {
                break;
            };
            let mask = packet[4];
            if n != 16
                || &packet[..4] != b"LXP1"
                || !(1..=7).contains(&mask)
                || packet[6..8] != [0, 0]
            {
                continue;
            }
            let sequence = u64::from_le_bytes(packet[8..16].try_into().unwrap());
            let flags = packet[5];
            let Some(&accent) = Accent::ALL.get((flags >> 2) as usize) else {
                continue;
            };
            if self.sequence.checked_add(1) != Some(sequence) {
                continue;
            }
            if mask & THEME != 0 {
                style.light = flags & 1 != 0;
            }
            if mask & LAYOUT != 0 {
                style.minimal = flags & 2 != 0;
            }
            if mask & ACCENT != 0 {
                style.accent = accent;
            }
            self.sequence = sequence;
        }
        style
    }
}

impl AppearanceSettings {
    pub(crate) fn attach(&mut self) -> io::Result<UnixDatagram> {
        self.detach();
        let (socket, child) = UnixDatagram::pair()?;
        socket.set_nonblocking(true)?;
        let sent = snapshot(self.current, self.unsaved, 0);
        // Queue the initial style before spawn, including on tray reopen.
        socket.send(&sent)?;
        self.peer = Some(Peer {
            socket,
            sequence: 0,
            sent,
        });
        Ok(child)
    }

    /// Poll from the primary UI tick. Coalesce a burst into one disk
    /// replacement. Never retry a save on a lost acknowledgement.
    pub fn poll_appearance(&mut self) -> bool {
        let Some(mut peer) = self.peer.take() else {
            return false;
        };
        let previous = self.current;
        self.apply(peer.read(previous));
        let packet = snapshot(self.current, self.unsaved, peer.sequence);
        if peer.sent != packet && peer.socket.send(&packet).is_ok() {
            peer.sent = packet;
        }
        self.peer = Some(peer);
        previous != self.current
    }

    pub fn detach(&mut self) {
        // Drain the final input batch even if close and edit coincided.
        if let Some(mut peer) = self.peer.take() {
            self.apply(peer.read(self.current));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(mask: u8, flags: u8, sequence: u64) -> [u8; 16] {
        let mut b = snapshot(WindowStyle::default(), false, sequence);
        b[4] = mask;
        b[5] = flags;
        b
    }

    fn receive(peer: &UnixDatagram) -> [u8; 16] {
        peer.set_nonblocking(true).unwrap();
        let mut b = [0; 16];
        assert_eq!(peer.recv(&mut b).unwrap(), 16);
        b
    }

    #[test]
    fn seed_burst_and_native_edits_merge_without_idle_traffic() {
        let mut prefs = AppearanceSettings::default();
        let child = prefs.attach().unwrap();
        assert_eq!(receive(&child), snapshot(WindowStyle::default(), false, 0));
        prefs.set_minimal(true);
        child.send(&edit(THEME, 1, 1)).unwrap();
        child.send(&edit(ACCENT, 4, 2)).unwrap();
        assert!(prefs.poll_appearance());
        let expected = WindowStyle {
            light: true,
            minimal: true,
            accent: Accent::Blue,
        };
        assert_eq!(prefs.current(), expected);
        assert_eq!(receive(&child), snapshot(expected, false, 2));
        assert!(!prefs.poll_appearance());
        assert_eq!(
            child.recv(&mut [0; 16]).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        prefs.set_minimal(false);
        prefs.poll_appearance();
        assert_eq!(receive(&child)[5], 5);
    }

    #[test]
    fn malformed_packets_gaps_and_replays_cannot_replace_a_setting() {
        let mut prefs = AppearanceSettings::default();
        let child = prefs.attach().unwrap();
        let _ = receive(&child);
        let valid = edit(THEME, 1, 1);
        child.send(&valid[..15]).unwrap();
        child.send(&[valid.as_slice(), &[0]].concat()).unwrap();
        for bad in [edit(8, 1, 1), edit(THEME, 255, 1), edit(THEME, 1, 2)] {
            child.send(&bad).unwrap();
        }
        assert!(!prefs.poll_appearance());
        child.send(&valid).unwrap();
        child.send(&edit(THEME, 0, 1)).unwrap();
        assert!(prefs.poll_appearance() && prefs.current().light);
        assert_eq!(receive(&child)[5], 1);
    }

    #[test]
    fn close_drains_a_final_click_and_a_new_console_starts_at_zero() {
        let mut prefs = AppearanceSettings::default();
        let child = prefs.attach().unwrap();
        child.send(&edit(LAYOUT, 2, 1)).unwrap();
        drop(child);
        prefs.detach();
        let reopened = prefs.attach().unwrap();
        assert!(prefs.current().minimal);
        assert_eq!(receive(&reopened), snapshot(prefs.current(), false, 0));
        reopened.send(&edit(THEME, 3, 1)).unwrap();
        assert!(prefs.poll_appearance() && prefs.current().light);
    }
}
