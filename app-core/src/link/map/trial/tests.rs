use super::*;
use crate::link::monitor::tests::{sample, stamp};

fn fixture() -> LinkView {
    let mut v = sample();
    v.default_output = Some(crate::link::LINX_OUTPUT.to_owned());
    v.apps[3].channel = 0;
    v.apps[5].channel = 0;
    v
}

fn drop_action(v: &LinkView, all: bool, dest: Destination) -> Action {
    let ids = [v.map.row("key-0"), v.map.row("key-1")];
    let selection = if all {
        Selection::Everything
    } else {
        Selection::Rows(&ids)
    };
    let check = v.capture_map_drop(0, selection, dest).unwrap();
    Action::Drop(Move::capture(v, check).unwrap())
}

fn request(id: u64, action: Action) -> Request {
    Request {
        id,
        action,
        expires: Instant::now() + DEADLINE,
        reply: mpsc::sync_channel(1).0,
    }
}

fn run(session: &mut Session, v: &mut LinkView, id: u64, action: Action) -> Receipt {
    session.execute(&request(id, action), v, Instant::now())
}

#[test]
fn selected_apps_can_move_and_return_home_without_changing_the_default() {
    let mut v = fixture();
    let mut s = Session::default();
    v.apps[1].remembered = None;
    let default = v.default_output.clone();
    let move_to_device = drop_action(&v, false, Destination::Output(v.map.output("Speakers")));
    assert_eq!(
        run(&mut s, &mut v, 1, move_to_device).outcome,
        Outcome::Confirmed
    );
    assert_eq!(v.apps[0].pinned, Some(Target::Device("Speakers".into())));
    assert_eq!(v.apps[0].remembered, Some(1));
    assert_eq!(v.default_output, default);
    let home = drop_action(&v, false, Destination::Studio);
    assert_eq!(run(&mut s, &mut v, 2, home).outcome, Outcome::Confirmed);
    assert_eq!(v.apps[0].channel, 1);
    assert_eq!(v.apps[1].remembered, Some(1));
    let unlink = drop_action(&v, false, Destination::Unlink);
    assert_eq!(run(&mut s, &mut v, 3, unlink).outcome, Outcome::Confirmed);
    assert!(v.apps[..2]
        .iter()
        .all(|a| a.remembered.is_none() && a.pinned.is_none() && a.channel == 0));
    assert_eq!(v.apps[2].channel, 3);
    assert_eq!(v.default_output, default);
}

#[test]
fn everything_includes_other_pages_and_undo_restores_pins_and_default() {
    let mut v = fixture();
    let before = v.clone();
    let mut s = Session::default();
    let local = drop_action(&v, true, Destination::Output(v.map.output("Speakers")));
    let moved = run(&mut s, &mut v, 1, local);
    assert_eq!(moved.undo, Some(1));
    assert!(v.local_output && v.apps.iter().all(|a| a.pinned.is_none() && a.channel == 0));
    assert_eq!(v.default_output.as_deref(), Some("Speakers"));
    assert_eq!(v.apps[6].remembered, Some(3));
    assert_eq!(
        run(&mut s, &mut v, 2, Action::Undo(1)).outcome,
        Outcome::Confirmed
    );
    assert_eq!(v.apps, before.apps);
    assert_eq!(v.default_output, before.default_output);
    assert!(!v.local_output);
    assert_eq!(
        run(&mut s, &mut v, 3, Action::Undo(1)).outcome,
        Outcome::Rejected(NothingToUndo)
    );
}

