//! Read-only Sound Map identity and drop checks. The worker owns the IDs,
//! the monitor only renders them. Native changes require the separate
//! opt-in guarded worker path.
use super::{monitor::layout, LinkCommand, LinkService, LinkView, LinkWorker, Phase, CHANNELS};
use beacn_link_protocol::link_bus::Snapshot;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{mpsc, Arc},
};

type Object = (u32, u64);

mod observation;
pub use observation::RouteObservation;

#[cfg(any(feature = "perf-harness", feature = "blood-control"))]
mod levels;
#[cfg(any(feature = "perf-harness", feature = "blood-control"))]
mod output;

#[cfg(feature = "guarded-map")]
pub mod guarded;

#[cfg(feature = "perf-harness")]
pub mod trial;

#[derive(PartialEq, Eq)]
struct App {
    id: u32,
    streams: Vec<Object>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Output {
    id: u32,
    object: Object,
}

/// Index the worker's observations, including views skipped by the sender.
/// Cloning LinkView only clones the Arc. Graph identifiers stay in Rust.
#[derive(Default)]
pub(crate) struct Inventory {
    owner: Arc<()>,
    epoch: u64,
    generation: u64,
    next: u32,
    apps: BTreeMap<String, App>,
    outputs: BTreeMap<String, Output>,
    #[cfg(feature = "guarded-map")]
    pub(super) origin: beacn_link_protocol::link_engine::guarded::Origin,
    // An app can have multiple levels behind a single displayed value.
    #[cfg(feature = "blood-control")]
    pub(super) stream_levels: BTreeMap<Object, (u16, bool)>,
}

impl Inventory {
    #[cfg(feature = "guarded-map")]
    pub(super) fn observed_target(
        &self,
        key: &str,
    ) -> Option<beacn_link_protocol::link_bus::RouteTarget> {
        self.origin.observed_target(&self.apps.get(key)?.streams)
    }

    #[cfg(feature = "blood-control")]
    pub(super) fn levels_known(&self, key: &str) -> bool {
        self.apps.get(key).is_some_and(|app| {
            !app.streams.is_empty()
                && app
                    .streams
                    .iter()
                    .all(|id| self.stream_levels.contains_key(id))
        })
    }

    fn mint(&mut self) -> u32 {
        // Fail closed instead of reusing an ID after counter exhaustion.
        let Some(id) = self.next.checked_add(1) else {
            return 0;
        };
        self.next = id;
        id
    }

    pub(super) fn updated<'a>(
        &self,
        view: &LinkView,
        generation: u64,
        apps: impl IntoIterator<Item = (&'a str, Vec<Object>)>,
    ) -> Self {
        let same_graph = self.epoch == view.graph_epoch;
        let mut current = Self {
            owner: self.owner.clone(),
            epoch: view.graph_epoch,
            generation,
            next: self.next,
            apps: BTreeMap::new(),
            outputs: BTreeMap::new(),
            #[cfg(feature = "guarded-map")]
            origin: Default::default(),
            #[cfg(feature = "blood-control")]
            stream_levels: BTreeMap::new(),
        };
        if view.phase != Phase::Running {
            return current;
        }
        for (key, mut streams) in apps {
            streams.sort_unstable();
            let id = match self.apps.get(key) {
                Some(old) if same_graph && old.streams == streams => old.id,
                _ => current.mint(),
            };
            current.apps.insert(key.to_owned(), App { id, streams });
        }
        let mut seen = BTreeSet::new();
        for output in &view.outputs {
            let name = &output.name;
            if !seen.insert(name) {
                current.outputs.remove(name);
                continue;
            }
            let Some(object) = output.object else {
                continue;
            };
            if object.1 == 0 || name.is_empty() {
                continue;
            }
            let id = match self.outputs.get(name) {
                Some(old) if same_graph && old.object == object => old.id,
                _ => current.mint(),
            };
            current.outputs.insert(name.clone(), Output { id, object });
        }
        current
    }

