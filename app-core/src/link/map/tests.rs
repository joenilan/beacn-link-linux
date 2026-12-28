//! Synthetic views and graph snapshots only. Never start LinkService here.
use super::*;
use crate::link::monitor::tests::{sample, stamp};
use beacn_link_protocol::link_bus::{BusStatus, Output as Sink, Stream, Transport};
use Rejection::*;

fn graph(view: &LinkView) -> Snapshot {
    let mut graph = Snapshot {
        status: BusStatus {
            healthy: true,
            metadata: true,
            sinks_ready: 4,
            bridge_links: 8,
            transport: Transport::Running,
            generation: 77,
            ..Default::default()
        },
        ..Default::default()
    };
    for app in &view.apps {
        for &(node, serial) in &view.map.apps[&app.key].streams {
            graph.streams.push(Stream {
                node,
                serial,
                app: app.key.clone(),
                running: app.running,
                movable: true,
                info: true,
                ..Default::default()
            });
        }
    }
    for choice in &view.outputs {
        if let Some((node, serial)) = choice.object {
            graph.outputs.push(Sink {
                name: choice.name.clone(),
                description: choice.description.clone(),
                node,
                serial,
                ..Default::default()
            });
        }
    }
    graph
}

fn pair(view: &LinkView) -> DropCheck {
    let rows = [view.map.row("key-0"), view.map.row("key-1")];
    view.capture_map_drop(
        0,
        Selection::Rows(&rows),
        Destination::Output(view.map.output("Speakers")),
    )
    .unwrap()
}

#[test]
fn cosmetic_changes_and_reorder_keep_the_same_selection() {
    let mut view = sample();
    let check = pair(&view);
    view.apps.swap(0, 1);
    view.apps[0].volume = Some(460);
    view.apps[0].icon = "new-artwork".into();
    view.apps[1].name = "Updated name".into();
    view.outputs.swap(0, 1);
    view.outputs[1].description = "Renamed".into();
    stamp(&mut view);
    let mut fresh = graph(&view);
    fresh.streams.reverse();
    fresh.outputs.reverse();
    let before = fresh.clone();
    assert_eq!(check.resolve(&view, &fresh), Ok(2));
    assert_eq!(fresh, before);
}

#[test]
fn fresh_bus_catches_same_name_replacement_between_release_and_worker_tick() {
    let view = sample();
    let check = pair(&view);
    let mut fresh = graph(&view);
    let original = fresh.outputs[0].clone();
    fresh.outputs[0].serial += 1000;
    assert_eq!(check.resolve(&view, &fresh), Err(ChangedOutput));
    fresh.outputs.push(original);
    assert_eq!(check.resolve(&view, &fresh), Err(ChangedOutput));
    fresh.outputs.retain(|o| o.name != "Speakers");
    assert_eq!(check.resolve(&view, &fresh), Err(ChangedOutput));
}

#[test]
fn any_missing_replaced_unknown_or_fixed_stream_rejects_the_whole_group() {
    let view = sample();
    let check = pair(&view);
    for mode in 0..6 {
        let mut fresh = graph(&view);
        match mode {
            0 => {
                fresh.streams.remove(1);
            }
            1 => fresh.streams[1].serial += 100,
            2 => fresh.streams[1].serial = 0,
            3 => fresh.streams[1].info = false,
            4 => fresh.streams[1].movable = false,
            _ => {
                let mut extra = fresh.streams[1].clone();
                extra.node += 100;
                extra.serial += 100;
                fresh.streams.push(extra);
            }
        }
        assert_eq!(check.resolve(&view, &fresh), Err(ChangedApps));
    }
}

#[test]
fn stream_order_is_irrelevant_but_a_new_instance_renews_the_row_token() {
    let mut v = sample();
    let update = |view: &mut LinkView, streams: Vec<Object>| {
        view.map = Arc::new(view.map.updated(
            view,
            77,
            view.apps.iter().map(|a| {
                let objects = if a.key == "key-0" {
                    streams.clone()
                } else {
                    view.map.apps[&a.key].streams.clone()
                };
                (a.key.as_str(), objects)
            }),
        ));
    };
    update(&mut v, vec![(50, 200), (51, 201)]);
    let check = pair(&v);
    let id = v.map.row("key-0");
    update(&mut v, vec![(51, 201), (50, 200)]);
    assert_eq!(v.map.row("key-0"), id);
    assert_eq!(check.resolve(&v, &graph(&v)), Ok(2));
    update(&mut v, vec![(50, 200), (51, 202)]);
    assert_ne!(v.map.row("key-0"), id);
    assert_eq!(check.resolve(&v, &graph(&v)), Err(StalePage));
}

