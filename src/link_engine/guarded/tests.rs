//! In-memory registry records. These tests never open a bus or a Studio.
use super::*;
use std::fmt::Write;

mod levels;
mod outputs;

fn sink(node: u32) -> SinkId {
    SinkId {
        node,
        serial: 1000 + u64::from(node),
    }
}

fn name(node: u32) -> String {
    match node {
        0 => String::new(),
        41..=44 => format!("linx_link_in_{}", node - 40),
        80 => "Speakers".into(),
        81 => "Headset".into(),
        82 => "Dock".into(),
        _ => unreachable!(),
    }
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn endpoint(node: u32) -> String {
    if node == 0 {
        "0\t0\t0".into()
    } else {
        format!("1\t{node}\t{}", sink(node).serial)
    }
}

fn records(default: u32, configured: u32, routes: [(u32, u32); 3]) -> String {
    let mut raw = format!(
        "bus\t1\t1\t4\t2\t3\t8\t77\t\ndefault\t{}\t{}\n",
        hex(&name(default)),
        hex(&name(configured))
    );
    for node in [41, 42, 43, 44, 80, 81, 82] {
        let id = sink(node);
        if node < 80 {
            writeln!(raw, "owned\t{}\t{node}\t{}", node - 40, id.serial).unwrap();
        }
        writeln!(
            raw,
            "output\t{node}\t{}\t{}\t41\t\t\t0\t\t-1\t0",
            id.serial,
            hex(&name(node))
        )
        .unwrap();
    }
    for ((node, key, state), (target, linked)) in
        [(10, "Music", 3), (11, "Music", 3), (12, "Game", 2)]
            .into_iter()
            .zip(routes)
    {
        let serial = node + 100;
        writeln!(
            raw,
            "stream\t{node}\t{serial}\t1\t1\t{state}\t0\t0\t0\t1\t{}\t\t\t\t\t-1\t0",
            hex(key)
        )
        .unwrap();
        writeln!(
            raw,
            "route\t{node}\t{serial}\t{}\t{}",
            endpoint(target),
            endpoint(linked)
        )
        .unwrap();
    }
    raw
}

fn prior() -> RoutingSnapshot {
    RoutingSnapshot::parse(&records(80, 0, [(0, 80), (81, 81), (0, 80)])).unwrap()
}

fn policy() -> Policy {
    Policy {
        local: true,
        remembered: [("Music".into(), 3)].into(),
        pinned: [("Closed".into(), Target::Device(name(82)))].into(),
        released: ["Older".into()].into(),
        previous: [("Music".into(), name(81))].into(),
    }
}

fn plan(s: &RoutingSnapshot, all: bool, goal: Destination) -> Result<Change, Failure> {
    let mut keys = BTreeSet::from(["Music".into()]);
    if all {
        keys.insert("Game".into());
    }
    Change::prepare(Arc::new(()), policy(), s, keys, all, goal)
}

#[test]
fn everything_undo_restores_automatic_default_distinct_streams_and_closed_pins() {
    let before = prior();
    let move_all = plan(&before, true, Destination::Device(sink(81))).unwrap();
    assert!(move_all.after.policy.pinned.is_empty());
    assert_eq!(
        move_all.after.policy.released,
        BTreeSet::from(["Older".into(), "Closed".into()])
    );
    assert_eq!(move_all.after.policy.remembered, policy().remembered);
    assert_eq!(move_all.after.targets.len(), 3);
    assert!(move_all
        .after
        .targets
        .values()
        .all(|&t| t == RouteTarget::FollowDefault));
    let applied = RoutingSnapshot::parse(&records(81, 81, [(0, 81); 3])).unwrap();
    let current = move_all.after.policy.clone();
    let undo = move_all.reverse(&applied, &current).unwrap();
    assert_eq!(undo.after.policy, policy());
    assert_eq!(undo.after.desktop.configured, None);
    assert_eq!(undo.after.targets[&(10, 110)], RouteTarget::FollowDefault);
    assert_eq!(
        undo.after.targets[&(11, 111)],
        RouteTarget::Device(sink(81))
    );
    assert!(undo.restored(&before, &undo.after));
    let pinned_default =
        RoutingSnapshot::parse(&records(80, 80, [(0, 80), (81, 81), (0, 80)])).unwrap();
    assert!(!undo.restored(&pinned_default, &undo.after));
}

#[test]
fn changed_graph_policy_or_replaced_closed_pin_cannot_be_undone() {
    let good = records(81, 81, [(0, 81); 3]);
    let applied = RoutingSnapshot::parse(&good).unwrap();
    for changed in [
        good.replace("82\t1082", "82\t9082"),
        good.replace("81\t1081", "81\t9081"),
        good.replace("10\t110", "10\t910"),
        good.replace("8\t77\t", "8\t78\t"),
        good.replace("bus\t1\t1", "bus\t1\t0"),
        good.replace(&hex("Game"), &hex("Replacement")),
        records(80, 80, [(0, 80); 3]),
        records(81, 81, [(0, 81), (42, 42), (0, 81)]),
        records(81, 81, [(0, 81), (0, 0), (0, 81)]),
        records(81, 81, [(0, 81), (0, 80), (0, 81)]),
    ] {
        let m = plan(&prior(), true, Destination::Device(sink(81))).unwrap();
        let current = m.after.policy.clone();
        let changed = RoutingSnapshot::parse(&changed).unwrap();
        assert!(m.reverse(&changed, &current).is_err());
    }
    let m = plan(&prior(), true, Destination::Device(sink(81))).unwrap();
    let mut newer = m.after.policy.clone();
    newer.remembered.insert("Music".into(), 4);
    assert!(matches!(m.reverse(&applied, &newer), Err(Failure::Stale)));
}

#[test]
fn studio_and_unlink_preserve_the_intended_scope() {
    let s = prior();
    let all = plan(&s, true, Destination::Studio).unwrap();
    assert_eq!(all.after.desktop.effective, sink(41));
    assert!(!all.after.policy.local);
    assert_eq!(all.after.targets[&(10, 110)], RouteTarget::Link(3));
    assert_eq!(all.after.targets[&(12, 112)], RouteTarget::FollowDefault);
    let subset = Change::prepare(
        Arc::new(()),
        policy(),
        &s,
        ["Game".into()].into(),
        false,
        Destination::Studio,
    )
    .unwrap();
    assert_eq!(subset.after.targets[&(12, 112)], RouteTarget::Link(1));
    assert_eq!(subset.after.policy.pinned["Game"], Target::Channel(1));
    assert_eq!(subset.before.desktop, subset.after.desktop);
    let unlink = plan(&s, false, Destination::Unlink).unwrap();
    assert_eq!(unlink.before.desktop, unlink.after.desktop);
    assert!(unlink.after.policy.remembered.is_empty());
    assert!(unlink.after.policy.previous.is_empty());
    assert_eq!(unlink.after.policy.pinned, policy().pinned);
    assert_eq!(unlink.after.targets.len(), 2);
    for n in 1..=4 {
        let link = plan(&s, false, Destination::Link(n)).unwrap();
        assert_eq!(link.after.policy.pinned["Music"], Target::Channel(n));
        assert_eq!(link.after.policy.remembered["Music"], n);
        let target = 40 + u32::from(n);
        let raw = records(80, 0, [(target, target), (target, target), (0, 80)]);
        let settled = RoutingSnapshot::parse(&raw).unwrap();
        assert!(link.restored(&settled, &link.after));
        let broken = RoutingSnapshot::parse(&raw.replace("3\t8\t77", "3\t6\t77")).unwrap();
        assert!(!link.restored(&broken, &link.after));
    }
}

#[test]
fn reject_invalid_baselines_and_avoid_accidental_default_pins() {
    let goal = Destination::Device(sink(81));
    for bad in [
        records(80, 81, [(0, 80); 3]),
        records(80, 0, [(0, 80), (81, 80), (0, 80)]),
        records(80, 0, [(0, 80), (81, 0), (0, 80)]),
    ] {
        assert!(matches!(
            plan(&RoutingSnapshot::parse(&bad).unwrap(), true, goal),
            Err(Failure::Stale)
        ));
    }
    let idle = RoutingSnapshot::parse(&records(80, 0, [(0, 80), (0, 80), (0, 0)])).unwrap();
    assert!(plan(&idle, true, goal).is_ok());
    assert!(matches!(
        plan(&idle, false, Destination::Device(sink(80))),
        Err(Failure::Unchanged)
    ));
    assert!(matches!(
        plan(&idle, true, Destination::Device(sink(41))),
        Err(Failure::Stale)
    ));
    assert!(matches!(
        plan(&idle, false, Destination::Link(5)),
        Err(Failure::Unavailable)
    ));
}

#[test]
fn badge_requires_one_settled_destination_for_the_entire_app() {
    let observed = |routes| {
        let graph = RoutingSnapshot::parse(&records(80, 0, routes)).unwrap();
        Origin::capture(&graph).observed_target(&[(10, 110), (11, 111)])
    };
    assert_eq!(
        observed([(0, 80), (80, 80), (81, 81)]),
        Some(RouteTarget::Device(sink(80)))
    );
    assert_eq!(
        observed([(43, 43), (43, 43), (81, 81)]),
        Some(RouteTarget::Link(3))
    );
    for second in [(81, 81), (80, 81), (80, 0)] {
        assert_eq!(observed([(0, 80), second, (81, 81)]), None);
    }
    let graph = RoutingSnapshot::parse(&records(80, 0, [(80, 80); 3])).unwrap();
    let origin = Origin::capture(&graph);
    assert_eq!(origin.observed_target(&[]), None);
    assert_eq!(origin.observed_target(&[(10, 110), (11, 911)]), None);
}

#[test]
fn origin_tracks_only_selected_streams_but_includes_default_and_pin_identity() {
    let group = |raw: &str| {
        Origin::capture(&RoutingSnapshot::parse(raw).unwrap())
            .selected([(10, 110), (11, 111)].into_iter())
    };
    let before = group(&records(80, 0, [(0, 80), (81, 81), (0, 80)]));
    assert_eq!(
        before,
        group(&records(80, 0, [(0, 80), (81, 81), (42, 42)]))
    );
    assert_ne!(
        before,
        group(&records(80, 0, [(80, 80), (81, 81), (0, 80)]))
    );
    assert_ne!(
        before,
        group(&records(80, 80, [(0, 80), (81, 81), (0, 80)]))
    );
    assert_ne!(
        before,
        group(&records(80, 0, [(0, 80), (81, 81), (0, 80)]).replace("81\t1081", "81\t9081"))
    );
}
