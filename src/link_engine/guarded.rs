//! Sound Map changes for the opt-in qualification build. A move is prepared
//! from real observed targets, submitted once, then compared with later
//! snapshots. The engine only adopts the policy after every stream agrees.
use super::{LinkService, Target, CHANNELS};
use crate::link_bus::{guarded::Submission, RouteMatch, RouteTarget, RoutingSnapshot, SinkId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

mod mixer;
pub use mixer::{LevelChange, LevelEdit, LevelTarget};

type Subject = (u32, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Unlink,
    Link(u8),
    Device(SinkId),
    Studio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Stale,
    Unavailable,
    Unchanged,
    Expired,
    Incomplete,
}

// Include entries for closed applications. Choosing a default clears even
// those pins and schedules release of the old target when an app returns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Policy {
    remembered: BTreeMap<String, u8>,
    pinned: BTreeMap<String, Target>,
    released: BTreeSet<String>,
    previous: BTreeMap<String, String>,
    local: bool,
}

impl Policy {
    fn capture(service: &LinkService) -> Self {
        Self {
            remembered: service.remembered.clone(),
            pinned: service.pinned.clone(),
            released: service.released.clone(),
            previous: service.previous.clone(),
            local: service.local,
        }
    }

    fn current(&self, service: &LinkService) -> bool {
        self.remembered == service.remembered
            && self.pinned == service.pinned
            && self.released == service.released
            && self.previous == service.previous
            && self.local == service.local
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Desktop {
    effective: SinkId,
    configured: Option<SinkId>,
}

/// Routing identity paired with the worker's published view. A device pin
/// and a stream following that same device look identical in a mixer row.
/// Keep their exact distinction across a gesture, independent of meters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    desktop: Option<Desktop>,
    channels: [Option<SinkId>; CHANNELS],
    targets: BTreeMap<Subject, (Option<RouteTarget>, RouteMatch)>,
}

impl Origin {
    pub fn capture(s: &RoutingSnapshot) -> Self {
        Self {
            desktop: Desktop::read(s).ok(),
            channels: std::array::from_fn(|i| s.channel(i as u8 + 1)),
            targets: s
                .graph()
                .streams
                .iter()
                .map(|stream| {
                    let id = (stream.node, stream.serial);
                    let target = s.explicit_target(id);
                    let observed = target.map_or(RouteMatch::Unknown, |t| s.compare(id.0, id.1, t));
                    (id, (target, observed))
                })
                .collect(),
        }
    }

    /// A single app badge can follow an external controller only when
    /// every stream has matching metadata and playback links. Keep a
    /// default follower distinct from an explicit pin in the guard above.
    pub fn observed_target(&self, streams: &[(u32, u64)]) -> Option<RouteTarget> {
        let resolve = |id| {
            let (Some(target), RouteMatch::Matched) = *self.targets.get(id)? else {
                return None;
            };
            if target == RouteTarget::FollowDefault {
                let sink = self.desktop?.effective;
                if !self.channels.contains(&Some(sink)) {
                    return Some(RouteTarget::Device(sink));
                }
            }
            Some(target)
        };
        let (first, rest) = streams.split_first()?;
        let target = resolve(first)?;
        rest.iter()
            .all(|id| resolve(id) == Some(target))
            .then_some(target)
    }

