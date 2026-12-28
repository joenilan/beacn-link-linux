//! On-demand graph comparison only. The UI never receives node IDs, serials
//! or a permission to write. A matching graph does not prove who changed it.
use super::{Destination, DropCheck, LinkCommand, LinkView, LinkWorker, Rejection};
use beacn_link_protocol::link_bus::{RouteMatch, RouteTarget, RoutingSnapshot, SinkId};
use std::sync::mpsc;

/// Stream counts are separate from the application count. One browser can
/// have several active or paused streams, all of which must agree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RouteObservation {
    pub apps: usize,
    pub matched: usize,
    pub awaiting_links: usize,
    pub different: usize,
    pub unknown: usize,
    /// Only a move that changes the desktop default requests this check.
    pub desktop_default: Option<RouteMatch>,
}

impl RouteObservation {
    pub fn all_matched(&self) -> bool {
        self.apps > 0
            && self.matched >= self.apps
            && self.awaiting_links == 0
            && self.different == 0
            && self.unknown == 0
            && self
                .desktop_default
                .is_none_or(|status| status == RouteMatch::Matched)
    }
}

impl LinkWorker {
    /// Read a fresh native snapshot on the existing worker. No routing,
    /// maintenance or preference writes are requested by this operation.
    pub fn observe_map_drop(
        &self,
        check: DropCheck,
    ) -> Result<mpsc::Receiver<Result<RouteObservation, Rejection>>, String> {
        let (reply, result) = mpsc::sync_channel(1);
        self.send(LinkCommand::ObserveMap(Box::new(check), reply))?;
        Ok(result)
    }
}

impl DropCheck {
    pub(in crate::link) fn observe(
        &self,
        current: &LinkView,
        routing: &RoutingSnapshot,
    ) -> Result<RouteObservation, Rejection> {
        // An actual move can repaginate the map. Keep the original set of
        // rows and recheck every instance without requiring the old layout.
        self.check_connection(current)?;
        let graph = routing.graph();
        let apps = self.resolve_graph(current, graph)?;
        let device = if let Destination::Output(id) = self.destination {
            let target = current
                .map
                .outputs
                .values()
                .find(|o| o.id == id)
                .ok_or(Rejection::ChangedOutput)?;
            Some(SinkId {
                node: target.object.0,
                serial: target.object.1,
            })
        } else {
            None
        };
        let mut result = RouteObservation {
            apps,
            ..Default::default()
        };
        if self.everything && self.destination != Destination::Unlink {
            // LinkService uses its first owned sink as the Studio default,
            // independently of the Link In selected for each application.
            let expected = device.or_else(|| routing.channel(1));
            result.desktop_default = Some(match (expected, routing.effective_default()) {
                (Some(wanted), Some(actual)) if actual == wanted => RouteMatch::Matched,
                (Some(_), Some(_)) => RouteMatch::Different,
                _ => RouteMatch::Unknown,
            });
        }

        for stream in &graph.streams {
            let row = current.map.row(&stream.app_key());
            if !self.rows.contains(&row) {
                continue;
            }
            let expected = match self.destination {
                Destination::Unlink => RouteTarget::FollowDefault,
                Destination::Output(_) if self.everything => RouteTarget::FollowDefault,
                Destination::Output(_) => {
                    RouteTarget::Device(device.ok_or(Rejection::ChangedOutput)?)
                }
                Destination::Link(n) => RouteTarget::Link(n),
                Destination::Studio => match self.homes.get(&row) {
                    Some(&n) => RouteTarget::Link(n),
                    None if self.everything => RouteTarget::FollowDefault,
                    None => RouteTarget::Link(1),
                },
            };
            match routing.compare(stream.node, stream.serial, expected) {
                RouteMatch::Matched => result.matched += 1,
                RouteMatch::AwaitingLinks => result.awaiting_links += 1,
                RouteMatch::Different => result.different += 1,
                RouteMatch::Unknown => result.unknown += 1,
            }
        }
        Ok(result)
    }
}
