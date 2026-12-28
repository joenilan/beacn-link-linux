use super::*;
use RouteMatch::*;
use RouteTarget::*;

const BASE: &str = concat!(
    "bus\t1\t1\t4\t2\t3\t8\t77\t\n",
    "default\t6c6f63616c\t6f74686572\n",
    "output\t20\t200\t6c6f63616c\t41\t\t\t0\t\t-1\t0\n",
    "output\t21\t201\t6f74686572\t42\t\t\t0\t\t-1\t0\n",
    "stream\t10\t100\t1\t1\t3\t0\t0\t0\t1\t41\t\t\t\t\t-1\t0\n",
);
const LOCAL: SinkId = SinkId {
    node: 20,
    serial: 200,
};
const EXPLICIT: &str = "route\t10\t100\t1\t20\t200\t1\t20\t200\n";
const DEFAULT: &str = "route\t10\t100\t0\t0\t0\t1\t20\t200\n";

fn read(record: &str) -> RoutingSnapshot {
    RoutingSnapshot::parse(&format!("{BASE}{record}")).unwrap()
}

#[test]
fn pinning_the_effective_default_and_following_it_are_different() {
    let direct = read(EXPLICIT);
    let follows = read(DEFAULT);
    assert_eq!(direct.effective_default(), Some(LOCAL));
    assert_eq!(direct.graph().configured_output.as_deref(), Some("other"));
    assert_eq!(direct.compare(10, 100, Device(LOCAL)), Matched);
    assert_eq!(direct.compare(10, 100, FollowDefault), Different);
    assert_eq!(follows.compare(10, 100, FollowDefault), Matched);
    assert_eq!(follows.compare(10, 100, Device(LOCAL)), Different);
    assert_eq!(direct.compare(10, 101, Device(LOCAL)), Unknown);
    assert_eq!(
        direct.compare(
            10,
            100,
            Device(SinkId {
                node: 20,
                serial: 999
            })
        ),
        Unknown
    );
}

#[test]
fn links_and_metadata_must_agree_on_a_unique_current_sink() {
    for (record, result) in [
        ("route\t10\t100\t1\t20\t200\t0\t0\t0\n", AwaitingLinks),
        ("route\t10\t100\t1\t20\t200\t1\t21\t201\n", Different),
        ("route\t10\t100\t1\t21\t201\t1\t20\t200\n", Different),
        ("route\t10\t100\t1\t20\t200\t2\t0\t0\n", Unknown),
        ("route\t10\t100\t2\t0\t0\t1\t20\t200\n", Unknown),
        ("route\t10\t100\t1\t20\t200\t1\t20\t999\n", Unknown),
    ] {
        assert_eq!(read(record).compare(10, 100, Device(LOCAL)), result);
    }
    let duplicate = read(&format!(
        "{DEFAULT}output\t99\t999\t6c6f63616c\t43\t\t\t0\t\t-1\t0\n"
    ));
    assert_eq!(duplicate.compare(10, 100, FollowDefault), Unknown);
    let offline =
        RoutingSnapshot::parse(&format!("{BASE}{DEFAULT}").replace("bus\t1\t1", "bus\t1\t0"))
            .unwrap();
    assert_eq!(offline.compare(10, 100, FollowDefault), Unknown);
}

#[test]
fn link_channels_require_an_owned_instance() {
    assert_eq!(read(EXPLICIT).compare(10, 100, Link(3)), Unknown);
    let owned = read(&format!("{EXPLICIT}owned\t3\t20\t200\n"));
    assert_eq!(owned.compare(10, 100, Link(3)), Matched);
    for n in [0, 1, 2, 4, 5] {
        assert_eq!(owned.compare(10, 100, Link(n)), Unknown);
    }
    assert_eq!(
        read(&format!("{EXPLICIT}owned\t3\t20\t999\n")).channel(3),
        None
    );
}

#[test]
fn reject_partial_or_ambiguous_routing_records_and_keep_basic_snapshots_separate() {
    assert!(super::super::parse(BASE).is_ok());
    assert!(super::super::parse(&format!("{BASE}{DEFAULT}")).is_err());
    for extra in [
        "",
        "route\t10\t101\t0\t0\t0\t0\t0\t0\n",
        "route\t10\t100\t0\t20\t200\t0\t0\t0\n",
        "route\t10\t100\t1\t20\t0\t0\t0\t0\n",
        "route\t10\t100\t0\t0\t0\t9\t0\t0\n",
        "route\t10\t100\t0\t0\t0\t1\t20\n",
    ] {
        assert!(RoutingSnapshot::parse(&format!("{BASE}{extra}")).is_err());
    }
    for extra in [
        EXPLICIT,
        "owned\t0\t20\t200\n",
        "owned\t5\t20\t200\n",
        "owned\t1\t20\t200\nowned\t2\t20\t200\n",
        "default\t\t\n",
    ] {
        assert!(RoutingSnapshot::parse(&format!("{BASE}{DEFAULT}{extra}")).is_err());
    }
}

