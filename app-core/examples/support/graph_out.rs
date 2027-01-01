//! The plain lines `engine/report.blood` prints, for the Rust engine.
use beacn_link_protocol::{
    link_bus::{Snapshot, Stream, Transport},
    link_engine::App,
    Record,
};
use std::fmt::Write;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}
pub fn joined<T>(items: impl IntoIterator<Item = T>, f: impl Fn(T) -> String) -> String {
    items.into_iter().map(f).collect::<Vec<_>>().join(",")
}
#[allow(dead_code)]
pub fn records(r: &[Record]) -> String {
    joined(r, |r| format!("{}:{}", hex(&r.name), r.assignment.byte()))
}
fn dash<T: ToString>(n: Option<T>) -> String {
    n.map_or("-".into(), |n| n.to_string())
}
pub fn apps(a: &[App]) -> String {
    joined(a, |a| {
        format!(
            "{}:{}:{}:{}:{}:{}{}:{}:{}:{}:{}",
            hex(a.key.as_bytes()),
            hex(a.name.as_bytes()),
            hex(&a.wire_name),
            a.channel,
            dash(a.remembered),
            a.running as u8,
            a.mute as u8,
            dash(a.volume),
            hex(a.icon.as_bytes()),
            hex(a.binary.as_bytes()),
            a.streams.len(),
        )
    })
}
fn stream(s: &Stream) -> String {
    format!(
        "S {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
        s.node, s.serial, s.client, s.pid, s.running as u8, s.channel, s.movable as u8, s.target_channel,
        s.info as u8, hex(s.app.as_bytes()), hex(s.binary.as_bytes()), hex(s.media.as_bytes()),
        hex(s.node_name.as_bytes()), hex(s.icon.as_bytes()), dash(s.volume), s.mute as u8,
    )
}
/// A watcher can't see the card, transport or links that only the owner knows.
pub fn graph(g: &Snapshot, watching: bool) -> String {
    let words = |t: &Option<String>| t.as_ref().map_or("-".into(), |t| hex(t.as_bytes()));
    let transport = |t| match t {
        Transport::Off => 0,
        Transport::Starting => 1,
        Transport::Ready => 2,
        Transport::Running => 3,
        Transport::Error => 4,
    };
    let s = &g.status;
    let mut out = vec![format!("B {} {} {}", s.healthy as u8, s.metadata as u8, s.sinks_ready)];
    if !watching {
        let o = &s.link_out;
        out.push(format!("T {} {} {} {} {}", dash(s.card), transport(s.transport), s.bridge_links, s.generation, words(&s.error)));
        out.push(format!(
            "O {} {} {} {} {} {}",
            o.sources_ready, transport(o.transport), o.links, o.profile_owned as u8, hex(o.profile.as_bytes()), words(&o.error)
        ));
    }
    out.extend(s.levels.iter().map(|l| format!("L {} {} {}", l.known as u8, l.volume.to_bits(), l.mute as u8)));
    out.extend(g.streams.iter().map(stream));
    out.push(format!("D {} {}", words(&g.default_output), words(&g.configured_output)));
    out.extend(g.outputs.iter().map(|o| {
        format!(
            "U {} {} {} {} {} {} {} {} {} {}",
            o.node, o.serial, hex(o.name.as_bytes()), hex(o.description.as_bytes()), hex(o.icon.as_bytes()),
            hex(o.form_factor.as_bytes()), o.device, hex(o.device_description.as_bytes()),
            dash(o.volume.map(f32::to_bits)), o.mute as u8,
        )
    }));
    out.join(";")
}
