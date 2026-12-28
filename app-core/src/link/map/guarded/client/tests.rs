//! No service, display, executable, bus or persistent state. Supply explicit
//! publication outcomes or check rejection by the isolated test worker.
use super::*;
use crate::link::monitor::tests::{sample, stamp};
use crate::link::Phase;

fn selected(view: &LinkView, id: u64, rev: u64) -> [u8; 44] {
    let mut b = [0; 44];
    b[..4].copy_from_slice(b"LXC1");
    b[4] = 3;
    b[5] = 1;
    b[8..16].copy_from_slice(&id.to_le_bytes());
    b[16..24].copy_from_slice(&rev.to_le_bytes());
    b[28..32].copy_from_slice(&view.map.row("key-0").to_le_bytes());
    b
}

fn undo(id: u64, original: u64, revision: u64) -> [u8; 44] {
    let mut b = [0; 44];
    b[..4].copy_from_slice(b"LXC1");
    b[4] = 8;
    b[8..16].copy_from_slice(&id.to_le_bytes());
    b[16..24].copy_from_slice(&original.to_le_bytes());
    b[28..36].copy_from_slice(&revision.to_le_bytes());
    b
}

fn queued(client: &mut Client, b: &[u8], stop: &Arc<AtomicBool>) -> Request {
    let (tx, rx) = mpsc::sync_channel(1);
    assert!(client.accept(b, Instant::now(), &tx, stop).is_none());
    let LinkCommand::GuardedMap(req) = rx.try_recv().unwrap() else {
        panic!("unexpected command")
    };
    req
}

#[test]
fn selected_rows_and_explicit_everything_cannot_be_confused() {
    let mut c = Client::default();
    let v = Arc::new(sample());
    c.sent(1, v.clone());
    let mut b = selected(&v, 1, 1);
    let Action::Move(check) = c.action(&b).unwrap() else {
        panic!()
    };
    assert_eq!(check.rows.len(), 1);
    assert!(!check.everything);
    b[7] = 1;
    assert_eq!(c.action(&b).unwrap_err(), Rejection::InvalidSelection);
    b[5] = 0;
    assert!(c.action(&b).is_err()); // residual row cannot be ignored
    b[28..].fill(0);
    b[7] = 0;
    assert_eq!(c.action(&b).unwrap_err(), Rejection::InvalidSelection);
    b[7] = 1;
    let Action::Move(all) = c.action(&b).unwrap() else {
        panic!()
    };
    assert!(all.everything);
    assert_eq!(all.rows.len(), v.apps.len());
    for tag in [6, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 255] {
        b[4] = tag;
        assert!(c.action(&b).is_err());
    }
}

#[test]
fn the_client_uses_only_the_displayed_source_page_and_device() {
    let mut c = Client::default();
    let mut v = sample();
    let mut b = selected(&v, 1, 1);
    b[28..32].copy_from_slice(&v.map.row("key-5").to_le_bytes());
    c.sent(1, Arc::new(v.clone()));
    assert_eq!(c.action(&b).unwrap_err(), Rejection::InvalidSelection);
    b[6] = 1;
    b[4] = 5;
    b[24..28].copy_from_slice(&v.map.output("Headset").to_le_bytes());
    assert!(c.action(&b).is_ok());
    v.apps[5].volume = Some(400);
    c.sent(2, Arc::new(v.clone()));
    assert!(c.action(&b).is_ok());
    v.outputs[1].object = Some((1, 919191));
    stamp(&mut v);
    c.sent(3, Arc::new(v));
    assert!(c.action(&b).is_err());
}