#[test]
fn different_worker_reconnect_pause_or_sink_recreation_invalidates_the_check() {
    let mut v = sample();
    let check = pair(&v);
    let other = sample();
    assert_eq!(check.resolve(&other, &graph(&other)), Err(StaleGraph));
    let mut fresh = graph(&v);
    fresh.status.generation += 1;
    assert_eq!(check.resolve(&v, &fresh), Err(StaleGraph));
    fresh.status.healthy = false;
    assert_eq!(check.resolve(&v, &fresh), Err(Unavailable));
    v.phase = Phase::Paused;
    assert_eq!(check.resolve(&v, &graph(&v)), Err(Unavailable));
    v.phase = Phase::Running;
    v.graph_epoch += 1;
    stamp(&mut v);
    assert_eq!(check.resolve(&v, &graph(&v)), Err(StaleGraph));
}

#[test]
fn page_selection_cannot_spill_and_everything_includes_inactive_offscreen_rows() {
    let view = sample();
    let first: Vec<_> = view.apps[..4]
        .iter()
        .map(|a| view.map.row(&a.key))
        .collect();
    let page = view
        .capture_map_drop(0, Selection::Rows(&first), Destination::Link(4))
        .unwrap();
    let all = view
        .capture_map_drop(1, Selection::Everything, Destination::Studio)
        .unwrap();
    let mut fresh = graph(&view);
    assert_eq!(page.resolve(&view, &fresh), Ok(4));
    assert_eq!(all.resolve(&view, &fresh), Ok(7));
    // The first row is invisible on the page where Everything was grabbed.
    // A same-key stream replacement there must still cancel the drop.
    let mut replaced = fresh.clone();
    replaced.streams[0].serial += 1000;
    assert_eq!(all.resolve(&view, &replaced), Err(ChangedApps));
    let mut extra = fresh.streams.pop().unwrap();
    assert!(!extra.running);
    assert_eq!(page.resolve(&view, &fresh), Ok(4));
    assert_eq!(all.resolve(&view, &fresh), Err(ChangedApps));
    fresh.streams.push(extra.clone());
    extra.app = "late arrival".into();
    extra.node += 100;
    extra.serial += 100;
    fresh.streams.push(extra);
    assert_eq!(all.resolve(&view, &fresh), Err(ChangedApps));
    fresh.status.transport = Transport::Off;
    assert_eq!(page.resolve(&view, &fresh), Err(Unavailable));
}

#[cfg(feature = "perf-harness")]
#[test]
fn synthetic_worker_replies_without_a_graph_or_a_view_change() {
    use std::time::Duration;

    let worker = LinkWorker::synthetic(sample());
    let view = worker.view_arc();
    let reply = worker.check_map_drop(pair(&view)).unwrap();
    assert_eq!(
        reply.recv_timeout(Duration::from_secs(2)).unwrap(),
        Err(Unavailable)
    );
    let observed = worker.observe_map_drop(pair(&view)).unwrap();
    assert_eq!(
        observed.recv_timeout(Duration::from_secs(2)).unwrap(),
        Err(Unavailable)
    );
    #[cfg(feature = "guarded-map")]
    for (id, result) in [
        (1, worker.request_map_move(1, pair(&view))),
        (2, worker.request_map_undo(2, 1)),
    ] {
        assert_eq!(
            result
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .unwrap(),
            guarded::Receipt {
                id,
                status: guarded::Status::Rejected(Unavailable),
                undo: None
            },
        );
    }
    assert!(Arc::ptr_eq(&view, &worker.view_arc()));
}

#[test]
fn invalid_selections_unknown_targets_and_cross_page_moves_fail_before_queueing() {
    let mut v = sample();
    let id = v.map.row("key-0");
    let other = v.map.row("key-6");
    for rows in [vec![], vec![0], vec![id, id], vec![id, other]] {
        assert_eq!(
            v.capture_map_drop(0, Selection::Rows(&rows), Destination::Unlink)
                .unwrap_err(),
            InvalidSelection
        );
    }
    for destination in [
        Destination::Link(0),
        Destination::Link(5),
        Destination::Output(0),
        Destination::Output(v.map.output("Headset")),
    ] {
        assert_eq!(
            v.capture_map_drop(0, Selection::Everything, destination)
                .unwrap_err(),
            InvalidTarget
        );
    }
    assert_eq!(
        v.capture_map_drop(2, Selection::Everything, Destination::Unlink)
            .unwrap_err(),
        StalePage
    );
    let check = pair(&v);
    v.apps.swap(0, 4);
    stamp(&mut v);
    assert_eq!(check.resolve(&v, &graph(&v)), Err(StalePage));
}

