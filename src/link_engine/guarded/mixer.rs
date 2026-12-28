//! One property per submission. Never infer a multi-stream app's state
//! from the first reported volume or the aggregate mute indicator.
use super::*;
pub use crate::link_bus::guarded::LevelEdit;
use crate::link_bus::{guarded::LevelBatch, Level};

#[derive(Clone, Debug, PartialEq)]
pub enum LevelTarget {
    Send(u8, Level),
    Local(SinkId, Level),
    App(String, BTreeMap<(u32, u64), (u16, bool)>),
}

pub struct LevelChange {
    owner: Arc<()>,
    generation: u64,
    target: LevelTarget,
    edit: LevelEdit,
    origin: Origin,
}

fn matches(before: Level, now: Level, edit: Option<LevelEdit>) -> Result<bool, Failure> {
    if !before.known || !now.known || !before.volume.is_finite() || !now.volume.is_finite() {
        return Err(Failure::Unavailable);
    }
    Ok(match edit {
        None => before == now,
        Some(LevelEdit::Mute(m)) => before.volume == now.volume && now.mute == m,
        // The native snapshot serializes linear gain to six decimal
        // places. A silent stop must be exact, even at this precision.
        Some(LevelEdit::Gain(v)) => {
            before.mute == now.mute
                && if v == 0. {
                    now.volume == 0.
                } else {
                    (now.volume - v).abs() <= 0.000001
                }
        }
    })
}

impl LevelTarget {
    fn batch(&self) -> LevelBatch {
        match self {
            Self::Send(n, _) => LevelBatch::Send(*n),
            Self::Local(id, _) => LevelBatch::Local(*id),
            Self::App(_, streams) => LevelBatch::Streams(streams.keys().copied().collect()),
        }
    }

    fn origin(&self, all: &Origin) -> Origin {
        match self {
            Self::App(_, streams) => all.selected(streams.keys().copied()),
            _ => all.selected(std::iter::empty()),
        }
    }

    // None checks the captured state. A requested property replaces only
    // that property on each member, leaving independent mutes/gains alone.
    pub(super) fn check(
        &self,
        s: &RoutingSnapshot,
        edit: Option<LevelEdit>,
    ) -> Result<bool, Failure> {
        let graph = s.graph();
        if !graph.status.healthy
            || !graph.status.metadata
            || matches!(edit, Some(LevelEdit::Gain(v)) if !(0.0..=1.0).contains(&v))
        {
            return Err(Failure::Unavailable);
        }
        match self {
            Self::Send(n, previous) => {
                if !graph.status.complete()
                    || s.channel(*n).is_none()
                    || s.effective_default() != s.channel(1)
                    || s.channel(1).is_none()
                {
                    return Err(Failure::Stale);
                }
                matches(*previous, graph.status.levels[usize::from(*n - 1)], edit)
            }
            Self::Local(id, previous) => {
                if s.effective_default() != Some(*id)
                    || (1..=CHANNELS as u8).any(|n| s.channel(n) == Some(*id))
                {
                    return Err(Failure::Stale);
                }
                let output = graph
                    .outputs
                    .iter()
                    .find(|o| SinkId::from(*o) == *id)
                    .ok_or(Failure::Stale)?;
                if super::super::is_linx_output(&output.name) {
                    return Err(Failure::Stale);
                }
                matches(
                    *previous,
                    Level {
                        known: true,
                        volume: output.volume.ok_or(Failure::Unavailable)?,
                        mute: output.mute,
                    },
                    edit,
                )
            }
            Self::App(key, members) => {
                let mut count = 0;
                let mut agreed = true;
                for stream in graph.streams.iter().filter(|s| s.app_key() == *key) {
                    if !stream.info || !stream.movable || stream.node == 0 || stream.serial == 0 {
                        return Err(Failure::Stale);
                    }
                    let &(old, mute) = members
                        .get(&(stream.node, stream.serial))
                        .ok_or(Failure::Stale)?;
                    let volume = stream.volume.ok_or(Failure::Unavailable)?;
                    agreed &= match edit {
                        None => volume == old && stream.mute == mute,
                        Some(LevelEdit::Gain(v)) => {
                            volume == (v * 1000.).round() as u16 && stream.mute == mute
                        }
                        Some(LevelEdit::Mute(m)) => volume == old && stream.mute == m,
                    };
                    count += 1;
                }
                if count == 0 || count != members.len() {
                    return Err(Failure::Stale);
                }
                Ok(agreed)
            }
        }
    }
}

impl LinkService {
    pub fn begin_level_change(
        &mut self,
        s: &RoutingSnapshot,
        target: LevelTarget,
        edit: LevelEdit,
        deadline: Instant,
    ) -> Result<LevelChange, Failure> {
        let generation = s.graph().status.generation;
        let origin = target.origin(&Origin::capture(s));
        if self.generation != Some(generation)
            || origin != target.origin(&self.map_origin)
            || !target.check(s, None)?
        {
            return Err(Failure::Stale);
        }
        match &target {
            LevelTarget::Send(..) if self.local || !self.state.studio => {
                return Err(Failure::Unavailable)
            }
            LevelTarget::Local(..) if !self.local => return Err(Failure::Stale),
            _ => {}
        }
        if target.check(s, Some(edit))? {
            return Err(Failure::Unchanged);
        }
        match self.bus.guarded_level(s, target.batch(), edit, deadline) {
            Submission::Refused => Err(Failure::Stale),
            Submission::Expired => Err(Failure::Expired),
            Submission::Incomplete => {
                self.refresh_levels();
                Err(Failure::Incomplete)
            }
            Submission::Submitted => Ok(LevelChange {
                owner: self.map_owner.clone(),
                generation,
                target,
                edit,
                origin,
            }),
        }
    }

    pub fn finish_level_change(
        &mut self,
        change: &LevelChange,
        s: RoutingSnapshot,
    ) -> Result<bool, Failure> {
        let origin = Origin::capture(&s);
        if !Arc::ptr_eq(&self.map_owner, &change.owner)
            || s.graph().status.generation != change.generation
            || change.target.origin(&origin) != change.origin
        {
            return Err(Failure::Stale);
        }
        if !change.target.check(&s, Some(change.edit))? {
            return Ok(false);
        }
        self.map_origin = origin;
        self.observe_snapshot(s.into_graph());
        Ok(true)
    }

    /// Best-effort readback only. A partial batch is never resubmitted.
    pub fn refresh_levels(&mut self) {
        let _ = self.observe();
    }
}