    pub fn selected(&self, ids: impl Iterator<Item = (u32, u64)>) -> Self {
        Self {
            desktop: self.desktop,
            channels: self.channels,
            targets: ids
                .filter_map(|id| self.targets.get(&id).map(|&t| (id, t)))
                .collect(),
        }
    }
}

impl Desktop {
    fn read(s: &RoutingSnapshot) -> Result<Self, Failure> {
        let effective = s.effective_default().ok_or(Failure::Unavailable)?;
        let configured = s
            .graph()
            .configured_output
            .as_deref()
            .map(|name| s.named_sink(name).ok_or(Failure::Unavailable))
            .transpose()?;
        Ok(Self {
            effective,
            configured,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    policy: Policy,
    desktop: Desktop,
    targets: BTreeMap<Subject, RouteTarget>,
}

/// Private fields keep the prior policy, per-stream targets and original
/// connection together. Never interpret an enqueue as a confirmed change.
pub struct Change {
    owner: Arc<()>,
    generation: u64,
    scope: Scope,
    keys: BTreeSet<String>,
    subjects: BTreeMap<Subject, String>,
    sinks: BTreeMap<String, Option<SinkId>>,
    before: State,
    after: State,
}

// An empty inventory can only be used by an explicit output menu
// request. Retain that scope through observation and undo so an app
// arriving during the switch invalidates the original capture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Rows,
    Everything,
    OutputMenu,
}

fn subjects(
    s: &RoutingSnapshot,
    keys: &BTreeSet<String>,
    scope: Scope,
) -> Result<BTreeMap<Subject, String>, Failure> {
    if !s.graph().status.healthy || !s.graph().status.metadata {
        return Err(Failure::Unavailable);
    }
    let mut found = BTreeMap::new();
    for stream in &s.graph().streams {
        let key = stream.app_key();
        if scope == Scope::Rows && !keys.contains(&key) {
            continue;
        }
        if !stream.info || !stream.movable || stream.serial == 0 || stream.node == 0 {
            return Err(Failure::Stale);
        }
        found.insert((stream.node, stream.serial), key);
    }
    if (keys.is_empty() && scope != Scope::OutputMenu)
        || found.values().collect::<BTreeSet<_>>() != keys.iter().collect::<BTreeSet<_>>()
    {
        return Err(Failure::Stale);
    }
    Ok(found)
}

fn name_of(s: &RoutingSnapshot, id: SinkId) -> Result<String, Failure> {
    let output = s
        .graph()
        .outputs
        .iter()
        .find(|o| SinkId::from(*o) == id)
        .ok_or(Failure::Stale)?;
    if s.named_sink(&output.name) != Some(id)
        || (super::is_linx_output(&output.name)
            && !(1..=CHANNELS as u8).any(|n| s.channel(n) == Some(id)))
    {
        return Err(Failure::Stale);
    }
    Ok(output.name.clone())
}

fn saved_sink(s: &RoutingSnapshot, name: &str) -> Result<Option<SinkId>, Failure> {
    if !s.graph().outputs.iter().any(|o| o.name == name) {
        return Ok(None);
    }
    // Distinguish an unplugged device from an ambiguous or invalid one.
    let id = s.named_sink(name).ok_or(Failure::Stale)?;
    name_of(s, id)?;
    Ok(Some(id))
}

impl Change {
    /// Retire a stale offer on the next worker publication. This check
    /// uses only cached observations. An actual undo still requires fresh
    /// graph validation and the locked native preflight.
    pub fn can_offer_undo(&self, service: &LinkService) -> bool {
        let origin = service.map_origin();
        if !Arc::ptr_eq(&self.owner, &service.map_owner)
            || service.generation != Some(self.generation)
            || !self.after.policy.current(service)
            || origin.desktop != Some(self.after.desktop)
        {
            return false;
        }
        let mut count = 0;
        for app in &service.state.apps {
            if self.scope == Scope::Rows && !self.keys.contains(&app.key) {
                continue;
            }
            for stream in &app.streams {
                let id = (stream.node, stream.serial);
                if self.subjects.get(&id) != Some(&app.key)
                    || origin.targets.get(&id)
                        != Some(&(self.after.targets.get(&id).copied(), RouteMatch::Matched))
                {
                    return false;
                }
                count += 1;
            }
        }
        count == self.subjects.len()
            && self.sinks.iter().all(|(name, expected)| {
                let mut matches = service.state.outputs.iter().filter(|o| &o.name == name);
                matches.next().map(SinkId::from) == *expected && matches.next().is_none()
            })
    }

    fn prepare(
        owner: Arc<()>,
        policy: Policy,
        s: &RoutingSnapshot,
        keys: BTreeSet<String>,
        everything: bool,
        dest: Destination,
    ) -> Result<Self, Failure> {
        let scope = if everything {
            Scope::Everything
        } else {
            Scope::Rows
        };
        Self::prepare_scoped(owner, policy, s, keys, scope, dest)
    }

    fn prepare_scoped(
        owner: Arc<()>,
        policy: Policy,
        s: &RoutingSnapshot,
        keys: BTreeSet<String>,
        scope: Scope,
        dest: Destination,
    ) -> Result<Self, Failure> {
        let everything = scope != Scope::Rows;
        let subjects = subjects(s, &keys, scope)?;
        let desktop = Desktop::read(s)?;
        if scope == Scope::OutputMenu {
            let next = match dest {
                Destination::Device(id) => id,
                Destination::Studio => s.channel(1).ok_or(Failure::Unavailable)?,
                _ => return Err(Failure::Stale),
            };
            if next == desktop.effective {
                return Err(Failure::Stale);
            }
        }
        // An already pending default switch has no reliable inverse.
        if desktop.configured.is_some_and(|id| id != desktop.effective) {
            return Err(Failure::Stale);
        }
        if let Destination::Device(id) = dest {
            let name = name_of(s, id)?;
            if super::is_linx_output(&name)
                || (1..=CHANNELS as u8).any(|n| s.channel(n) == Some(id))
            {
                return Err(Failure::Stale);
            }
        }
        if matches!(dest, Destination::Link(_) | Destination::Studio)
            && !s.graph().status.complete()
        {
            return Err(Failure::Unavailable);
        }
        let mut targets = BTreeMap::new();
        for &id in subjects.keys() {
            let target = s.explicit_target(id).ok_or(Failure::Unavailable)?;
            match s.compare(id.0, id.1, target) {
                RouteMatch::Matched => {}
                RouteMatch::AwaitingLinks
                    if s.graph()
                        .streams
                        .iter()
                        .any(|stream| (stream.node, stream.serial) == id && !stream.running) => {}
                _ => return Err(Failure::Stale),
            }
            targets.insert(id, target);
        }
        let before = State {
            policy,
            desktop,
            targets,
        };
        let mut after = before.clone();
        let switch_default = everything && dest != Destination::Unlink;
        if switch_default {
            let id = match dest {
                Destination::Device(id) => id,
                _ => s.channel(1).ok_or(Failure::Unavailable)?,
            };
            after.desktop = Desktop {
                effective: id,
                configured: Some(id),
            };
            after.policy.local = matches!(dest, Destination::Device(_));
            for key in std::mem::take(&mut after.policy.pinned).into_keys() {
                if !keys.contains(&key) {
                    after.policy.released.insert(key);
                }
            }
        }
        for key in &keys {
            let home = before.policy.remembered.get(key).copied();
            let goal = match dest {
                Destination::Unlink => RouteTarget::FollowDefault,
                Destination::Device(_) if everything => RouteTarget::FollowDefault,
                Destination::Device(id) => RouteTarget::Device(id),
                Destination::Link(n) => RouteTarget::Link(n),
                Destination::Studio if everything && home.is_none() => RouteTarget::FollowDefault,
                Destination::Studio => RouteTarget::Link(home.unwrap_or(1)),
            };
            // Dropping a follower on its current default should not pin it.
            if !everything
                && matches!(goal, RouteTarget::Device(id) if id == desktop.effective)
                && subjects
                    .iter()
                    .filter(|(_, k)| *k == key)
                    .all(|(id, _)| before.targets[id] == RouteTarget::FollowDefault)
            {
                continue;
            }
            after.policy.pinned.remove(key);
            after.policy.released.remove(key);
            match goal {
                RouteTarget::Link(n) => {
                    if !(1..=CHANNELS as u8).contains(&n)
                        || s.channel(n).is_none()
                        || !s.graph().status.complete()
                    {
                        return Err(Failure::Unavailable);
                    }
                    after.policy.remembered.insert(key.clone(), n);
                    if after.policy.local {
                        after.policy.pinned.insert(key.clone(), Target::Channel(n));
                    }
                }
                RouteTarget::Device(id) => {
                    after
                        .policy
                        .pinned
                        .insert(key.clone(), Target::Device(name_of(s, id)?));
                }
                RouteTarget::FollowDefault if dest == Destination::Unlink => {
                    after.policy.remembered.remove(key);
                    after.policy.previous.remove(key);
                }
                RouteTarget::FollowDefault => {}
            }
            for (&subject, _) in subjects.iter().filter(|(_, k)| *k == key) {
                if matches!(goal, RouteTarget::Link(_)) {
                    if let RouteTarget::Device(id) = before.targets[&subject] {
                        after
                            .policy
                            .previous
                            .entry(key.clone())
                            .or_insert(name_of(s, id)?);
                    }
                }
                after.targets.insert(subject, goal);
            }
        }
        if before == after {
            return Err(Failure::Unchanged);
        }
        let mut sinks = BTreeMap::new();
        for side in [&before, &after] {
            for id in std::iter::once(side.desktop.effective)
                .chain(side.desktop.configured)
                .chain(side.targets.values().filter_map(|t| match t {
                    RouteTarget::Device(id) => Some(*id),
                    RouteTarget::Link(n) => s.channel(*n),
                    RouteTarget::FollowDefault => None,
                }))
            {
                sinks.insert(name_of(s, id)?, Some(id));
            }
            // A default change also clears pins for applications without
            // streams. Undo must not bind those pins to replacement devices.
            for (key, pin) in &side.policy.pinned {
                if let Target::Device(name) = pin {
                    if switch_default || keys.contains(key) {
                        sinks.insert(name.clone(), saved_sink(s, name)?);
                    }
                }
            }
            for (key, name) in &side.policy.previous {
                if keys.contains(key)
                    && before.policy.previous.get(key) != after.policy.previous.get(key)
                {
                    sinks.insert(name.clone(), saved_sink(s, name)?);
                }
            }
        }
        Ok(Self {
            owner,
            generation: s.graph().status.generation,
            scope,
            keys,
            subjects,
            sinks,
            before,
            after,
        })
    }

    fn check_scope(&self, s: &RoutingSnapshot) -> Result<(), Failure> {
        if s.graph().status.generation != self.generation
            || subjects(s, &self.keys, self.scope)? != self.subjects
            || self
                .sinks
                .iter()
                .any(|(name, id)| saved_sink(s, name) != Ok(*id))
        {
            return Err(Failure::Stale);
        }
        Ok(())
    }

    fn restored(&self, s: &RoutingSnapshot, state: &State) -> bool {
        (!state.needs_studio(s) || s.graph().status.complete())
            && Desktop::read(s) == Ok(state.desktop)
            && state.targets.iter().all(|(&(node, serial), &goal)| {
                s.compare(node, serial, goal) == RouteMatch::Matched
            })
    }

    fn reverse(mut self, s: &RoutingSnapshot, policy: &Policy) -> Result<Self, Failure> {
        self.check_scope(s)?;
        if policy != &self.after.policy || !self.restored(s, &self.after) {
            return Err(Failure::Stale);
        }
        std::mem::swap(&mut self.before, &mut self.after);
        Ok(self)
    }
}

impl State {
    fn needs_studio(&self, s: &RoutingSnapshot) -> bool {
        s.channel(1) == Some(self.desktop.effective)
            || self
                .targets
                .values()
                .any(|t| matches!(t, RouteTarget::Link(_)))
    }
}

impl LinkService {
    pub fn map_origin(&self) -> &Origin {
        &self.map_origin
    }

    /// The caller must identify keys in the captured UI snapshot and validate
    /// the entire selection against this same routing observation first.
    pub fn begin_map_move(
        &mut self,
        snapshot: &RoutingSnapshot,
        keys: BTreeSet<String>,
        everything: bool,
        dest: Destination,
        deadline: Instant,
    ) -> Result<Change, Failure> {
        let plan = Change::prepare(
            self.map_owner.clone(),
            Policy::capture(self),
            snapshot,
            keys,
            everything,
            dest,
        )?;
        self.submit_move(plan, snapshot, deadline)
    }

    /// An explicit menu choice carries the complete inventory, possibly
    /// empty. The current default and ordinary drag rules are unchanged.
    pub fn begin_output_switch(
        &mut self,
        snapshot: &RoutingSnapshot,
        keys: BTreeSet<String>,
        dest: Destination,
        deadline: Instant,
    ) -> Result<Change, Failure> {
        let plan = Change::prepare_scoped(
            self.map_owner.clone(),
            Policy::capture(self),
            snapshot,
            keys,
            Scope::OutputMenu,
            dest,
        )?;
        self.submit_move(plan, snapshot, deadline)
    }

    fn submit_move(
        &mut self,
        plan: Change,
        snapshot: &RoutingSnapshot,
        deadline: Instant,
    ) -> Result<Change, Failure> {
        let ids = plan.subjects.keys().copied();
        if self.generation != Some(plan.generation)
            || self.map_origin.selected(ids.clone()) != Origin::capture(snapshot).selected(ids)
        {
            return Err(Failure::Stale);
        }
        self.submit_change(plan, snapshot, deadline)
    }

    pub fn begin_map_undo(
        &mut self,
        previous: Change,
        snapshot: &RoutingSnapshot,
        deadline: Instant,
    ) -> Result<Change, Failure> {
        if !Arc::ptr_eq(&previous.owner, &self.map_owner) {
            return Err(Failure::Stale);
        }
        let plan = previous.reverse(snapshot, &Policy::capture(self))?;
        self.submit_change(plan, snapshot, deadline)
    }

    fn submit_change(
        &mut self,
        plan: Change,
        snapshot: &RoutingSnapshot,
        deadline: Instant,
    ) -> Result<Change, Failure> {
        let target = &plan.after;
        if target.needs_studio(snapshot)
            && (!self.state.studio || !snapshot.graph().status.complete())
        {
            return Err(Failure::Unavailable);
        }
        let desktop = (plan.before.desktop.configured != target.desktop.configured)
            .then_some(target.desktop.configured);
        match self
            .bus
            .guarded_apply(snapshot, &target.targets, desktop, deadline)
        {
            Submission::Refused => Err(Failure::Stale),
            Submission::Expired => Err(Failure::Expired),
            Submission::Incomplete => {
                self.reconcile_incomplete(&plan);
                Err(Failure::Incomplete)
            }
            Submission::Submitted => Ok(plan),
        }
    }

    /// Reconcile a partial or timed-out batch without replaying it or
    /// treating an unconfirmed destination as a saved user preference.
    pub fn reconcile_incomplete(&mut self, change: &Change) {
        if !Arc::ptr_eq(&self.map_owner, &change.owner) {
            return;
        }
        if self.observe().is_ok() && change.before.desktop != change.after.desktop {
            if let Some(name) = &self.state.default_output {
                self.local = !super::is_linx_output(name);
                self.local_known = true;
                self.state.local_output = self.local;
            }
        }
        for id in change.subjects.keys() {
            self.handled.insert(*id);
            self.attempts.remove(id);
            self.wrote.remove(id);
            self.observed.remove(id);
        }
    }

    /// Adopt only a fully observed batch on the original connection. The
    /// worker persists configuration and publishes the view before replying.
    pub fn finish_map_change(
        &mut self,
        plan: &Change,
        snapshot: RoutingSnapshot,
    ) -> Result<bool, Failure> {
        if !Arc::ptr_eq(&plan.owner, &self.map_owner) || !plan.before.policy.current(self) {
            return Err(Failure::Stale);
        }
        plan.check_scope(&snapshot)?;
        if !plan.restored(&snapshot, &plan.after) {
            return Ok(false);
        }
        let policy = &plan.after.policy;
        self.remembered.clone_from(&policy.remembered);
        self.pinned.clone_from(&policy.pinned);
        self.released.clone_from(&policy.released);
        self.previous.clone_from(&policy.previous);
        self.local = policy.local;
        self.local_known = true;
        self.state.local_output = self.local;
        for key in &plan.keys {
            self.intent.remove(key);
        }
        self.map_origin = Origin::capture(&snapshot);
        self.observe_snapshot(snapshot.into_graph());
        for (&id, target) in &plan.after.targets {
            self.handled.insert(id);
            self.attempts.remove(&id);
            let channel = match target {
                RouteTarget::Link(n) => {
                    self.wrote.insert(id, *n);
                    *n
                }
                _ => {
                    self.wrote.remove(&id);
                    0
                }
            };
            self.observed.insert(id, channel);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