#[test]
fn truncated_inventory_cannot_become_a_partial_everything_or_group_move() {
    let mut v = sample();
    let check = pair(&v);
    for i in v.apps.len()..257 {
        let mut app = v.apps[0].clone();
        app.key = format!("key-{i}");
        v.apps.push(app);
    }
    stamp(&mut v);
    assert_eq!(check.resolve(&v, &graph(&v)), Err(IncompleteInventory));
    assert_eq!(
        v.capture_map_drop(0, Selection::Everything, Destination::Unlink)
            .unwrap_err(),
        IncompleteInventory
    );
}

mod observation {
    use super::*;
    use beacn_link_protocol::link_bus::{RouteMatch, RoutingSnapshot};
    use std::fmt::Write;

    fn view() -> LinkView {
        let mut v = sample();
        v.outputs[0].object = Some((80, 1080));
        stamp(&mut v);
        v
    }

    fn hex(name: &str) -> String {
        name.bytes().map(|b| format!("{b:02x}")).collect()
    }

    // 41..44 are owned channels, 80 is Speakers. Zero means absent.
    fn endpoint(node: u32) -> String {
        if node == 0 {
            "0\t0\t0".into()
        } else {
            format!("1\t{node}\t{}", 1000 + node)
        }
    }

    fn routes(v: &LinkView, default: &str, state: impl Fn(u32) -> (u32, u32)) -> RoutingSnapshot {
        let mut data = format!("bus\t1\t1\t4\t2\t3\t8\t77\t\ndefault\t{}\t\n", hex(default));
        for node in [41, 42, 43, 44, 80] {
            let name = if node == 80 {
                "Speakers".to_string()
            } else {
                writeln!(data, "owned\t{}\t{node}\t{}", node - 40, node + 1000).unwrap();
                format!("linx_link_in_{}", node - 40)
            };
            writeln!(
                data,
                "output\t{node}\t{}\t{}\t41\t\t\t0\t\t-1\t0",
                node + 1000,
                hex(&name)
            )
            .unwrap();
        }
        for stream in graph(v).streams {
            let (target, linked) = state(stream.node);
            writeln!(
                data,
                "stream\t{}\t{}\t1\t1\t{}\t0\t0\t0\t1\t{}\t\t\t\t\t-1\t0",
                stream.node,
                stream.serial,
                if stream.running { 3 } else { 2 },
                hex(&stream.app)
            )
            .unwrap();
            writeln!(
                data,
                "route\t{}\t{}\t{}\t{}",
                stream.node,
                stream.serial,
                endpoint(target),
                endpoint(linked)
            )
            .unwrap();
        }
        RoutingSnapshot::parse(&data).unwrap()
    }

    #[cfg(feature = "guarded-map")]
    #[test]
    fn a_fresh_pin_to_the_same_output_invalidates_the_captured_gesture() {
        use beacn_link_protocol::link_engine::guarded::Origin;
        let mut v = view();
        v.local_output = true;
        v.default_output = Some("Speakers".into());
        let before = routes(&v, "Speakers", |_| (0, 80));
        Arc::get_mut(&mut v.map).unwrap().origin = Origin::capture(&before);
        let check = pair(&v);
        assert!(check.intent(&v, &before).is_ok());
        let other = routes(&v, "Speakers", |n| if n == 16 { (42, 42) } else { (0, 80) });
        assert!(check.intent(&v, &other).is_ok());
        let after = routes(&v, "Speakers", |n| if n == 11 { (80, 80) } else { (0, 80) });
        assert_eq!(check.intent(&v, &after), Err(ChangedPlacement));
        Arc::get_mut(&mut v.map).unwrap().origin = Origin::capture(&after);
        assert_eq!(check.intent(&v, &after), Err(ChangedPlacement));
    }