#[test]
fn local_mode_preserves_channel_pins_and_studio_all_leaves_unassigned_apps_free() {
    let mut v = fixture();
    let mut s = Session::default();
    v.apps[6].remembered = None;
    let local = drop_action(&v, true, Destination::Output(v.map.output("Speakers")));
    run(&mut s, &mut v, 1, local);
    let same = drop_action(&v, false, Destination::Output(v.map.output("Speakers")));
    assert_eq!(run(&mut s, &mut v, 2, same).outcome, Outcome::Unchanged);
    assert!(v.apps[0].pinned.is_none());
    let featured = drop_action(&v, false, Destination::Link(4));
    run(&mut s, &mut v, 3, featured);
    assert_eq!(v.apps[0].pinned, Some(Target::Channel(4)));
    assert!(v.local_output);
    let home = drop_action(&v, true, Destination::Studio);
    run(&mut s, &mut v, 4, home);
    assert!(!v.local_output);
    assert_eq!(v.apps[0].channel, 4);
    assert_eq!(v.apps[2].channel, 3);
    assert_eq!(v.apps[6].remembered, None);
    assert_eq!(v.apps[6].channel, 0);
    for channel in 1..=4 {
        let all = drop_action(&v, true, Destination::Link(channel));
        run(&mut s, &mut v, 4 + u64::from(channel), all);
        assert!(v
            .apps
            .iter()
            .all(|a| a.channel == channel && a.remembered == Some(channel)));
    }
    let free = drop_action(&v, true, Destination::Unlink);
    run(&mut s, &mut v, 9, free);
    assert!(v
        .apps
        .iter()
        .all(|a| a.remembered.is_none() && a.channel == 0));
    assert!(!v.local_output);
}

#[test]
fn stale_undo_never_overwrites_a_new_assignment_output_or_reconnection() {
    for case in 0..6 {
        let mut v = fixture();
        let mut s = Session::default();
        let action = drop_action(&v, true, Destination::Link(2));
        run(&mut s, &mut v, 1, action);
        match case {
            0 => v.apps[6].remembered = Some(4),
            1 => v.default_output = Some("HDMI".into()),
            2 => v.outputs[0].object = Some((12, 9345)), // old pin, same name
            3 => v.graph_epoch += 1,
            4 => {
                v.apps.pop();
            }
            _ => v.phase = Phase::Paused,
        }
        stamp(&mut v);
        let before = v.clone();
        let result = run(&mut s, &mut v, 2, Action::Undo(1));
        assert!(matches!(result.outcome, Outcome::Rejected(_)));
        assert_eq!(result.undo, None);
        assert_eq!(v.apps, before.apps);
        assert_eq!(v.default_output, before.default_output);
    }
}

#[test]
fn partial_move_and_partial_restore_report_the_observed_state_without_replaying() {
    for undo in [false, true] {
        let mut v = fixture();
        let mut s = Session::default();
        let action = drop_action(&v, false, Destination::Link(4));
        let pending = if undo {
            run(&mut s, &mut v, 1, action);
            request(2, Action::Undo(1))
        } else {
            request(1, action)
        };
        let result = s.run(&pending, &mut v, Instant::now(), |v, routes| {
            let missed = v.apps[1].clone();
            apply_fixture(v, routes);
            v.apps[1] = missed;
        });
        assert_eq!(result.outcome, Outcome::Incomplete);
        assert_eq!(result.undo, None);
        assert_eq!(v.apps[0].channel, if undo { 1 } else { 4 });
        assert_eq!(v.apps[1].channel, if undo { 4 } else { 2 });
        assert_eq!(
            s.execute(&pending, &mut v, Instant::now()).outcome,
            Outcome::Rejected(InvalidRequest)
        );
    }
}

#[test]
fn timeout_reassignment_and_old_undo_id_are_rejected_before_application() {
    let mut v = fixture();
    let mut s = Session::default();
    let pending = request(1, drop_action(&v, false, Destination::Link(4)));
    assert_eq!(
        s.execute(&pending, &mut v, pending.expires).outcome,
        Outcome::Rejected(Expired)
    );
    assert_eq!(v.apps[0].channel, 1);
    let stale = drop_action(&v, false, Destination::Link(4));
    v.apps[1].remembered = Some(3);
    assert_eq!(
        run(&mut s, &mut v, 2, stale).outcome,
        Outcome::Rejected(ChangedPlacement)
    );
    let fresh = drop_action(&v, false, Destination::Link(4));
    run(&mut s, &mut v, 3, fresh);
    let noop = drop_action(&v, false, Destination::Link(4));
    assert_eq!(run(&mut s, &mut v, 4, noop).outcome, Outcome::Unchanged);
    assert_eq!(run(&mut s, &mut v, 5, Action::Undo(2)).undo, Some(3));
    assert_eq!(
        run(&mut s, &mut v, 6, Action::Undo(3)).outcome,
        Outcome::Confirmed
    );
    assert_eq!(v.apps[1].remembered, Some(3));
}

