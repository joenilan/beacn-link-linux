//! Private ABI for an already validated, one-shot Sound Map batch.
use super::{LinkBus, RouteTarget, RoutingSnapshot, SinkId, CHANNELS};
use std::{
    collections::BTreeMap,
    ffi::{c_char, c_int, c_void},
    time::Instant,
};

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Endpoint {
    serial: u64,
    node: u32,
    channel: u32,
}

#[repr(C)]
struct Change {
    stream: Endpoint,
    target: Endpoint,
}

const _: () = assert!(size_of::<Endpoint>() == 16 && size_of::<Change>() == 32);

unsafe extern "C" {
    fn lb_guarded_level(
        bus: *mut c_void,
        expected: *const c_char,
        len: usize,
        scratch: *mut c_char,
        size: usize,
        ids: *const Endpoint,
        count: usize,
        kind: u32,
        volume: f32,
        mute: c_int,
        remaining_ms: u32,
    ) -> c_int;
    fn lb_guarded_apply(
        bus: *mut c_void,
        expected: *const c_char,
        len: usize,
        scratch: *mut c_char,
        size: usize,
        changes: *const Change,
        count: usize,
        set_default: *const Endpoint,
        remaining_ms: u32,
    ) -> c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Submission {
    Refused,
    Expired,
    Incomplete,
    Submitted,
}

pub(crate) enum LevelBatch {
    Send(u8),
    Local(SinkId),
    Streams(Vec<(u32, u64)>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelEdit {
    Gain(f32),
    Mute(bool),
}

impl RoutingSnapshot {
    fn endpoint(&self, id: SinkId) -> Endpoint {
        let channel = (1..=CHANNELS as u8)
            .find(|&n| self.channel(n) == Some(id))
            .unwrap_or(0);
        Endpoint {
            serial: id.serial,
            node: id.node,
            channel: channel.into(),
        }
    }
}

impl LinkBus {
    pub(crate) fn guarded_level(
        &mut self,
        snapshot: &RoutingSnapshot,
        batch: LevelBatch,
        edit: LevelEdit,
        deadline: Instant,
    ) -> Submission {
        let (kind, ids) = match batch {
            LevelBatch::Send(n) => {
                let Some(id) = snapshot.channel(n) else {
                    return Submission::Refused;
                };
                (1, vec![snapshot.endpoint(id)])
            }
            LevelBatch::Local(id) => (2, vec![snapshot.endpoint(id)]),
            LevelBatch::Streams(streams) => (
                3,
                streams
                    .into_iter()
                    .map(|(node, serial)| Endpoint {
                        node,
                        serial,
                        channel: 0,
                    })
                    .collect(),
            ),
        };
        let (volume, mute) = match edit {
            LevelEdit::Gain(v) => (v, -1),
            LevelEdit::Mute(m) => (-1., i32::from(m)),
        };
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if remaining == 0 {
            return Submission::Expired;
        }
        // The two byte buffers are disjoint and the native side borrows
        // these pointers only until it releases the loop lock.
        let result = unsafe {
            lb_guarded_level(
                self.raw,
                snapshot.encoded.as_ptr().cast(),
                snapshot.encoded.len(),
                self.buffer.as_mut_ptr().cast(),
                self.buffer.len(),
                ids.as_ptr(),
                ids.len(),
                kind,
                volume,
                mute,
                u32::try_from(remaining).unwrap_or(u32::MAX),
            )
        };
        Submission::from_native(result)
    }

    // None leaves the default alone. Some(None) removes the configuration,
    // restoring automatic selection, which must also be checked afterwards.
    pub(crate) fn guarded_apply(
        &mut self,
        snapshot: &RoutingSnapshot,
        targets: &BTreeMap<(u32, u64), RouteTarget>,
        desktop: Option<Option<SinkId>>,
        deadline: Instant,
    ) -> Submission {
        let mut changes = Vec::with_capacity(targets.len());
        for (&(node, serial), &target) in targets {
            let Some(prior) = snapshot.explicit_target((node, serial)) else {
                return Submission::Refused;
            };
            if prior == target {
                continue;
            }
            let target = match target {
                RouteTarget::FollowDefault => Endpoint::default(),
                RouteTarget::Device(id) => snapshot.endpoint(id),
                RouteTarget::Link(n) => {
                    let Some(id) = snapshot.channel(n) else {
                        return Submission::Refused;
                    };
                    snapshot.endpoint(id)
                }
            };
            changes.push(Change {
                stream: Endpoint {
                    node,
                    serial,
                    channel: 0,
                },
                target,
            });
        }
        let set_default = desktop.map(|id| id.map(|id| snapshot.endpoint(id)).unwrap_or_default());
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if remaining == 0 {
            return Submission::Expired;
        }
        // The captured record and reusable scratch buffer are disjoint. All
        // pointers are borrowed for this call only, including empty batches.
        let result = unsafe {
            lb_guarded_apply(
                self.raw,
                snapshot.encoded.as_ptr().cast(),
                snapshot.encoded.len(),
                self.buffer.as_mut_ptr().cast(),
                self.buffer.len(),
                changes.as_ptr(),
                changes.len(),
                set_default
                    .as_ref()
                    .map_or(std::ptr::null(), std::ptr::from_ref),
                u32::try_from(remaining).unwrap_or(u32::MAX),
            )
        };
        Submission::from_native(result)
    }
}

impl Submission {
    fn from_native(result: c_int) -> Self {
        match result {
            0 => Submission::Submitted,
            -1 => Submission::Refused,
            -3 => Submission::Expired,
            _ => Submission::Incomplete,
        }
    }
}