    pub(super) fn row(&self, key: &str) -> u32 {
        self.apps.get(key).map_or(0, |app| app.id)
    }

    pub(super) fn output(&self, name: &str) -> u32 {
        self.outputs.get(name).map_or(0, |output| output.id)
    }
}

/// IDs are the opaque tokens in the displayed LXV2 packet. A selection is
/// always local to one page. Everything explicitly spans the whole inventory.
#[derive(Clone, Copy, Debug)]
pub enum Selection<'a> {
    Rows(&'a [u32]),
    Everything,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Unlink,
    Link(u8),
    Studio,
    Output(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Unavailable,
    StaleGraph,
    IncompleteInventory,
    StalePage,
    InvalidSelection,
    ChangedApps,
    InvalidTarget,
    ChangedOutput,
    ChangedPlacement,
    Expired,
    NothingToUndo,
    InvalidRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    rows: BTreeSet<u32>,
    outputs: BTreeSet<u32>,
}

/// Owner-created snapshot of a proposed move. The selection cannot be
/// extended after capture, and a successful check cannot be used to apply it.
#[derive(Clone, Debug)]
pub struct DropCheck {
    owner: Arc<()>,
    epoch: u64,
    generation: u64,
    page: usize,
    contents: Page,
    rows: BTreeSet<u32>,
    /// Freeze the intended return channels at grab. A later reassignment
    /// cannot redefine what a successful Studio return would mean.
    homes: BTreeMap<u32, u8>,
    #[cfg(feature = "guarded-map")]
    placement: guarded::Placement,
    #[cfg(feature = "blood-control")]
    output_menu: bool,
    everything: bool,
    destination: Destination,
}

impl LinkView {
    // Private routing state can change without changing the visible LXV2
    // labels, e.g. a pin to the same device as the effective default.
    #[cfg(feature = "blood-control")]
    pub(super) fn same_routes(&self, other: &Self) -> bool {
        self.phase == other.phase
            && self.guarded_undo == other.guarded_undo
            && self.graph_epoch == other.graph_epoch
            && Arc::ptr_eq(&self.map.owner, &other.map.owner)
            && self.map.epoch == other.map.epoch
            && self.map.generation == other.map.generation
            && self.map.origin == other.map.origin
            && self.map.apps == other.map.apps
            && self.map.outputs == other.map.outputs
            && self.default_output == other.default_output
            && self.local_output == other.local_output
            && self.apps.len() == other.apps.len()
            && self.apps.iter().zip(&other.apps).all(|(a, b)| {
                a.key == b.key
                    && a.channel == b.channel
                    && a.pinned == b.pinned
                    && a.remembered == b.remembered
            })
    }

    // The two transports validate their own magic, scope and revision.
    // Only the page, target and row decoding are shared.
    #[cfg(any(feature = "blood-control", feature = "perf-harness"))]
    fn capture_route_packet(&self, packet: &[u8]) -> Result<DropCheck, Rejection> {
        use Rejection::*;
        if packet.len() != 44 || packet[5] > 4 {
            return Err(InvalidRequest);
        }
        let tag = packet[4];
        let count = usize::from(packet[5]);
        let page = usize::from(packet[6]);
        let output = u32::from_le_bytes(packet[24..28].try_into().unwrap());
        let destination = match (tag, output) {
            (0, 0) => Destination::Unlink,
            (1..=4, 0) => Destination::Link(tag),
            (5, 1..) => Destination::Output(output),
            (7, 0) => Destination::Studio,
            _ => return Err(InvalidTarget),
        };
        let mut rows = [0; 4];
        for (row, bytes) in rows.iter_mut().zip(packet[28..].chunks_exact(4)) {
            *row = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        if rows[count..].iter().any(|id| *id != 0) {
            return Err(InvalidSelection);
        }
        let selection = if count == 0 {
            Selection::Everything
        } else {
            Selection::Rows(&rows[..count])
        };
        self.capture_map_drop(page, selection, destination)
    }

    fn map_page(&self, page: usize) -> Result<Page, Rejection> {
        if self.phase != Phase::Running {
            return Err(Rejection::Unavailable);
        }
        let layout = layout(self);
        if layout.truncated || self.map.apps.len() != self.apps.len() {
            return Err(Rejection::IncompleteInventory);
        }
        let bank = layout.banks.get(page).ok_or(Rejection::StalePage)?;
        let rows: BTreeSet<_> = bank
            .apps
            .iter()
            .map(|(app, _)| self.map.row(&app.key))
            .collect();
        if rows.contains(&0) || rows.len() != bank.apps.len() {
            return Err(Rejection::IncompleteInventory);
        }
        let outputs = bank
            .devices
            .iter()
            .map(|name| self.map.output(name))
            .collect();
        Ok(Page { rows, outputs })
    }

    /// Bind a proposed drop to the exact view that was displayed. Passing all
    /// four visible IDs is still a page selection, never an implicit "all".
    pub fn capture_map_drop(
        &self,
        page: usize,
        selection: Selection<'_>,
        destination: Destination,
    ) -> Result<DropCheck, Rejection> {
        self.capture_map_action(page, selection, destination, false)
    }

    // Only a dedicated output-menu request may change a default while
    // there are no apps. An empty drop never acquires that meaning.
    fn capture_map_action(
        &self,
        page: usize,
        selection: Selection<'_>,
        destination: Destination,
        output_menu: bool,
    ) -> Result<DropCheck, Rejection> {
        let contents = self.map_page(page)?;
        let rows: BTreeSet<_> = match selection {
            Selection::Rows(ids) => {
                if ids.is_empty() || ids.len() > contents.rows.len() {
                    return Err(Rejection::InvalidSelection);
                }
                let selected: BTreeSet<_> = ids.iter().copied().collect();
                if selected.len() != ids.len() || !selected.is_subset(&contents.rows) {
                    return Err(Rejection::InvalidSelection);
                }
                selected
            }
            Selection::Everything => {
                let all: BTreeSet<_> = self.map.apps.values().map(|app| app.id).collect();
                if (all.is_empty() && !output_menu)
                    || all.contains(&0)
                    || all.len() != self.apps.len()
                {
                    return Err(Rejection::IncompleteInventory);
                }
                all
            }
        };
        match destination {
            Destination::Output(id) if id == 0 || !contents.outputs.contains(&id) => {
                return Err(Rejection::InvalidTarget)
            }
            Destination::Link(n) if !(1..=CHANNELS).contains(&n) => {
                return Err(Rejection::InvalidTarget)
            }
            _ => {}
        }
        let mut homes = BTreeMap::new();
        if destination == Destination::Studio {
            for app in &self.apps {
                let row = self.map.row(&app.key);
                if rows.contains(&row) {
                    if let Some(home) = app.remembered {
                        if !(1..=CHANNELS).contains(&home) {
                            return Err(Rejection::InvalidTarget);
                        }
                        homes.insert(row, home);
                    }
                }
            }
        }
        Ok(DropCheck {
            owner: self.map.owner.clone(),
            epoch: self.graph_epoch,
            generation: self.map.generation,
            page,
            contents,
            #[cfg(feature = "guarded-map")]
            placement: guarded::Placement::capture(self, &rows),
            #[cfg(feature = "blood-control")]
            output_menu,
            rows,
            homes,
            everything: matches!(selection, Selection::Everything),
            destination,
        })
    }
}

impl LinkWorker {
    /// Queue a read-only check. A full queue fails immediately. One reply
    /// fits even when the UI doesn't poll until its next frame.
    pub fn check_map_drop(
        &self,
        check: DropCheck,
    ) -> Result<mpsc::Receiver<Result<usize, Rejection>>, String> {
        let (reply, result) = mpsc::sync_channel(1);
        self.send(LinkCommand::CheckMap(Box::new(check), reply))?;
        Ok(result)
    }
}

impl DropCheck {
    pub(super) fn validate(
        &self,
        current: &LinkView,
        service: &mut LinkService,
    ) -> Result<usize, Rejection> {
        let graph = service
            .routing_snapshot()
            .map_err(|_| Rejection::Unavailable)?;
        self.resolve(current, graph.graph())
    }

    // The cached view alone can be up to a worker tick old. Check its IDs
    // and the freshly sampled graph in the same worker turn. Return only a
    // count after validating the entire group, never a partially valid list.
    fn resolve(&self, current: &LinkView, graph: &Snapshot) -> Result<usize, Rejection> {
        self.resolve_view(current)?;
        self.resolve_graph(current, graph)
    }

    fn resolve_view(&self, current: &LinkView) -> Result<(), Rejection> {
        self.check_connection(current)?;
        if current.map_page(self.page)? != self.contents {
            return Err(Rejection::StalePage);
        }
        if self.destination == Destination::Studio {
            for app in &current.apps {
                let row = current.map.row(&app.key);
                if self.rows.contains(&row) && self.homes.get(&row).copied() != app.remembered {
                    return Err(Rejection::ChangedPlacement);
                }
            }
        }
        Ok(())
    }

    fn check_connection(&self, current: &LinkView) -> Result<(), Rejection> {
        let index = &current.map;
        if current.phase != Phase::Running {
            return Err(Rejection::Unavailable);
        }
        if !Arc::ptr_eq(&self.owner, &index.owner)
            || self.epoch != current.graph_epoch
            || self.epoch != index.epoch
            || self.generation != index.generation
        {
            return Err(Rejection::StaleGraph);
        }
        if matches!(self.destination, Destination::Studio | Destination::Link(_))
            && (!current.studio || !current.audio_ready)
        {
            return Err(Rejection::Unavailable);
        }
        Ok(())
    }

    fn resolve_graph(&self, current: &LinkView, graph: &Snapshot) -> Result<usize, Rejection> {
        if !graph.status.healthy || !graph.status.metadata {
            return Err(Rejection::Unavailable);
        }
        if self.generation != graph.status.generation {
            return Err(Rejection::StaleGraph);
        }
        let index = &current.map;
        match self.destination {
            Destination::Output(id) => {
                let (name, target) = index
                    .outputs
                    .iter()
                    .find(|(_, o)| o.id == id)
                    .ok_or(Rejection::ChangedOutput)?;
                let mut matches = graph.outputs.iter().filter(|o| &o.name == name);
                let output = matches.next().ok_or(Rejection::ChangedOutput)?;
                if matches.next().is_some() || (output.node, output.serial) != target.object {
                    return Err(Rejection::ChangedOutput);
                }
            }
            Destination::Link(_) | Destination::Studio => {
                if !graph.status.complete() {
                    return Err(Rejection::Unavailable);
                }
            }
            Destination::Unlink => {}
        }
        let mut live = BTreeMap::<String, Vec<Object>>::new();
        for stream in &graph.streams {
            let key = stream.app_key();
            if self.everything || self.rows.contains(&index.row(&key)) {
                if stream.serial == 0 || !stream.info || !stream.movable {
                    return Err(Rejection::ChangedApps);
                }
                live.entry(key)
                    .or_default()
                    .push((stream.node, stream.serial));
            }
        }
        if live.len() != self.rows.len() || (self.everything && index.apps.len() != self.rows.len())
        {
            return Err(Rejection::ChangedApps);
        }
        for (key, mut streams) in live {
            let app = index.apps.get(&key).ok_or(Rejection::ChangedApps)?;
            streams.sort_unstable();
            if !self.rows.contains(&app.id) || app.streams != streams {
                return Err(Rejection::ChangedApps);
            }
        }
        Ok(self.rows.len())
    }
}

#[cfg(test)]
mod tests;
