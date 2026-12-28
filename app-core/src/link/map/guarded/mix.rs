//! Bind the displayed control to its private worker identities and complete
//! set of reported levels. No node name, serial or raw key goes over LXC1.
use super::super::levels::{Adjustment, Subject};
use super::*;
use beacn_link_protocol::{
    link_bus::Level,
    link_engine::guarded::{LevelEdit, LevelTarget},
};

#[derive(Debug, Clone)]
pub(super) struct Edit {
    control: Adjustment,
    target: LevelTarget,
    origin: Origin,
}

fn target(v: &LinkView, subject: &Subject) -> Result<LevelTarget, Rejection> {
    use Rejection::*;
    match subject {
        Subject::Send(n) => Ok(LevelTarget::Send(*n, v.levels[usize::from(*n - 1)])),
        Subject::Local(name) => {
            let (node, serial) = v.map.outputs.get(name).ok_or(ChangedOutput)?.object;
            Ok(LevelTarget::Local(
                SinkId { node, serial },
                Level {
                    known: true,
                    volume: v.output_volume.ok_or(Unavailable)?,
                    mute: v.output_mute,
                },
            ))
        }
        Subject::App(key) => {
            let streams = &v.map.apps.get(key).ok_or(ChangedApps)?.streams;
            let members: BTreeMap<_, _> = streams
                .iter()
                .map(|id| Ok((*id, *v.map.stream_levels.get(id).ok_or(Unavailable)?)))
                .collect::<Result<_, Rejection>>()?;
            if members.is_empty() || members.len() != streams.len() {
                return Err(ChangedApps);
            }
            Ok(LevelTarget::App(key.clone(), members))
        }
    }
}

impl Edit {
    pub(super) fn capture(v: &LinkView, b: &[u8]) -> Result<Self, Rejection> {
        let control = Adjustment::capture(v, b)?;
        let target = target(v, control.subject())?;
        Ok(Self {
            control,
            target,
            origin: v.map.origin.clone(),
        })
    }

    pub(super) fn intent(&self, v: &LinkView) -> Result<(LevelTarget, LevelEdit), Rejection> {
        self.control.validate(v)?;
        if self.origin != v.map.origin || self.target != target(v, self.control.subject())? {
            return Err(Rejection::ChangedPlacement);
        }
        let property = match self.control.requested() {
            (Some(volume), None) => LevelEdit::Gain(volume),
            (None, Some(mute)) => LevelEdit::Mute(mute),
            _ => return Err(Rejection::InvalidRequest),
        };
        Ok((self.target.clone(), property))
    }

    // Never pair an earlier observed gain with a subsequent owner's
    // publication. Aggregated values alone can hide an intervening edit.
    pub(super) fn confirmed(&self, published: &LinkView, latest: &LinkView) -> bool {
        if !published.same_routes(latest) || !self.control.matches(latest) {
            return false;
        }
        let subject = self.control.subject();
        match (target(published, subject), target(latest, subject)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}