fn packet(id: u64, tag: u8, reference: u64) -> [u8; 44] {
    let mut bytes = [0; 44];
    bytes[..4].copy_from_slice(b"LXM1");
    bytes[4] = tag;
    bytes[8..16].copy_from_slice(&id.to_le_bytes());
    bytes[16..24].copy_from_slice(&reference.to_le_bytes());
    bytes
}

#[test]
fn driver_uses_real_worker_queue_and_published_revision_for_move_and_undo() {
    let mut trial = Trial::new(fixture());
    let initial = trial.frame(Instant::now()).to_vec();
    let mut row = packet(1, 4, 1);
    row[5] = 1;
    row[28..32].copy_from_slice(&initial[316..320]);
    let moved = trial.request(&row).unwrap();
    assert_eq!(&moved[..5], b"LXR1\0");
    assert_eq!(moved[8], 1);
    assert_eq!(moved[16], 2);
    assert_eq!(moved[24], 1);
    assert_eq!(trial.frame(Instant::now())[312], 4);
    assert!(trial.request(&row).is_none());
    row[8] = 2;
    assert_eq!(trial.request(&row).unwrap()[4], 2); // stale pre-move view
    let undo = trial.request(&packet(3, 8, 1)).unwrap();
    assert_eq!(undo[4], 0);
    assert_eq!(undo[16], 3);
    assert_eq!(undo[24], 0);
    assert_eq!(&initial[216..], &trial.frame(Instant::now())[216..]);
}

#[test]
fn picker_move_uses_the_filtered_rows_source_page_even_for_an_idle_app() {
    let mut trial = Trial::new(fixture());
    let before = trial.frame(Instant::now()).to_vec();
    // The editor is the last app on the second LXV2 page. A one-result
    // filter must never turn that choice into the first row on page zero.
    let editor = 216 + 512 + 96 + 2 * 104;
    assert_eq!(&before[editor + 8..editor + 14], b"Editor");
    assert_eq!(before[editor + 1] & 2, 0);
    let mut select = packet(1, 4, 1);
    select[5] = 1;
    select[28..32].copy_from_slice(&before[editor + 4..editor + 8]);
    assert_eq!(trial.request(&select).unwrap()[4], 2);
    assert_eq!(before, trial.frame(Instant::now()));
    select[8] = 2;
    select[6] = 1;
    let reply = trial.request(&select).unwrap();
    assert_eq!((reply[4], reply[24]), (0, 2));
    let after = trial.frame(Instant::now());
    assert_eq!(after[editor], 4);
    assert_eq!(&after[216..editor], &before[216..editor]);
    assert_eq!(trial.request(&packet(3, 8, 2)).unwrap()[4], 0);
    assert_eq!(&before[216..], &trial.frame(Instant::now())[216..]);
}

fn device_packet(id: u64, tag: u8, frame: &[u8], page: u8, slot: usize) -> [u8; 44] {
    let reference = u64::from_le_bytes(frame[208..216].try_into().unwrap());
    let mut request = packet(id, tag, reference);
    request[6] = page;
    let start = 216 + 512 * usize::from(page) + 48 * slot + 44;
    request[24..28].copy_from_slice(&frame[start..start + 4]);
    request
}