    #[test]
    fn a_group_requires_every_stream_even_if_one_app_has_several() {
        let mut v = view();
        v.map = Arc::new(v.map.updated(
            &v,
            77,
            v.apps.iter().map(|app| {
                let mut objects = v.map.apps[&app.key].streams.clone();
                if app.key == "key-0" {
                    objects.push((70, 170));
                }
                (app.key.as_str(), objects)
            }),
        ));
        let check = pair(&v);
        let partial = routes(
            &v,
            "Speakers",
            |node| if node == 70 { (80, 0) } else { (80, 80) },
        );
        let result = check.observe(&v, &partial).unwrap();
        assert_eq!(
            (result.apps, result.matched, result.awaiting_links),
            (2, 2, 1)
        );
        assert!(!result.all_matched());
        let following = routes(&v, "Speakers", |_| (0, 80));
        assert_eq!(check.observe(&v, &following).unwrap().different, 3);
        let complete = routes(&v, "Speakers", |_| (80, 80));
        assert!(check.observe(&v, &complete).unwrap().all_matched());
    }

    #[test]
    fn changing_the_default_requires_match_even_if_every_stream_agrees() {
        let v = view();
        let all = v
            .capture_map_drop(0, Selection::Everything, Destination::Link(4))
            .unwrap();
        let old = routes(&v, "Speakers", |_| (44, 44));
        let report = all.observe(&v, &old).unwrap();
        assert_eq!(report.matched, 7);
        assert_eq!(report.desktop_default, Some(RouteMatch::Different));
        assert!(!report.all_matched());
        let new = routes(&v, "linx_link_in_1", |_| (44, 44));
        assert!(all.observe(&v, &new).unwrap().all_matched());

        let local = v
            .capture_map_drop(
                0,
                Selection::Everything,
                Destination::Output(v.map.output("Speakers")),
            )
            .unwrap();
        let follows = routes(&v, "Speakers", |_| (0, 80));
        assert!(local.observe(&v, &follows).unwrap().all_matched());
        let pinned = routes(&v, "Speakers", |_| (80, 80));
        assert_eq!(local.observe(&v, &pinned).unwrap().different, 7);
        let unlink = v
            .capture_map_drop(1, Selection::Everything, Destination::Unlink)
            .unwrap();
        let unlinked = unlink.observe(&v, &follows).unwrap();
        assert!(unlinked.all_matched());
        assert_eq!(unlinked.desktop_default, None);
    }

    #[test]
    fn studio_uses_captured_homes_and_distinguishes_the_unassigned_case() {
        let mut v = view();
        v.apps[0].remembered = None;
        let selected = v
            .capture_map_drop(
                0,
                Selection::Rows(&[v.map.row("key-0")]),
                Destination::Studio,
            )
            .unwrap();
        let everything = v
            .capture_map_drop(1, Selection::Everything, Destination::Studio)
            .unwrap();
        let home = routes(&v, "linx_link_in_1", |node| {
            let n = 41 + (node - 10) % 4;
            if node == 10 {
                (0, 41)
            } else {
                (n, n)
            }
        });
        assert!(everything.observe(&v, &home).unwrap().all_matched());
        assert_eq!(selected.observe(&v, &home).unwrap().different, 1);
        let assigned = routes(&v, "linx_link_in_1", |_| (41, 41));
        assert!(selected.observe(&v, &assigned).unwrap().all_matched());
        v.apps[1].remembered = Some(4);
        assert_eq!(everything.resolve(&v, home.graph()), Err(ChangedPlacement));
        let reassigned = routes(&v, "linx_link_in_1", |node| {
            let n = if node == 11 { 44 } else { 41 + (node - 10) % 4 };
            if node == 10 {
                (0, 41)
            } else {
                (n, n)
            }
        });
        assert_eq!(everything.observe(&v, &reassigned).unwrap().different, 1);
    }

    #[test]
    fn after_repagination_check_instances_instead_of_previous_slots() {
        let mut v = view();
        let check = pair(&v);
        v.apps.swap(0, 4);
        stamp(&mut v);
        let new = routes(&v, "Speakers", |_| (80, 80));
        assert_eq!(check.resolve(&v, new.graph()), Err(StalePage));
        assert!(check.observe(&v, &new).unwrap().all_matched());
        v.outputs[0].object = Some((80, 9999));
        stamp(&mut v);
        assert_eq!(check.observe(&v, &new), Err(ChangedOutput));
        v.graph_epoch += 1;
        stamp(&mut v);
        assert_eq!(check.observe(&v, &new), Err(StaleGraph));
    }
}
