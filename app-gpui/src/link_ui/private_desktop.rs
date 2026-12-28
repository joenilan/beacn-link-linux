//! Only the isolated M6 runner launches this test. Secondary processes use
//! the actual instance lock and protocol and can never become audio owners.
use crate::single_instance::{Claim, claim};
use beacn_linx_core::link::{LinkWorker, synthetic_fixture};
use std::env::var;

#[test]
#[ignore = "requires check-focus.sh --primary with a private compositor, tray and portal"]
fn graphical_primary() {
    crate::perf_harness::require_private_session().unwrap();
    assert_eq!(var("LINX_PRIVATE_DESKTOP_TEST").as_deref(), Ok("1"));
    assert_eq!(var("WAYLAND_DISPLAY").as_deref(), Ok("linx-private-focus"));
    assert_eq!(var("LINX_WAYLAND_ACTIVATION").as_deref(), Ok("1"));
    if let Ok(monitor) = var("LINX_BLOOD_MONITOR") {
        assert_eq!(monitor, var("LINX_BLOOD_CONTROL").unwrap());
    }
    assert_eq!(var("HOME"), var("XDG_RUNTIME_DIR"));
    let mode = var("LINX_TEST_LAUNCH").unwrap();
    let (primary, hidden, map) = match mode.as_str() {
        "login" => (true, true, false),
        "console" | "unowned" => (true, false, false),
        "hidden" => (false, true, false),
        "show" => (false, false, false),
        "map" => (false, false, true),
        _ => panic!("unknown private launch"),
    };
    match claim(hidden, map).unwrap() {
        Claim::Primary(instance) if primary => {
            assert!(var("XDG_ACTIVATION_TOKEN").is_err());
            // Exercise the failed single-instance gate without starting a
            // second worker or touching another session's instance lock.
            let instance = (mode != "unowned").then_some(instance);
            let desktop = super::use_blood_desktop(instance.as_ref());
            super::run_primary(hidden, map, vec![], instance, desktop, None, |cx| {
                // The dedicated settings test uses the real persistence path
                // inside its disposable, network-isolated desktop.
                let settings_test = var("LINX_PRIVATE_SETTINGS_TEST").as_deref() == Ok("1");
                let updates = if settings_test {
                    assert_eq!(var("HOME").as_deref(), Ok("/run/linx"));
                    assert!(!std::path::Path::new("/run/user").exists());
                    assert!(!std::path::Path::new("/dev/snd").exists());
                    crate::updates::Updates::load()
                } else {
                    crate::updates::Updates::isolated()
                };
                // KWin's scripting API lists regular windows but can omit
                // layers. Pair primary ownership with real keyboard events.
                cx.spawn(async move |cx| {
                    let mut previous = None;
                    let mut last_settings = None;
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(30))
                            .await;
                        let state = cx.update(|cx| {
                            let core = cx.global::<super::LinkCore>();
                            if settings_test {
                                let (mode, phase, _) = core.updates.settings_status();
                                let settings = (core.worker.view_arc().auto_connect, mode, phase.clone());
                                if last_settings.as_ref() != Some(&settings) {
                                    eprintln!("Private settings {settings:?}");
                                    last_settings = Some(settings);
                                }
                            }
                            (
                                core.worker.blood_console_ready(),
                                core.worker.blood_map_active(),
                                core.map_window.is_some() || core.map_opening.is_some(),
                            )
                        });
                        if previous != Some(state) {
                            eprintln!("Private desktop {state:?}");
                            previous = Some(state);
                        }
                    }
                })
                .detach();
                (
                    LinkWorker::synthetic(synthetic_fixture(16, true)),
                    updates,
                )
            });
        }
        Claim::Running(result) if !primary => result.unwrap(),
        _ => panic!("unexpected primary ownership"),
    }
}
