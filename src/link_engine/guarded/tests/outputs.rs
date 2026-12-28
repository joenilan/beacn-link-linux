use super::*;

fn empty(default: u32, configured: u32) -> RoutingSnapshot {
    let text = records(default, configured, [(0, default); 3]);
    RoutingSnapshot::parse(text.split_once("stream\t").unwrap().0).unwrap()
}

fn switch(s: &RoutingSnapshot, dest: Destination) -> Result<Change, Failure> {
    Change::prepare_scoped(
        Arc::new(()),
        policy(),
        s,
        BTreeSet::new(),
        Scope::OutputMenu,
        dest,
    )
}

#[test]
fn only_the_explicit_output_menu_can_switch_an_empty_desktop() {
    let desktop = empty(80, 0);
    for all in [true, false] {
        assert!(Change::prepare(
            Arc::new(()),
            policy(),
            &desktop,
            BTreeSet::new(),
            all,
            Destination::Device(sink(81))
        )
        .is_err());
    }
    for dest in [
        Destination::Unlink,
        Destination::Link(1),
        Destination::Device(sink(80)),
    ] {
        assert!(switch(&desktop, dest).is_err());
    }
    for (destination, expected) in [
        (Destination::Device(sink(81)), 81),
        (Destination::Studio, 41),
    ] {
        let change = switch(&desktop, destination).unwrap();
        assert!(change.subjects.is_empty() && change.after.targets.is_empty());
        assert_eq!(change.after.desktop.effective, sink(expected));
        assert_eq!(change.after.desktop.configured, Some(sink(expected)));
        assert_eq!(change.after.policy.local, expected != 41);
        assert!(change.after.policy.released.contains("Closed"));
        assert!(!change.restored(&empty(80, expected), &change.after));
        let observed = empty(expected, expected);
        assert!(change.restored(&observed, &change.after));
        let current = change.after.policy.clone();
        let reverse = change.reverse(&observed, &current).unwrap();
        assert_eq!(reverse.after.policy, policy());
        assert_eq!(reverse.after.desktop.configured, None);
        assert!(reverse.restored(&desktop, &reverse.after));
    }
}

#[test]
fn empty_switch_loses_authority_when_an_app_arrives_or_a_device_is_replaced() {
    let initial = empty(80, 80);
    let target = Destination::Device(sink(81));
    assert!(switch(&prior(), target).is_err());
    for raw in [
        records(81, 81, [(0, 81); 3]),
        records(81, 81, [(0, 81); 3])
            .split_once("stream\t")
            .unwrap()
            .0
            .replace("81\t1081", "81\t8081"),
        records(81, 81, [(0, 81); 3])
            .split_once("stream\t")
            .unwrap()
            .0
            .replace("82\t1082", "82\t8082"),
    ] {
        let change = switch(&initial, target).unwrap();
        let newer = RoutingSnapshot::parse(&raw).unwrap();
        let current = change.after.policy.clone();
        assert!(change.check_scope(&newer).is_err());
        assert!(change.reverse(&newer, &current).is_err());
    }
}

#[test]
fn populated_menu_preserves_the_same_undo_information_as_everything() {
    let before = prior();
    for dest in [Destination::Device(sink(81)), Destination::Studio] {
        let drop = plan(&before, true, dest).unwrap();
        let menu = Change::prepare_scoped(
            Arc::new(()),
            policy(),
            &before,
            drop.keys.clone(),
            Scope::OutputMenu,
            dest,
        )
        .unwrap();
        assert_eq!(menu.before, drop.before);
        assert_eq!(menu.after, drop.after);
        assert_eq!(menu.sinks, drop.sinks);
        assert_eq!(menu.subjects, drop.subjects);
    }
}
