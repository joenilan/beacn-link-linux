//! In-memory preference owner and packet exchange. No desktop, native
//! service, home directory or settings file.
use super::*;
use crate::link::monitor::tests::{sample, stamp};

fn packet(id: u64, revision: u64, tag: u8, page: u8, token: u32) -> [u8; 44] {
    let mut data = [0; 44];
    data[..4].copy_from_slice(b"LXC1");
    data[4] = tag;
    data[6] = page;
    data[8..16].copy_from_slice(&id.to_le_bytes());
    data[16..24].copy_from_slice(&revision.to_le_bytes());
    data[24..28].copy_from_slice(&token.to_le_bytes());
    data
}

fn fixture() -> (OutputOwner, Client, Arc<LinkView>) {
    let (owner, menu) = Menu::pair(&BTreeSet::new());
    let mut view = sample();
    view.default_output = Some(crate::link::LINX_OUTPUT.into());
    view.guarded_undo = Some(47);
    let v = Arc::new(view);
    let mut client = Client {
        menu: Some(menu),
        ..Default::default()
    };
    client.sent(1, v.clone());
    client.undo = Some(47);
    (owner, client, v)
}

fn propose(c: &mut Client, b: &[u8], now: Instant) {
    let (tx, rx) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    assert!(c.accept(b, now, &tx, &stop).is_none());
    assert!(rx.try_recv().is_err());
    assert!(c.pending.is_some());
}

#[test]
fn save_precedes_visibility_frame_and_receipt_without_consuming_undo() {
    let (owner, mut c, view) = fixture();
    let mut hidden = BTreeSet::new();
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let token = view.map.output("Headset");
    let first = encoder.frame(view.clone(), now);
    assert_eq!(first[35], 1);
    assert_eq!(Encoder::default().frame(view.clone(), now)[35], 0);
    for (id, tag, hide) in [(1, 9, true), (2, 10, false)] {
        propose(&mut c, &packet(id, id, tag, 1, token), now);
        assert!(c.answer_ready().is_none());
        assert!(owner.poll(
            &mut hidden,
            || view.clone(),
            |set, name, requested| {
                assert_eq!(name, "Headset");
                assert_eq!(requested, hide);
                *set = crate::link::changed_hidden(set, name, requested);
                Ok(())
            }
        ));
        c.collect(Instant::now()).unwrap();
        c.menu.as_mut().unwrap().sync(&mut encoder).unwrap();
        let frame = encoder.frame(view.clone(), now);
        assert_eq!(field(frame, 208), id + 1);
        assert_eq!(frame[216 + 512 + 42], if hide { 2 } else { 0 });
        c.sent(id + 1, view.clone());
        assert_eq!(
            c.answer_ready(),
            Some(answer(id, id + 1, Status::Confirmed, Some(47)))
        );
        assert_eq!(c.undo, Some(47));
        assert_eq!(
            c.action(&packet(id + 1, id + 1, 13, 1, token)).is_err(),
            hide
        );
    }
}

#[test]
fn studio_visibility_superseded_before_delivery_does_not_claim_success() {
    let (owner, mut c, view) = fixture();
    let mut local = (*view).clone();
    local.local_output = true;
    local.default_output = Some("Speakers".into());
    let local = Arc::new(local);
    c.sent(2, local.clone());
    let mut hidden = BTreeSet::new();
    propose(&mut c, &packet(1, 2, 11, 0, 0), Instant::now());
    assert!(owner.poll(
        &mut hidden,
        || local.clone(),
        |set, name, hide| {
            assert_eq!(name, crate::link::LINX_OUTPUT);
            assert!(hide);
            set.insert(name.to_owned());
            Ok(())
        }
    ));
    // GPUI shows Studio again before the bridge can deliver the result.
    hidden.clear();
    owner.publish(&hidden);
    c.collect(Instant::now()).unwrap();
    c.menu
        .as_mut()
        .unwrap()
        .sync(&mut Encoder::for_control())
        .unwrap();
    c.sent(3, local);
    assert_eq!(
        c.answer_ready(),
        Some(answer(1, 3, Status::Incomplete, Some(47)))
    );
}