#[test]
fn only_sent_frames_in_the_same_worker_and_graph_can_authorize_a_move() {
    let mut c = Client::default();
    let mut v = sample();
    let b = selected(&v, 1, 1);
    assert_eq!(c.action(&b).unwrap_err(), Rejection::StalePage);
    c.sent(1, Arc::new(v.clone()));
    let mut changed = v.clone();
    changed.apps[0].pinned = Some(Target::Channel(1));
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let first = encoder.frame(Arc::new(v.clone()), now).to_vec();
    let second = encoder.frame(Arc::new(changed.clone()), now);
    assert_eq!(&first[216..], &second[216..]);
    assert_ne!(field(&first, 208), field(second, 208));
    c.sent(2, Arc::new(changed));
    assert_eq!(c.action(&b).unwrap_err(), Rejection::ChangedPlacement);
    c.undo = Some(10);
    v.graph_epoch += 1;
    stamp(&mut v);
    c.sent(3, Arc::new(v));
    assert_eq!(c.action(&b).unwrap_err(), Rejection::StalePage);
    assert!(c.undo.is_none());
    let other = Arc::new(sample());
    c.sent(4, other.clone());
    assert_eq!(c.frames.len(), 1);
    for rev in 5..=20 {
        c.sent(rev, other.clone());
    }
    assert_eq!(c.frames.len(), MAX_HISTORY);
    assert!(c.action(&selected(&other, 2, 4)).is_err());
}