#[cfg(feature = "native-test-faults")]
mod native {
    use super::*;
    use std::ffi::{c_char, c_int, CStr};

    unsafe extern "C" {
        fn lb_test_routing_snapshot(
            scenario: *const c_char,
            out: *mut c_char,
            size: usize,
        ) -> c_int;
    }

    fn raw(scenario: &CStr) -> String {
        let mut buf = [0u8; 4096];
        let status = unsafe {
            lb_test_routing_snapshot(scenario.as_ptr(), buf.as_mut_ptr().cast(), buf.len())
        };
        assert_eq!(status, 0);
        CStr::from_bytes_until_nul(&buf)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[cfg(feature = "guarded-map")]
    #[test]
    fn native_batch_checks_every_member_before_the_first_emit_and_never_retries() {
        assert_eq!(raw(c"guard-valid"), "0 2 [TD]");
        assert_eq!(raw(c"guard-cosmetic"), "0 2 [TD]");
        assert_eq!(raw(c"guard-clear"), "0 2 [UA]");
        assert_eq!(raw(c"guard-expired"), "-3 0 []");
        for case in [
            c"guard-stream",
            c"guard-replaced",
            c"guard-channel",
            c"guard-second",
            c"guard-late",
            c"guard-desktop",
            c"guard-invalid",
            c"guard-rename",
            c"guard-rebound",
        ] {
            assert_eq!(raw(case), "-1 0 []", "{case:?}");
        }
        assert_eq!(raw(c"guard-partial"), "-2 2 [T]");
    }

    #[cfg(feature = "guarded-map")]
    #[test]
    fn empty_menu_sets_or_clears_only_the_default_and_refuses_a_new_stream() {
        assert_eq!(raw(c"guard-menu"), "0 1 [D]");
        assert_eq!(raw(c"guard-menu-clear"), "0 1 [A]");
        assert_eq!(raw(c"guard-menu-arrival"), "-1 0 []");
    }

    #[cfg(feature = "guarded-map")]
    #[test]
    fn native_level_batch_records_stream_local_and_owned_send_updates() {
        assert_eq!(raw(c"level-stream"), "0 1 [S]");
        assert_eq!(raw(c"level-local"), "0 1 [L]");
        assert_eq!(raw(c"level-send"), "0 1 [C]");
        assert_eq!(raw(c"level-mute"), "0 1 [S]");
        assert_eq!(raw(c"level-partial"), "-2 2 [S]");
    }

    #[cfg(feature = "guarded-map")]
    #[test]
    fn native_level_batch_rejects_stale_or_invalid_members_before_emission() {
        for case in [
            c"level-replaced",
            c"level-wrong-default",
            c"level-malformed",
            c"level-invalid-second",
            c"level-duplicate",
            c"level-late",
            c"level-invalid-controls",
            c"level-missing-proxy",
        ] {
            assert_eq!(raw(case), "-1 0 []", "{case:?}");
        }
        assert_eq!(raw(c"level-expired"), "-3 0 []");
    }

    #[test]
    fn native_writer_distinguishes_real_sink_links_from_taps_and_metadata() {
        let snapshot = |case: &CStr| RoutingSnapshot::parse(&raw(case)).unwrap();
        for case in [c"explicit", c"name"] {
            assert_eq!(snapshot(case).compare(10, 100, Device(LOCAL)), Matched);
            assert_eq!(snapshot(case).compare(10, 100, FollowDefault), Different);
        }
        for case in [c"follow", c"cleared"] {
            assert_eq!(snapshot(case).compare(10, 100, FollowDefault), Matched);
        }
        for case in [
            c"legacy",
            c"oversize",
            c"duplicate",
            c"split",
            c"one-side",
            c"stale-port",
            c"property",
            c"incomplete",
            c"replaced",
        ] {
            assert_eq!(
                snapshot(case).compare(10, 100, Device(LOCAL)),
                Unknown,
                "{case:?}"
            );
            assert_eq!(
                snapshot(case).compare(10, 100, FollowDefault),
                Unknown,
                "{case:?}"
            );
        }
        assert_eq!(
            snapshot(c"pending").compare(10, 100, Device(LOCAL)),
            AwaitingLinks
        );
        assert_eq!(
            snapshot(c"disagree").compare(10, 100, Device(LOCAL)),
            Different
        );
        assert_eq!(snapshot(c"owned").compare(10, 100, Link(3)), Matched);
        let ordinary = super::super::super::parse(&raw(c"ordinary")).unwrap();
        assert_eq!(&ordinary, snapshot(c"explicit").graph());
    }
}