#[test]
fn stale_menu_switch_preserves_prior_undo_and_never_reaches_the_worker() {
    let (owner, mut c, view) = fixture();
    let (tx, rx) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let request = packet(1, 1, 13, 1, view.map.output("Headset"));
    owner.publish(&BTreeSet::from(["Headset".into()]));
    assert_eq!(
        c.accept(&request, Instant::now(), &tx, &stop),
        Some(answer(
            1,
            1,
            Status::Rejected(Rejection::ChangedOutput),
            Some(47)
        ))
    );
    assert!(rx.try_recv().is_err() && c.pending.is_none());
    assert_eq!(c.undo, Some(47));
}

#[test]
fn failed_save_does_not_publish_or_change_the_previous_undo() {
    let (owner, mut c, view) = fixture();
    let mut hidden = BTreeSet::new();
    propose(
        &mut c,
        &packet(1, 1, 9, 0, view.map.output("Speakers")),
        Instant::now(),
    );
    let store = HiddenOutputs { path: None };
    assert!(!owner.poll(
        &mut hidden,
        || view.clone(),
        |set, name, hide| store.set_hidden(set, name, hide)
    ));
    assert!(hidden.is_empty() && c.menu.as_ref().unwrap().ticket.current());
    c.collect(Instant::now()).unwrap();
    assert_eq!(
        c.answer_ready(),
        Some(answer(1, 1, Status::SaveFailed, Some(47)))
    );
}

#[test]
fn preferences_refuse_expiry_replacement_new_default_and_competing_edits() {
    for case in 0..6 {
        let (owner, mut c, v) = fixture();
        let mut next = (*v).clone();
        let mut hidden = BTreeSet::new();
        let now = Instant::now();
        let submitted = if case == 0 { now - TIMEOUT } else { now };
        propose(
            &mut c,
            &packet(1, 1, 9, 1, v.map.output("Headset")),
            submitted,
        );
        match case {
            0 => {}
            1 => {
                next.outputs[1].object = Some((1, 123456));
                stamp(&mut next);
            }
            2 => next.default_output = Some("Headset".into()),
            3 => {
                owner.publish(&BTreeSet::from(["Dock".into()]));
                owner.publish(&hidden); // even when the final set is identical
            }
            4 => next = sample(),
            _ => drop(c),
        }
        assert!(!owner.poll(
            &mut hidden,
            || Arc::new(next),
            |_, _, _| panic!("stale save")
        ));
        assert!(hidden.is_empty());
    }
}

#[test]
fn the_empty_desktop_menu_is_distinct_from_a_drag_and_never_tracks_a_new_hidden_target() {
    let (owner, mut c, view) = fixture();
    let mut v = (*view).clone();
    v.apps.clear();
    stamp(&mut v);
    let token = v.map.output("Headset");
    c.sent(2, Arc::new(v));
    let mut drag = packet(1, 2, 5, 0, token);
    drag[7] = 1;
    assert!(c.action(&drag).is_err());
    assert!(c.action(&packet(1, 1, 13, 0, token)).is_err());
    assert!(c.action(&packet(1, 2, 14, 0, 0)).is_err()); // already Studio
    let menu = packet(1, 2, 13, 0, token);
    let (tx, rx) = mpsc::sync_channel(1);
    assert!(c
        .accept(
            &menu,
            Instant::now(),
            &tx,
            &Arc::new(AtomicBool::new(false))
        )
        .is_none());
    let LinkCommand::GuardedMap(req) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert!(
        matches!(&req.action, Action::Move(check) if check.output_menu && check.everything && check.rows.is_empty())
    );
    assert_eq!(req.check_open(), Ok(()));
    owner.publish(&BTreeSet::from(["Headset".into()]));
    assert_eq!(req.check_open(), Err(Rejection::ChangedOutput));
}
