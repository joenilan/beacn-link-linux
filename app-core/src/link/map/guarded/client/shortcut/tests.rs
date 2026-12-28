// No desktop, portal, settings or audio service. All sockets are test-owned.
use super::*;
use crate::link::monitor::tests::sample;

fn ready() -> State {
    let mut state = State::default();
    state.report(READY, 0);
    state
}

#[test]
fn startup_and_disconnect_leave_ownership_with_the_primary() {
    let (shortcut, endpoint) = Shortcut::pair();
    assert!(!shortcut.with(|s| s.toggle(false, true)));
    endpoint.report(READY, 1);
    endpoint.report(BUTTON, 0);
    assert!(!shortcut.with(|s| s.button || s.toggle(false, true)));
    endpoint.report(READY, 0);
    assert!(shortcut.with(|s| s.toggle(false, true)));
    endpoint.report(READY, 0);
    assert_eq!(endpoint.parity(), 1);
    drop(endpoint);
    assert!(!shortcut.with(|s| s.toggle(false, true)));
}

#[test]
fn a_token_needs_native_activation_only_for_a_new_surface() {
    let mut s = ready();
    assert!(!s.toggle(true, true));
    assert!(!s.toggle(false, false));
    assert!(!s.active());
    assert!(s.toggle(false, true));
    s.report(ACTIVE, 1);
    assert!(s.toggle(true, false)); // close even while paused
    s.report(ACTIVE, 0); // the layer is still fading
    assert!(s.active() && !s.pending);
    s.report(CLOSED, 0);
    assert!(!s.active() && !s.toggle(true, true));
}

#[test]
fn a_second_press_waits_for_the_new_window_and_two_more_cancel() {
    let mut s = ready();
    assert!(s.toggle(false, true));
    for _ in 0..3 {
        assert!(s.toggle(true, true));
    }
    assert_eq!(s.parity, 1);
    s.report(ACTIVE, 0); // stale acknowledgement
    assert!(s.pending && s.again && !s.surface);
    s.report(ACTIVE, 1);
    assert!(s.pending && !s.again && s.surface);
    assert_eq!(s.parity, 0);
    s.report(ACTIVE, 0);
    assert!(s.toggle(false, true)); // reopen during dismissal
    s.report(CLOSED, 0);
    assert!(s.pending && s.active());
    s.report(ACTIVE, 1);
    assert!(s.surface && !s.pending);
}

#[test]
fn failed_opens_fall_back_once_unless_canceled_and_late_replies_never_retry() {
    for canceled in [false, true] {
        let mut s = ready();
        s.report(FAILED, 0);
        assert!(s.toggle(false, true));
        if canceled {
            assert!(s.toggle(false, true));
        }
        s.report(FAILED, 0);
        assert!(!s.button && s.pending);
        s.report(FAILED, 1);
        assert_eq!(std::mem::take(&mut s.button), !canceled);
        s.report(FAILED, 1);
        s.report(READY, 0);
        assert!(!s.active() && !s.button && !s.toggle(false, true));
        s.report(BUTTON, 1);
        assert!(s.button); // the guarded console can still request the native map
    }
}

#[test]
fn the_console_button_never_sends_an_audio_command_and_repeated_frames_keep_one_revision() {
    let (shortcut, endpoint) = Shortcut::pair();
    let v = Arc::new(sample());
    let (tx, rx) = mpsc::sync_channel(1);
    let bridge = Bridge {
        latest: Arc::new(Mutex::new(v.clone())),
        tx,
        stop: Arc::new(AtomicBool::new(false)),
        shortcut: endpoint,
    };
    let (feed, reader) = UnixDatagram::pair().unwrap();
    let (control, peer) = UnixDatagram::pair().unwrap();
    for socket in [&feed, &reader, &control, &peer] {
        socket.set_nonblocking(true).unwrap();
    }
    let mut client = Client::default();
    let mut encoder = Encoder::for_control();
    let now = Instant::now();
    let mut frame = [0; 2048];
    let mut tick = |client: &mut Client| {
        assert!(bridge
            .exchange(&feed, &control, client, &mut encoder, now)
            .unwrap());
        assert!(reader.recv(&mut frame).unwrap() > 216);
        (frame[42], frame[43], field(&frame, 208))
    };
    for invalid in [
        b"LXK1".as_slice(),
        b"LXK2\0\0!",
        b"LXK2\x04\0",
        b"LXK2\0\x02",
    ] {
        peer.send(invalid).unwrap();
        assert_eq!(tick(&mut client), (2, 0, 1));
        assert!(!shortcut.with(|s| s.toggle(false, true)));
    }
    peer.send(b"LXK2\0\0").unwrap();
    assert_eq!(tick(&mut client), (2, 0, 1));
    peer.send(b"LXK2\x01\0").unwrap();
    assert_eq!(tick(&mut client), (2, 0, 1));
    assert!(shortcut.with(|s| std::mem::take(&mut s.button)));
    assert!(shortcut.with(|s| s.toggle(false, true)));
    assert_eq!(tick(&mut client), (2, 1, 1));
    *bridge.latest.lock().unwrap() = Arc::new((*v).clone());
    peer.send(b"LXK2\x02\x01").unwrap();
    assert_eq!(tick(&mut client), (2, 1, 1));
    assert!(shortcut.with(|s| s.surface && !s.pending && !s.button));
    assert_eq!(client.last, 0);
    assert!(client.pending.is_none() && rx.try_recv().is_err());
    assert_eq!(&Encoder::default().frame(v, now)[42..44], &[0, 0]);
}

#[test]
fn an_unavailable_host_leaves_the_original_launch_with_gpui() {
    let mut s = ready();
    let mut token = Some("fixture".to_owned());
    assert!(!s.route(&mut token, true, Instant::now()));
    assert_eq!(token.as_deref(), Some("fixture"));
    s.wait_for_host = true;
    assert!(!s.route(&mut None, true, Instant::now()));
    assert!(!s.active());
}

#[test]
fn a_failed_open_only_returns_an_unspent_uncanceled_ticket() {
    let now = Instant::now();
    for cancel in [false, true] {
        let mut s = ready();
        s.activation.presented.store(true, Ordering::Release);
        let mut token = Some("fixture".to_owned());
        assert!(s.route(&mut token, true, now));
        assert!(token.is_none());
        if cancel {
            assert!(s.route(&mut None, true, now));
        }
        s.report(FAILED, 1);
        assert!(s.activation.map.is_none());
        assert_eq!(
            s.fallback.take().and_then(|t| t.native(now)).is_some(),
            !cancel
        );
    }
}

#[test]
fn equal_parities_never_reuse_the_same_opening() {
    let now = Instant::now();
    let mut s = ready();
    s.activation.presented.store(true, Ordering::Release);
    assert!(s.route(&mut Some("first".into()), true, now));
    s.report(ACTIVE, 1);
    assert!(s.route(&mut None, true, now));
    assert!(s.activation.map.is_none());
    s.report(CLOSED, 0);
    assert!(s.route(&mut Some("second".into()), true, now));
    assert_eq!((s.turn, s.parity), (3, 1));
    s.report(CLOSED, 1);
    assert!(s.activation.map.is_none());
}