#[test]
fn hidden_outputs_round_trip_by_private_name_without_changing_routes() {
    let mut v = fixture();
    v.outputs[1].description = "Speakers".into();
    let mut trial = Trial::new(v.clone());
    let before = trial.frame(Instant::now()).to_vec();
    let hide = device_packet(1, 9, &before, 0, 0);
    let reply = trial.request(&hide).unwrap();
    assert_eq!((reply[4], reply[16], reply[24]), (0, 2, 0));
    let mut expected = before.clone();
    expected[208] = 2;
    expected[258] = 2;
    assert_eq!(trial.frame(Instant::now()), expected);
    let saved = trial.saved_visibility();
    assert_eq!(
        crate::link::parse_hidden(&saved),
        std::collections::BTreeSet::from(["Speakers".to_owned()])
    );
    // Both the old visible snapshot and a fresh but hidden row are invalid.
    for (id, frame) in [(2, &before), (3, &expected)] {
        let switch = device_packet(id, 13, frame, 0, 0);
        assert_eq!(trial.request(&switch).unwrap()[4], 2);
    }
    let mut reopened = Trial::with_saved_visibility(v, &saved);
    expected[208] = 1;
    assert_eq!(reopened.frame(Instant::now()), expected);
    let show = device_packet(4, 10, trial.frame(Instant::now()), 0, 0);
    let reply = trial.request(&show).unwrap();
    assert_eq!((reply[4], reply[16]), (0, 3));
    assert_eq!(&trial.frame(Instant::now())[216..], &before[216..]);
}

#[test]
fn switching_from_another_page_preserves_undo_across_visibility_edits() {
    let mut trial = Trial::new(fixture());
    let before = trial.frame(Instant::now()).to_vec();
    let mut switch = device_packet(1, 13, &before, 1, 0);
    switch[6] = 0;
    assert_eq!(trial.request(&switch).unwrap()[4], 2);
    switch[6] = 1;
    switch[8] = 2;
    let reply = trial.request(&switch).unwrap();
    assert_eq!((reply[4], reply[16], reply[24]), (0, 2, 2));
    let local = trial.frame(Instant::now()).to_vec();
    assert_eq!(local[5] & 1, 1);
    assert_eq!(local[258], 1);
    assert_eq!(&local[260..264], &before[772..776]);
    let active = device_packet(3, 9, &local, 0, 0);
    let rejected = trial.request(&active).unwrap();
    assert_eq!((rejected[4], rejected[24]), (2, 2));
    let stale = trial.request(&packet(4, 11, 1)).unwrap();
    assert_eq!((stale[4], stale[24]), (2, 2));
    let hidden = trial.request(&packet(5, 11, 2)).unwrap();
    assert_eq!((hidden[4], hidden[16], hidden[24]), (0, 3, 2));
    assert_eq!(trial.frame(Instant::now())[5] & 32, 32);
    let blocked = trial.request(&packet(6, 14, 3)).unwrap();
    assert_eq!((blocked[4], blocked[24]), (2, 2));
    let undo = trial.request(&packet(7, 8, 2)).unwrap();
    assert_eq!(undo[4], 0);
    let after = trial.frame(Instant::now());
    assert_eq!(&after[216..], &before[216..]);
    assert_eq!(after[5], before[5]); // current Studio overrides the preference
    assert!(crate::link::parse_hidden(&trial.saved_visibility()).contains(crate::link::LINX_OUTPUT));
}

#[test]
fn a_dedicated_output_switch_can_change_the_default_with_no_apps() {
    let mut v = fixture();
    v.apps.clear();
    stamp(&mut v);
    let mut trial = Trial::new(v);
    let before = trial.frame(Instant::now()).to_vec();
    let drag = device_packet(1, 5, &before, 0, 0);
    assert_eq!(trial.request(&drag).unwrap()[4], 2);
    let switch = device_packet(2, 13, &before, 0, 0);
    assert_eq!(trial.request(&switch).unwrap()[4], 0);
    assert_eq!(trial.frame(Instant::now())[258], 1);
    assert_eq!(trial.request(&packet(3, 11, 2)).unwrap()[4], 0);
    assert_eq!(trial.request(&packet(4, 14, 3)).unwrap()[4], 2);
    assert_eq!(trial.request(&packet(5, 12, 3)).unwrap()[4], 0);
    assert_eq!(trial.request(&packet(6, 14, 4)).unwrap()[4], 0);
    let after = trial.frame(Instant::now());
    assert_eq!(after[5], before[5]);
    assert_eq!(&after[216..], &before[216..]);
}

