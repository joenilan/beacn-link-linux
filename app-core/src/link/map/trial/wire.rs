//! Private trial packets, little endian. Display snapshots remain LXV2.
//! There is deliberately no constructor taking a live worker or sender.
use super::*;
use crate::link::monitor::Encoder;
use crate::link::{changed_hidden, format_hidden, parse_hidden};
use std::collections::VecDeque;

pub struct Trial {
    worker: LinkWorker,
    encoder: Encoder,
    frames: VecDeque<(u64, Arc<LinkView>)>,
    last: u64,
    undo: Option<u64>,
}

fn u64_at(data: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap())
}

fn output_code(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Confirmed => 0,
        Outcome::Unchanged => 1,
        Outcome::Rejected(Expired) => 4,
        Outcome::Rejected(NothingToUndo) => 5,
        Outcome::Rejected(Unavailable) => 6,
        Outcome::Rejected(_) => 2,
        Outcome::Incomplete => 3,
    }
}

impl Trial {
    pub fn new(view: LinkView) -> Self {
        Self {
            worker: LinkWorker::synthetic(view),
            encoder: Encoder::default(),
            frames: VecDeque::new(),
            last: 0,
            undo: None,
        }
    }

    /// Supply isolated preferences explicitly. This driver never opens
    /// the installed app's settings or passes device names to the viewer.
    pub fn with_saved_visibility(view: LinkView, saved: &str) -> Self {
        let mut trial = Self::new(view);
        trial.encoder.set_hidden(parse_hidden(saved));
        trial
    }

    pub fn saved_visibility(&self) -> String {
        format_hidden(self.encoder.hidden())
    }

    pub fn frame(&mut self, now: Instant) -> &[u8] {
        let view = self.worker.view_arc();
        let data = self.encoder.frame(view.clone(), now);
        let revision = u64_at(data, 208);
        if self.frames.back().is_none_or(|(r, _)| *r != revision) {
            // Keep a bounded history so a grab is tied to its original view
            // even through cosmetic updates. An evicted frame fails closed.
            if self.frames.len() == 16 {
                self.frames.pop_front();
            }
            self.frames.push_back((revision, view));
        }
        data
    }

    fn action(&self, packet: &[u8]) -> Result<Action, Rejection> {
        let tag = packet[4];
        let count = packet[5] as usize;
        let page = packet[6] as usize;
        let reference = u64_at(packet, 16);
        if matches!(tag, 15..=20) {
            let (revision, view) = self.frames.back().ok_or(StalePage)?;
            if *revision != reference {
                return Err(StalePage);
            }
            return levels::Adjustment::capture(view, packet).map(Action::Adjust);
        }
        if packet[7] != 0 || count > 4 || reference == 0 {
            return Err(InvalidRequest);
        }
        if tag == 8 {
            if count != 0 || page != 0 || packet[24..].iter().any(|b| *b != 0) {
                return Err(InvalidRequest);
            }
            return Ok(Action::Undo(reference));
        }
        let (_, view) = self
            .frames
            .iter()
            .find(|(r, _)| *r == reference)
            .ok_or(StalePage)?;
        let output = u32::from_le_bytes(packet[24..28].try_into().unwrap());
        if matches!(tag, 13 | 14) {
            let name = self.output_choice(packet)?;
            if self.encoder.hidden().contains(name) {
                return Err(InvalidTarget);
            }
            let destination = if tag == 14 {
                Destination::Studio
            } else {
                Destination::Output(output)
            };
            let check = view.capture_map_action(page, Selection::Everything, destination, true)?;
            return Ok(Action::Drop(Move::capture(view, check)?));
        }
        let check = view.capture_route_packet(packet)?;
        Ok(Action::Drop(Move::capture(view, check)?))
    }

    fn submit(&self, id: u64, packet: &[u8]) -> Result<Receipt, Rejection> {
        let action = self.action(packet)?;
        let (reply, result) = mpsc::sync_channel(1);
        let request = Request {
            id,
            action,
            expires: Instant::now() + DEADLINE,
            reply,
        };
        self.worker
            .send(LinkCommand::TrialMap(Box::new(request)))
            .map_err(|_| Unavailable)?;
        let receipt = result.recv_timeout(DEADLINE).map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => Expired,
            mpsc::RecvTimeoutError::Disconnected => Unavailable,
        })?;
        if receipt.id != id {
            return Err(InvalidRequest);
        }
        Ok(receipt)
    }

    // A menu click is valid only on the latest published inventory. Resolve
    // the token again on its source page and keep node.name inside Rust.
    fn output_choice(&self, packet: &[u8]) -> Result<&str, Rejection> {
        if packet.len() != 44 {
            return Err(InvalidRequest);
        }
        let (revision, view) = self.frames.back().ok_or(StalePage)?;
        let current = self.worker.view_arc();
        if *revision != u64_at(packet, 16)
            || !Arc::ptr_eq(&view.map, &current.map)
            || view.outputs != current.outputs
            || view.default_output != current.default_output
            || current.phase != Phase::Running
            || view.graph_epoch != current.graph_epoch
        {
            return Err(StalePage);
        }
        view.output_choice(packet)
    }

    // Visibility must never enter the routing queue or consume route undo.
    fn visibility(&mut self, id: u64, packet: &[u8]) -> Result<Receipt, Rejection> {
        let name = self.output_choice(packet)?;
        let hide = matches!(packet[4], 9 | 11);
        let hidden = self.encoder.hidden();
        let outcome = if hidden.contains(name) == hide {
            Outcome::Unchanged
        } else {
            let next = changed_hidden(hidden, name, hide);
            self.encoder.set_hidden(next);
            Outcome::Confirmed
        };
        Ok(Receipt {
            id,
            outcome,
            undo: self.undo,
        })
    }

    /// Run on the isolated trial driver, never on a UI or audio thread.
    /// Reject replays before dispatch. The UI waits for both this receipt
    /// and the corresponding display revision before reporting completion.
    pub fn request(&mut self, packet: &[u8]) -> Option<[u8; 32]> {
        if packet.len() != 44 || &packet[..4] != b"LXM1" {
            return None;
        }
        let id = u64_at(packet, 8);
        if id <= self.last {
            return None;
        }
        self.last = id;
        let visibility = matches!(packet[4], 9..=12);
        let receipt = if visibility {
            self.visibility(id, packet)
        } else {
            self.submit(id, packet)
        }
        .unwrap_or_else(|reason| Receipt {
            id,
            outcome: Outcome::Rejected(reason),
            // A local rejection never reached the routing worker. Keep its
            // last confirmed undo unless the result of a send is uncertain.
            undo: if matches!(reason, Expired | Unavailable) {
                None
            } else {
                self.undo
            },
        });
        self.undo = receipt.undo;
        let revision = u64_at(self.frame(Instant::now()), 208);
        let mut reply = [0; 32];
        reply[..4].copy_from_slice(b"LXR1");
        reply[4] = output_code(receipt.outcome);
        reply[8..16].copy_from_slice(&id.to_le_bytes());
        reply[16..24].copy_from_slice(&revision.to_le_bytes());
        reply[24..32].copy_from_slice(&receipt.undo.unwrap_or(0).to_le_bytes());
        Some(reply)
    }
}
