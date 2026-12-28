//! On-demand evidence from a single locked copy of the registry and metadata.
//! A target says what was requested. A link says where the graph connects.
//! Neither establishes audible playback or ownership of an external object.
use super::{int, parse_records, Output, Snapshot, CHANNELS};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkId {
    pub node: u32,
    pub serial: u64,
}

impl From<&Output> for SinkId {
    fn from(output: &Output) -> Self {
        Self {
            node: output.node,
            serial: output.serial,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteTarget {
    FollowDefault,
    Device(SinkId),
    Link(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteMatch {
    Matched,
    /// Requested metadata is in place, but no sink link is visible yet.
    AwaitingLinks,
    /// At least one observed endpoint disagrees with the request.
    Different,
    /// Incomplete or ambiguous evidence. Never treat this as a default route.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Absent,
    Sink(SinkId),
    Unknown,
}

impl Endpoint {
    fn parse(fields: &[&str]) -> Result<Self, String> {
        let id = SinkId {
            node: int(fields[1])?,
            serial: int(fields[2])?,
        };
        match (fields[0], id.node, id.serial) {
            ("0", 0, 0) => Ok(Self::Absent),
            ("1", 1.., 1..) => Ok(Self::Sink(id)),
            ("2", 0, 0) => Ok(Self::Unknown),
            _ => Err("Invalid route endpoint.".into()),
        }
    }
}

#[derive(Debug)]
struct StreamRoute {
    target: Endpoint,
    linked: Endpoint,
}

#[derive(Default, Debug)]
pub(super) struct Evidence {
    channels: [Option<SinkId>; CHANNELS],
    streams: BTreeMap<(u32, u64), StreamRoute>,
}

impl Evidence {
    pub(super) fn record(&mut self, fields: &[&str]) -> Result<(), String> {
        match (fields[0], fields.len()) {
            ("owned", 4) => {
                let channel: usize = int(fields[1])?;
                let id = SinkId {
                    node: int(fields[2])?,
                    serial: int(fields[3])?,
                };
                if !(1..=CHANNELS).contains(&channel)
                    || id.node == 0
                    || id.serial == 0
                    || self.channels[channel - 1].is_some()
                    || self
                        .channels
                        .iter()
                        .flatten()
                        .any(|s| s.node == id.node || s.serial == id.serial)
                {
                    return Err("Invalid owned Link sink.".into());
                }
                self.channels[channel - 1] = Some(id);
            }
            ("route", 9) => {
                let subject = (int(fields[1])?, int(fields[2])?);
                let route = StreamRoute {
                    target: Endpoint::parse(&fields[3..6])?,
                    linked: Endpoint::parse(&fields[6..9])?,
                };
                if self.streams.insert(subject, route).is_some() {
                    return Err("Duplicate stream route.".into());
                }
            }
            _ => return Err("Malformed routing evidence.".into()),
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct RoutingSnapshot {
    graph: Snapshot,
    evidence: Evidence,
    #[cfg(feature = "guarded-map")]
    pub(super) encoded: Box<str>,
}

impl RoutingSnapshot {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut evidence = Evidence::default();
        let graph = parse_records(raw, Some(&mut evidence))?;
        let mut nodes = BTreeSet::new();
        if graph.streams.len() != evidence.streams.len()
            || graph.streams.iter().any(|s| {
                !nodes.insert(s.node) || !evidence.streams.contains_key(&(s.node, s.serial))
            })
        {
            return Err("Stream and route identities disagree.".into());
        }
        Ok(Self {
            graph,
            evidence,
            #[cfg(feature = "guarded-map")]
            encoded: raw.into(),
        })
    }

    pub fn graph(&self) -> &Snapshot {
        &self.graph
    }

    #[cfg(feature = "guarded-map")]
    pub(crate) fn into_graph(self) -> Snapshot {
        self.graph
    }

    fn known(&self, id: SinkId) -> bool {
        if id.node == 0 || id.serial == 0 {
            return false;
        }
        let mut matches = self
            .graph
            .outputs
            .iter()
            .filter(|o| o.node == id.node || o.serial == id.serial);
        matches.next().is_some_and(|o| SinkId::from(o) == id) && matches.next().is_none()
    }

    /// Resolve the effective desktop default, never the possibly disconnected
    /// device still remembered in default.configured.audio.sink.
    pub fn effective_default(&self) -> Option<SinkId> {
        let name = self.graph.default_output.as_deref()?;
        self.named_sink(name)
    }

    pub(crate) fn named_sink(&self, name: &str) -> Option<SinkId> {
        let mut outputs = self.graph.outputs.iter().filter(|o| o.name == name);
        let id = SinkId::from(outputs.next()?);
        (outputs.next().is_none() && self.known(id)).then_some(id)
    }

    #[cfg(feature = "guarded-map")]
    pub(crate) fn explicit_target(&self, subject: (u32, u64)) -> Option<RouteTarget> {
        match self.evidence.streams.get(&subject)?.target {
            Endpoint::Absent => Some(RouteTarget::FollowDefault),
            Endpoint::Sink(id) if self.known(id) => {
                let channel = (1..=CHANNELS as u8).find(|&n| self.channel(n) == Some(id));
                Some(channel.map_or(RouteTarget::Device(id), RouteTarget::Link))
            }
            _ => None,
        }
    }

    /// The native owner supplies this mapping from bound proxies. A name
    /// resembling linx_link_in_N cannot establish a channel identity.
    pub fn channel(&self, channel: u8) -> Option<SinkId> {
        let id = self
            .evidence
            .channels
            .get(usize::from(channel.checked_sub(1)?))?
            .as_ref()?;
        self.known(*id).then_some(*id)
    }

    pub fn compare(&self, node: u32, serial: u64, expected: RouteTarget) -> RouteMatch {
        use RouteMatch::*;
        if !self.graph.status.healthy || !self.graph.status.metadata || node == 0 || serial == 0 {
            return Unknown;
        }
        let Some(route) = self.evidence.streams.get(&(node, serial)) else {
            return Unknown;
        };
        let destination = match expected {
            RouteTarget::FollowDefault => self.effective_default(),
            RouteTarget::Device(id) => self.known(id).then_some(id),
            RouteTarget::Link(n) => self.channel(n),
        };
        let Some(sink) = destination else {
            return Unknown;
        };
        let target = if expected == RouteTarget::FollowDefault {
            Endpoint::Absent
        } else {
            Endpoint::Sink(sink)
        };
        for endpoint in [route.target, route.linked] {
            match endpoint {
                Endpoint::Unknown => return Unknown,
                Endpoint::Sink(id) if !self.known(id) => return Unknown,
                _ => {}
            }
        }
        if route.target != target {
            return Different;
        }
        match route.linked {
            Endpoint::Absent => AwaitingLinks,
            Endpoint::Sink(id) if id == sink => Matched,
            Endpoint::Sink(_) => Different,
            Endpoint::Unknown => Unknown,
        }
    }
}

#[cfg(test)]
mod tests;