#[test]
fn output_requests_never_accept_rows_or_an_implicit_target() {
    let mut trial = Trial::new(fixture());
    let before = trial.frame(Instant::now()).to_vec();
    for id in 1..=7 {
        let mut bad = device_packet(id, 13, &before, 0, 0);
        match id {
            1 => bad[5] = 1,
            2 => bad[28] = 1,
            3 => bad[4] = 14,
            4 => bad[24..28].fill(0),
            5 => bad[7] = 1,
            6 => {
                bad = packet(id, 11, 1);
                bad[6] = 1;
            }
            _ => bad = packet(id, 11, 1), // active Studio
        }
        assert_eq!(trial.request(&bad).unwrap()[4], 2);
    }
    assert_eq!(trial.frame(Instant::now()), before);
}

#[test]
fn malformed_packet_cannot_widen_a_selection_or_move_the_current_page() {
    let mut trial = Trial::new(fixture());
    let initial = trial.frame(Instant::now()).to_vec();
    assert!(trial.request(&[0; 45]).is_none());
    for id in 1..=7 {
        let mut bytes = packet(id, 3, 1);
        match id {
            1 => bytes[5] = 5,
            2 => bytes[28] = 1,
            3 => bytes[4] = 5,
            4 => bytes[5] = 1,
            5 => bytes[6] = 63,
            6 => bytes[16] = 77,
            _ => bytes[7] = 1,
        }
        assert_eq!(trial.request(&bytes).unwrap()[4], 2);
    }
    assert_eq!(initial, trial.frame(Instant::now()));
}