#[test]
fn malformed_trial_replayed_and_out_of_order_packets_never_reach_the_worker() {
    let v = Arc::new(sample());
    let mut c = Client::default();
    c.sent(1, v.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::sync_channel(1);
    let now = Instant::now();
    let mut trial = selected(&v, 1, 1);
    trial[..4].copy_from_slice(b"LXM1");
    for b in [trial, selected(&v, 0, 1), selected(&v, u64::MAX, 1)] {
        assert!(c.accept(&b, now, &tx, &stop).is_none());
    }
    assert!(c.accept(&trial[..42], now, &tx, &stop).is_none());
    assert_eq!(c.last, 0);
    assert!(rx.try_recv().is_err());
    let b = selected(&v, 1, 1);
    assert!(c.accept(&b, now, &tx, &stop).is_none());
    assert!(matches!(rx.try_recv(), Ok(LinkCommand::GuardedMap(_))));
    assert!(c.accept(&b, now, &tx, &stop).is_none());
    assert_eq!(
        c.accept(&selected(&v, 2, 1), now, &tx, &stop).unwrap()[4],
        7
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_dead_client_or_stopping_owner_cannot_begin_a_queued_move() {
    for stopping in [false, true] {
        let v = Arc::new(sample());
        let mut c = Client::default();
        c.sent(1, v.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let req = queued(&mut c, &selected(&v, 1, 1), &stop);
        assert_eq!(req.check_open(), Ok(()));
        if stopping {
            stop.store(true, Ordering::Release);
        } else {
            drop(c);
        }
        assert_eq!(req.check_open(), Err(Rejection::Unavailable));
        let mut session = Session::default();
        session.start(req, &v, None);
        assert_eq!(session.last, 0);
        assert!(!session.publishing());
    }
}

#[test]
fn receipts_require_publication_and_cannot_claim_a_later_route() {
    for mode in 0..5 {
        let v = Arc::new(sample());
        let mut c = Client::default();
        c.sent(1, v.clone());
        let req = queued(
            &mut c,
            &selected(&v, 1, 1),
            &Arc::new(AtomicBool::new(false)),
        );
        let mut published = (*v).clone();
        published.apps[0].channel = 3;
        published.apps[0].remembered = Some(3);
        published.guarded_undo = Some(1);
        let published = Arc::new(published);
        c.collect(Instant::now()).unwrap();
        req.respond(
            Status::Confirmed,
            Some(1),
            (mode != 2).then_some(&published),
        );
        assert!(c.answer_ready().is_none()); // old feed tick
        c.collect(Instant::now()).unwrap();
        let mut latest = (*published).clone();
        match mode {
            1 => latest.apps[0].channel = 4,
            3 => latest.apps[1].volume = Some(300),
            4 => latest.guarded_undo = None,
            _ => {}
        }
        c.sent(2, Arc::new(latest));
        let answer = c.answer_ready().unwrap();
        assert_eq!(&answer[..4], b"LXA1");
        assert_eq!((field(&answer, 8), field(&answer, 16)), (1, 2));
        let confirmed = mode == 0 || mode == 3;
        assert_eq!(answer[4], if confirmed { 0 } else { 3 });
        assert_eq!(field(&answer, 24), u64::from(confirmed));
        assert!(c.answer_ready().is_none());
        assert_eq!(c.action(&undo(2, 1, 2)).is_ok(), confirmed);
        assert!(c.action(&undo(2, 1, 1)).is_err());
        assert!(c.action(&undo(2, 7, 2)).is_err());
    }
}

#[test]
fn only_a_guarded_receipt_grants_undo_and_publication_can_revoke_it() {
    let now = Instant::now();
    let mut encoder = Encoder::for_control();
    let mut c = Client::default();
    let mut v = sample();
    v.guarded_undo = Some(1);
    let mut view = Arc::new(v.clone());
    assert_eq!(Encoder::default().frame(view.clone(), now)[27], 0);
    let frame = encoder.frame(view.clone(), now);
    assert_eq!(frame[27], 1);
    let revision = field(frame, 208);
    c.sent(revision, view);
    assert!(c.action(&undo(2, 1, revision)).is_err());
    c.undo = Some(1);
    assert!(c.action(&undo(2, 1, revision)).is_ok());
    v.guarded_undo = None;
    view = Arc::new(v);
    let frame = encoder.frame(view.clone(), now);
    assert_eq!(frame[27], 0);
    let revoked = field(frame, 208);
    assert_ne!(revision, revoked);
    c.sent(revoked, view);
    assert!(c.undo.is_none());
    assert!(c.action(&undo(2, 1, revoked)).is_err());
}

#[cfg(feature = "perf-harness")]
#[test]
fn the_isolated_worker_refuses_guarded_commands_without_changing_the_fixture() {
    let worker = LinkWorker::synthetic(sample());
    let v = worker.view_arc();
    let mut c = Client::default();
    c.sent(1, v.clone());
    assert!(c
        .accept(
            &selected(&v, 1, 1),
            Instant::now(),
            &worker.tx,
            &worker.stop
        )
        .is_none());
    loop {
        c.collect(Instant::now()).unwrap();
        if let Some(reply) = c.answer_ready() {
            assert_eq!(
                reply,
                answer(1, 1, Status::Rejected(Rejection::Unavailable), None)
            );
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(Arc::ptr_eq(&v, &worker.view_arc()));
}

#[test]
fn the_two_sockets_never_acknowledge_an_unsent_frame() {
    let v = Arc::new(sample());
    let (tx, rx) = mpsc::sync_channel(1);
    let bridge = Bridge {
        shortcut: Default::default(),
        latest: Arc::new(Mutex::new(v.clone())),
        tx,
        stop: Arc::new(AtomicBool::new(false)),
    };
    let (feed, reader) = UnixDatagram::pair().unwrap();
    let (control, peer) = UnixDatagram::pair().unwrap();
    for socket in [&feed, &reader, &control, &peer] {
        socket.set_nonblocking(true).unwrap();
    }
    let mut client = Client::default();
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let mut tick = || {
        bridge
            .exchange(&feed, &control, &mut client, &mut encoder, now)
            .unwrap()
    };
    let mut frame = [0; 2048];
    let mut reply = [0; 33];
    assert!(tick());
    let len = reader.recv(&mut frame).unwrap();
    assert_eq!(&frame[..4], b"LXV2");
    let rev = field(&frame, 208);
    let request = selected(&v, 1, rev);
    let mut oversized = [0; 64];
    oversized[..44].copy_from_slice(&request);
    peer.send(&oversized).unwrap();
    assert!(tick());
    assert_eq!(reader.recv(&mut frame).unwrap(), len);
    assert!(rx.try_recv().is_err());
    peer.send(&request).unwrap();
    assert!(tick());
    assert_eq!(reader.recv(&mut frame).unwrap(), len);
    let LinkCommand::GuardedMap(req) = rx.try_recv().unwrap() else {
        panic!("unexpected command");
    };
    let mut updated = (*v).clone();
    updated.apps[0].channel = 3;
    updated.apps[0].remembered = Some(3);
    updated.guarded_undo = Some(1);
    let published = Arc::new(updated);
    *bridge.latest.lock().unwrap() = published.clone();
    req.respond(Status::Confirmed, Some(1), Some(&published));
    // Fill the nonblocking display queue with the old frame. Simulate a
    // lagging reader without sleeps or a real window.
    let mut backlog = 0;
    loop {
        match feed.send(&frame[..len]) {
            Ok(_) => backlog += 1,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(!tick());
    assert_eq!(
        peer.recv(&mut reply).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    for _ in 0..backlog {
        assert_eq!(reader.recv(&mut frame).unwrap(), len);
        assert_eq!(field(&frame, 208), rev);
    }
    assert!(tick());
    assert_eq!(reader.recv(&mut frame).unwrap(), len);
    let confirmed = field(&frame, 208);
    assert!(confirmed > rev);
    assert_eq!((frame[27], frame[312]), (1, 3));
    assert_eq!(peer.recv(&mut reply).unwrap(), 32);
    assert_eq!(
        reply[..32],
        answer(1, confirmed, Status::Confirmed, Some(1))
    );
}

#[test]
fn failure_busy_timeout_and_rejection_do_not_offer_an_unowned_undo() {
    let v = Arc::new(sample());
    for (status, code) in [
        (Status::SaveFailed, 8),
        (Status::Incomplete, 3),
        (Status::Busy, 7),
        (Status::Rejected(Rejection::Expired), 4),
        (Status::Rejected(Rejection::Unavailable), 6),
    ] {
        let mut c = Client::default();
        c.sent(1, v.clone());
        let req = queued(
            &mut c,
            &selected(&v, 1, 1),
            &Arc::new(AtomicBool::new(false)),
        );
        req.reply(status, Some(99));
        c.collect(Instant::now()).unwrap();
        let b = c.answer_ready().unwrap();
        assert_eq!(b[4], code);
        assert_eq!(field(&b, 24), 0);
    }
    let mut c = Client::default();
    c.sent(1, v.clone());
    let _req = queued(
        &mut c,
        &selected(&v, 1, 1),
        &Arc::new(AtomicBool::new(false)),
    );
    assert!(c.collect(Instant::now() + TIMEOUT + STALL).is_err());
    assert!(c.answer_ready().is_none());
}

#[test]
fn a_paused_or_incomplete_view_cannot_become_a_partial_move() {
    let mut v = sample();
    let mut c = Client::default();
    let b = selected(&v, 1, 1);
    v.phase = Phase::Paused;
    c.sent(1, Arc::new(v.clone()));
    assert!(c.action(&b).is_err());
    v.phase = Phase::Running;
    v.apps.pop(); // index has more rows than the view
    c.sent(2, Arc::new(v.clone()));
    assert_eq!(
        c.action(&selected(&v, 2, 2)).unwrap_err(),
        Rejection::IncompleteInventory
    );
}

fn level(tag: u8, value: u8, page: u8, token: u32, rev: u64) -> [u8; 44] {
    let mut b = [0; 44];
    b[..4].copy_from_slice(b"LXC1");
    b[4..7].copy_from_slice(&[tag, value, page]);
    b[8..16].copy_from_slice(&1u64.to_le_bytes());
    b[16..24].copy_from_slice(&rev.to_le_bytes());
    b[24..28].copy_from_slice(&token.to_le_bytes());
    b
}

#[test]
fn a_level_edit_requires_a_current_view_and_one_known_property() {
    let mut c = Client::default();
    let mut v = sample();
    let now = Instant::now();
    let view = Arc::new(v.clone());
    assert_eq!(Encoder::default().frame(view.clone(), now)[34], 0);
    assert_eq!(Encoder::for_control().frame(view.clone(), now)[34], 1);
    c.sent(1, view);
    let mute = level(16, 1, 0, 1, 1);
    let Action::Level(edit) = c.action(&mute).unwrap() else {
        panic!()
    };
    assert!(edit.intent(&v).is_ok());
    v.levels[0].volume = 0.25;
    assert!(edit.intent(&v).is_err());
    c.sent(2, Arc::new(v.clone()));
    assert_eq!(c.action(&mute).unwrap_err(), Rejection::StalePage);
    for b in [
        level(16, 2, 0, 1, 2),
        level(15, 61, 0, 1, 2),
        level(15, 0, 1, 1, 2),
        level(17, 12, 0, 1, 2),
        level(20, 1, 0, v.map.row("key-0"), 2),
    ] {
        assert!(c.action(&b).is_err());
    }
    for i in [7, 28, 43] {
        let mut b = level(15, 0, 0, 1, 2);
        b[i] = 1;
        assert!(c.action(&b).is_err());
    }
}

#[test]
fn current_output_binding_cannot_follow_a_same_name_replacement() {
    let mut v = sample();
    v.local_output = true;
    v.default_output = Some("Headset".into());
    v.output_volume = Some(0.5);
    let token = v.map.output("Headset");
    let mut c = Client::default();
    c.sent(1, Arc::new(v.clone()));
    // The current output follows its apps onto both populated pages.
    // Only the final device-only page lacks the Headset control.
    assert!(c.action(&level(18, 1, 0, token, 1)).is_ok());
    assert!(c.action(&level(18, 1, 1, token, 1)).is_ok());
    assert_eq!(
        c.action(&level(18, 1, 2, token, 1)).unwrap_err(),
        Rejection::ChangedOutput
    );
    let Action::Level(edit) = c.action(&level(17, 0, 1, token, 1)).unwrap() else {
        panic!()
    };
    assert!(edit.intent(&v).is_ok());
    v.outputs[1].object = Some((1, 789));
    stamp(&mut v);
    assert!(edit.intent(&v).is_err());
}

#[test]
fn a_hidden_stream_change_revises_the_guarded_feed_and_invalidates_the_queued_edit() {
    let mut v = sample();
    v.apps[0].streams = 2;
    let mut index = v.map.updated(
        &v,
        77,
        v.map.apps.iter().map(|(key, app)| {
            let mut members = app.streams.clone();
            if key == "key-0" {
                members.push((91, 909));
            }
            (key.as_str(), members)
        }),
    );
    index.stream_levels = [((10, 100), (850, false)), ((91, 909), (600, false))].into();
    v.map = Arc::new(index);
    let mut c = Client::default();
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let before = encoder.frame(Arc::new(v.clone()), now).to_vec();
    let rev = field(&before, 208);
    c.sent(rev, Arc::new(v.clone()));
    let packet = level(19, 50, 0, v.map.row("key-0"), rev);
    let Action::Level(edit) = c.action(&packet).unwrap() else {
        panic!()
    };
    assert!(edit.intent(&v).is_ok());
    // Change only the second stream. No summary value on the UI has changed.
    let mut newer = v.map.updated(
        &v,
        77,
        v.map
            .apps
            .iter()
            .map(|(k, a)| (k.as_str(), a.streams.clone())),
    );
    newer.stream_levels = v.map.stream_levels.clone();
    newer.stream_levels.insert((91, 909), (900, false));
    v.map = Arc::new(newer);
    let after = encoder.frame(Arc::new(v.clone()), now);
    assert_eq!(&before[216..], &after[216..]);
    assert_ne!(rev, field(after, 208));
    assert!(edit.intent(&v).is_err());
    c.sent(field(after, 208), Arc::new(v));
    assert!(c.action(&packet).is_err());
}

#[test]
fn level_receipts_require_observed_state_and_cannot_grant_or_consume_a_route_undo() {
    for mode in 0..5 {
        let mut c = Client::default();
        let mut v = sample();
        v.guarded_undo = Some(42);
        c.sent(1, Arc::new(v.clone()));
        c.undo = Some(42);
        let req = queued(
            &mut c,
            &level(15, 54, 0, 1, 1),
            &Arc::new(AtomicBool::new(false)),
        );
        assert!(req.is_level());
        v.levels[0].volume = 0.501187; // -6 dB serialized by the native writer
        let published = Arc::new(v.clone());
        let status = if mode == 3 {
            Status::Incomplete
        } else {
            Status::Confirmed
        };
        req.respond(status, Some(42), (mode != 2).then_some(&published));
        c.collect(Instant::now()).unwrap();
        if mode == 1 {
            v.levels[0].volume = 0.25;
        }
        if mode == 4 {
            v.guarded_undo = None;
        }
        c.sent(2, Arc::new(v));
        let reply = c.answer_ready().unwrap();
        assert_eq!(reply[4], if mode == 0 { 0 } else { 3 });
        assert_eq!(field(&reply, 24), if mode == 4 { 0 } else { 42 });
    }
}

#[test]
fn tray_reopen_allows_sequence_one_only_after_the_previous_owner_retires() {
    let v = Arc::new(sample());
    let stop = Arc::new(AtomicBool::new(false));
    let mut session = Session::default();
    let mut a = Client::default();
    let mut b = Client::default();
    a.sent(1, v.clone());
    b.sent(1, v.clone());
    let first = queued(&mut a, &selected(&v, 1, 1), &stop);
    assert!(session.admit(&first));
    let reopened = queued(&mut b, &selected(&v, 1, 1), &stop);
    assert!(!session.admit(&reopened));
    drop(a);
    assert!(session.admit(&reopened));
    assert!(!session.admit(&first));
    assert!(!session.admit(&reopened));
}

#[test]
fn desktop_requires_negotiation_and_the_displayed_phase_and_revision() {
    let mut client = Client::default();
    let v = Arc::new(sample());
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let first = encoder.frame(v.clone(), now);
    assert_eq!(first[34], 1);
    let revision = field(first, 208);
    client.sent(revision, v.clone());
    assert!(client.action(&level(21, 0, 0, 0, revision)).is_err());
    encoder.enable_desktop();
    let next = encoder.frame(v.clone(), now);
    assert_eq!(next[34], 3);
    let current = field(next, 208);
    assert!(current > revision);
    client.desktop = true;
    client.sent(current, v);
    for bad in [
        level(21, 0, 0, 0, revision),
        level(22, 0, 0, 0, current),
        level(21, 1, 0, 0, current),
        level(21, 0, 1, 0, current),
        level(21, 0, 0, 1, current),
    ] {
        assert!(client.action(&bad).is_err());
    }
    assert!(matches!(
        client.action(&level(21, 0, 0, 0, current)),
        Ok(Action::Desktop(_))
    ));
}

#[test]
fn desktop_rechecks_the_owner_on_dispatch_and_the_phase_on_publication() {
    let stop = Arc::new(AtomicBool::new(false));
    for (tag, from, to) in [
        (21, Phase::Running, Phase::Paused),
        (22, Phase::Paused, Phase::Running),
        (22, Phase::Retrying, Phase::Running),
    ] {
        for stale in [false, true] {
            let now = Instant::now();
            let mut v = sample();
            v.phase = from;
            let mut client = Client {
                desktop: true,
                ..Default::default()
            };
            client.sent(1, Arc::new(v.clone()));
            let req = queued(&mut client, &level(tag, 0, 0, 0, 1), &stop);
            let mut session = Session::default();
            let command = session.desktop_command(&req, &v);
            assert!(matches!(
                (command, tag),
                (Some(LinkCommand::Pause), 21) | (Some(LinkCommand::Connect), 22)
            ));
            v.phase = to;
            if tag == 22 {
                v.graph_epoch += 1;
            }
            req.desktop_published(Some(&Arc::new(v.clone())));
            client.collect(now).unwrap();
            if stale {
                v.graph_epoch += 1;
            }
            client.sent(2, Arc::new(v));
            let reply = client.answer_ready().unwrap();
            assert_eq!(reply[4], if stale { 3 } else { 0 });
            assert_eq!(field(&reply, 24), 0);
        }
    }
}

#[test]
fn desktop_invalidation_cannot_interrupt_a_replacement_worker_or_reconnect() {
    let stop = Arc::new(AtomicBool::new(false));
    let view = sample();
    for mode in 0..4 {
        let mut client = Client {
            desktop: true,
            ..Default::default()
        };
        client.sent(1, Arc::new(view.clone()));
        let mut req = queued(&mut client, &level(21, 0, 0, 0, 1), &stop);
        let mut current = view.clone();
        match mode {
            0 => current = sample(),
            1 => current.graph_epoch += 1,
            2 => req.deadline = Instant::now(),
            _ => drop(client),
        }
        assert!(Session::default().desktop_command(&req, &current).is_none());
    }
}

// Drive with private compositor input only. The real desktop companion runs
// against a synthetic worker. No settings file, portal, audio or USB access.
#[cfg(feature = "perf-harness")]
#[test]
#[ignore = "needs the staged LinX console on a private Wayland compositor"]
fn private_appearance_window() {
    use crate::preferences::{Accent, AppearanceSettings};
    let exe = PathBuf::from(std::env::var_os("LINX_TEST_PREVIEW").unwrap());
    assert!(exe.is_absolute() && exe.is_file());
    assert_eq!(
        std::env::var_os("LINX_BLOOD_CONTROL").as_deref(),
        Some(exe.as_os_str())
    );
    let home = std::env::var_os("HOME").unwrap();
    assert_eq!(std::env::var_os("XDG_RUNTIME_DIR"), Some(home));
    assert_eq!(
        std::env::var("LINX_PRIVATE_DESKTOP_TEST").as_deref(),
        Ok("1")
    );
    let mut worker = LinkWorker::synthetic(sample());
    let mut appearance = AppearanceSettings::default();
    appearance.set_minimal(true);
    appearance.set_light(true);
    appearance.set_accent(Accent::Violet);
    for round in 0..2 {
        assert!(worker.start_blood_control(&BTreeSet::new(), Some(&mut appearance)));
        let deadline = Instant::now() + Duration::from_secs(22);
        let mut ready = false;
        loop {
            assert!(Instant::now() < deadline, "private input timed out");
            appearance.poll_appearance();
            match worker.blood_console_ready() {
                None => break,
                Some(true) if !ready => {
                    ready = true;
                    eprintln!("private console {round} ready");
                }
                _ => {}
            }
            if let Some(mut token) = worker.take_blood_map_request() {
                assert!(token.is_none());
                assert!(worker.toggle_blood_map(&mut token));
            }
            thread::sleep(PERIOD);
        }
        appearance.detach();
        assert!(ready, "missing desktop handshake");
        let style = appearance.current();
        assert!(!style.light && !style.minimal && style.accent == Accent::Amber);
        assert_eq!(worker.view_arc().phase, Phase::Running);
        // The endpoint expires just before thread exit. Join only this
        // test's finished client, retaining the original synthetic worker.
        while !worker.monitor.as_ref().unwrap().0.is_finished() {
            assert!(Instant::now() < deadline);
            thread::sleep(PERIOD);
        }
    }
    worker.stop();
}