// Drive a move and Ctrl+Z with isolated input on the private test display.
// The only worker is in memory. Never start a LinkService or load settings.
#[test]
#[ignore = "needs LINX_TEST_PREVIEW, a private compositor and isolated input"]
fn private_routing_window() {
    use std::{
        io,
        os::{fd::OwnedFd, unix::net::UnixDatagram},
        path::PathBuf,
        process::{Child, Command, Stdio},
        thread,
    };
    struct Preview(Child);
    impl Drop for Preview {
        fn drop(&mut self) {
            if let Ok(None) = self.0.try_wait() {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }

    let exe = PathBuf::from(std::env::var_os("LINX_TEST_PREVIEW").unwrap());
    assert!(exe.is_absolute());
    let (feed, reader) = UnixDatagram::pair().unwrap();
    let (control, client) = UnixDatagram::pair().unwrap();
    feed.set_nonblocking(true).unwrap();
    control.set_nonblocking(true).unwrap();
    let mut trial = Trial::new(fixture());
    let initial = trial.frame(Instant::now())[216..].to_vec();
    let mut child = Preview(
        Command::new(exe)
            .env_remove("LINX_BLOOD_MONITOR")
            .env_remove("LINX_BLOOD_CONTROL")
            .env_remove("LINX_MONITOR_READER")
            .env_remove("LINX_MAP_CONTROL")
            .env("LINX_MAP_TRIAL", "1")
            .stdin(Stdio::from(OwnedFd::from(reader)))
            .stdout(Stdio::from(OwnedFd::from(client)))
            .spawn()
            .unwrap(),
    );
    let end = Instant::now() + Duration::from_secs(30);
    let mut moved = false;
    let mut restored = false;
    while Instant::now() < end {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "preview exited early"
        );
        let mut packet = [0; 45]; // detect oversized datagrams
        match control.recv(&mut packet) {
            Ok(len) => {
                let reply = trial.request(&packet[..len]).expect("invalid request");
                assert_eq!(reply[4], 0, "request not confirmed");
                control.send(&reply).unwrap();
                if packet[4] == 8 {
                    restored = moved && initial == trial.frame(Instant::now())[216..];
                } else {
                    moved = initial != trial.frame(Instant::now())[216..];
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("trial control: {e}"),
        }
        if let Err(err) = feed.send(trial.frame(Instant::now())) {
            assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        }
        thread::sleep(Duration::from_millis(33));
        if restored {
            break;
        }
    }
    feed.send(b"LXBY").unwrap();
    let exit = Instant::now() + Duration::from_secs(3);
    while Instant::now() < exit {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(
                status.success() && restored,
                "expected one confirmed move and undo"
            );
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("preview did not close");
}

fn mix_packet(id: u64, tag: u8, value: u8, page: u8, token: u32, revision: u64) -> [u8; 44] {
    let mut b = packet(id, tag, revision);
    b[5] = value;
    b[6] = page;
    b[24..28].copy_from_slice(&token.to_le_bytes());
    b
}

#[test]
fn send_level_is_absolute_and_preserves_mute_and_route_undo() {
    let mut trial = Trial::new(fixture());
    let before = trial.frame(Instant::now()).to_vec();
    assert_ne!(before[5] & 128, 0);
    let mut route = packet(1, 3, 1);
    route[5] = 1;
    route[28..32].copy_from_slice(&before[316..320]);
    assert_eq!(trial.request(&route).unwrap()[24], 1);
    for (id, tag, value) in [(2, 16, 1), (3, 15, 0), (4, 15, 1), (5, 15, 60)] {
        let reply = trial
            .request(&mix_packet(id, tag, value, 0, 1, id))
            .unwrap();
        assert_eq!((reply[4], reply[16], reply[24]), (0, id as u8 + 1, 1));
        let b = trial.frame(Instant::now());
        assert_eq!(b[17], 1);
        let gain = f32::from_le_bytes(b[20..24].try_into().unwrap());
        match id {
            2 => assert_eq!(gain, 0.5),
            3 => assert_eq!(gain, 0.0),
            4 => assert!((gain - 10f32.powf(-59. / 20.)).abs() < 1e-6),
            _ => assert_eq!(gain, 1.0),
        }
        assert_eq!(&b[24..208], &before[24..208]);
    }
    let unchanged = trial.request(&mix_packet(6, 16, 1, 0, 1, 6)).unwrap();
    assert_eq!((unchanged[4], unchanged[16], unchanged[24]), (1, 6, 1));
    assert_eq!(trial.request(&packet(7, 8, 1)).unwrap()[4], 0);
    let restored = trial.frame(Instant::now());
    assert_eq!(restored[17], 1);
    assert_eq!(&restored[20..24], &1f32.to_le_bytes());
    assert_eq!(&restored[216..], &before[216..]);
}

#[test]
fn app_level_binds_to_source_page_and_leaves_placements_intact() {
    let mut v = fixture();
    let id = v.map.row("key-5");
    v.apps[5].name = v.apps[0].name.clone();
    let mut trial = Trial::new(v);
    let before = trial.frame(Instant::now()).to_vec();
    let app = 216 + 512 + 96 + 104;
    assert_eq!(
        trial.request(&mix_packet(1, 19, 45, 0, id, 1)).unwrap()[4],
        2
    );
    assert_eq!(
        trial.request(&mix_packet(2, 19, 45, 1, id, 1)).unwrap()[4],
        0
    );
    assert_eq!(
        trial.request(&mix_packet(3, 20, 1, 1, id, 1)).unwrap()[4],
        2
    );
    assert_eq!(
        trial.request(&mix_packet(4, 20, 1, 1, id, 2)).unwrap()[4],
        0
    );
    let mut expected = before;
    expected[208] = 3;
    expected[app + 1] |= 4;
    expected[app + 2] = 45;
    assert_eq!(trial.frame(Instant::now()), expected);
}

#[test]
fn local_gain_and_mute_follow_the_device_across_default_switches() {
    let v = fixture();
    let speakers = v.map.output("Speakers");
    let headset = v.map.output("Headset");
    let mut trial = Trial::new(v);
    let before = trial.frame(Instant::now()).to_vec();
    let switch = device_packet(1, 13, &before, 0, 0);
    assert_eq!(trial.request(&switch).unwrap()[4], 0);
    assert_eq!(
        trial
            .request(&mix_packet(2, 17, 40, 0, headset, 2))
            .unwrap()[4],
        2
    );
    assert_eq!(
        trial.request(&mix_packet(3, 15, 40, 0, 1, 2)).unwrap()[4],
        2
    );
    assert_eq!(
        trial
            .request(&mix_packet(4, 17, 40, 0, speakers, 2))
            .unwrap()[4],
        0
    );
    let reply = trial
        .request(&mix_packet(5, 18, 1, 0, speakers, 3))
        .unwrap();
    assert_eq!((reply[4], reply[24]), (0, 1));
    let first = trial.frame(Instant::now()).to_vec();
    assert_eq!(first[26], 3);
    assert_eq!(u16::from_le_bytes(first[18..20].try_into().unwrap()), 6554);
    assert_eq!(&first[20..24], &before[20..24]);
    // The first page now starts with Speakers. Find Headset by token.
    let other = first[216..]
        .chunks_exact(512)
        .enumerate()
        .find_map(|(page, bank)| {
            bank[..96]
                .chunks_exact(48)
                .position(|out| out[44..] == headset.to_le_bytes())
                .map(|slot| device_packet(6, 13, &first, page as u8, slot))
        })
        .unwrap();
    assert_eq!(trial.request(&other).unwrap()[4], 0);
    assert_eq!(trial.frame(Instant::now())[26], 1);
    assert_eq!(trial.request(&packet(7, 8, 6)).unwrap()[4], 0);
    assert_eq!(&trial.frame(Instant::now())[16..48], &first[16..48]);
}

#[test]
fn queued_control_rechecks_connection_instance_and_observed_level() {
    for case in 0..5 {
        let mut v = fixture();
        let b = if case == 0 {
            v.local_output = true;
            v.default_output = Some("Speakers".into());
            v.output_volume = Some(0.5);
            mix_packet(1, 18, 1, 0, v.map.output("Speakers"), 1)
        } else {
            mix_packet(1, 19, 25, 0, v.map.row("key-0"), 1)
        };
        let edit = levels::Adjustment::capture(&v, &b).unwrap();
        match case {
            0 => v.outputs[0].object = Some((0, 98765)),
            1 => v.apps[0].volume = Some(400),
            2 => v.graph_epoch += 1,
            3 => v.apps[0].key = "key-99".into(),
            _ => v.phase = Phase::Paused,
        }
        stamp(&mut v);
        let apps = v.apps.clone();
        let result = run(&mut Session::default(), &mut v, 1, Action::Adjust(edit));
        assert!(matches!(result.outcome, Outcome::Rejected(_)));
        assert_eq!(v.apps, apps);
        assert!(!v.output_mute);
    }
}

#[test]
fn malformed_unknown_or_unavailable_level_does_not_change_fixture() {
    let mut v = fixture();
    v.levels[2].known = false;
    v.apps[0].volume = None;
    let app = v.map.row("key-0");
    let mut trial = Trial::new(v);
    let before = trial.frame(Instant::now()).to_vec();
    // A valid request with missing readback returns Unavailable (6).
    // Malformed requests and invalid targets return Rejected (2).
    for (i, (tag, value, page, token, status)) in [
        (15, 61, 0, 1, 2),
        (16, 2, 0, 1, 2),
        (15, 60, 0, 3, 6),
        (16, 1, 1, 2, 2),
        (15, 0, 0, 5, 2),
        (15, 0, 0, 0, 2),
        (17, 10, 0, 1, 2),
        (19, 40, 0, app, 6),
        (19, 101, 0, app, 2),
        (20, 2, 0, app, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let b = mix_packet(i as u64 + 1, tag, value, page, token, 1);
        assert_eq!(trial.request(&b).unwrap()[4], status, "{tag} {value}");
    }
    for offset in [7, 28, 43] {
        let mut b = mix_packet(20 + offset as u64, 15, 0, 0, 1, 1);
        b[offset] = 1;
        assert_eq!(trial.request(&b).unwrap()[4], 2);
    }
    assert_eq!(trial.frame(Instant::now()), before);
}
