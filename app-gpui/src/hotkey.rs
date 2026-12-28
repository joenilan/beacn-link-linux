//! System-wide shortcut for the Sound map, through the desktop's Global
//! Shortcuts portal: KDE asks once to confirm it, and the key can be changed
//! later in System Settings → Shortcuts. Without the portal, `linx --studio
//! --map` can be bound to a key by hand.
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

const SHORTCUT: &str = "sound-map";
/// Suggested key; the desktop may assign another or none.
const PREFERRED: &str = "CTRL+ALT+M";

pub(crate) struct Hotkey {
    pressed: Arc<AtomicBool>,
    presses: Option<UnboundedReceiver<()>>,
}
impl Hotkey {
    pub(crate) fn spawn() -> Self {
        let pressed = Arc::new(AtomicBool::new(false));
        let flag = pressed.clone();
        let (sender, receiver) = unbounded();
        let wake: UnboundedSender<()> = sender.clone();
        let _ = std::thread::Builder::new().name("linx-hotkey".into()).spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => return eprintln!("LinX shortcut unavailable: {error}"),
            };
            if let Err(error) = runtime.block_on(listen(flag, sender)) {
                eprintln!("LinX shortcut unavailable: {error}");
            }
            drop(wake);
        });
        Self { pressed, presses: Some(receiver) }
    }
    /// The shortcut was pressed since the last call.
    pub(crate) fn take(&self) -> bool {
        self.pressed.swap(false, Ordering::AcqRel)
    }
    /// Immediate wakeups for GUI event loops; headless keeps polling
    /// [`Self::take`] instead.
    pub(crate) fn take_presses(&mut self) -> Option<UnboundedReceiver<()>> {
        self.presses.take()
    }
}

async fn listen(pressed: Arc<AtomicBool>, wake: UnboundedSender<()>) -> ashpd::Result<()> {
    // A connection of its own: the portal ties the app ID to the connection
    // that registers it, before any other portal call on it.
    let connection = ashpd::zbus::Connection::session().await?;
    if let Ok(app) = ashpd::AppID::try_from("io.github.linx") {
        if let Err(error) = ashpd::register_host_app_with_connection(connection.clone(), app).await {
            eprintln!("LinX shortcut: app registration: {error}");
        }
    }
    let portal = GlobalShortcuts::with_connection(connection).await?;
    let session = portal.create_session(Default::default()).await?;
    // ashpd serializes Session as its object path but keeps path() private.
    // Shortcut IDs alone are only unique within a session.
    let Ok(serde_json::Value::String(path)) = serde_json::to_value(&session) else {
        eprintln!("LinX shortcut unavailable: missing session path");
        return Ok(());
    };
    let mut closed = session.receive_closed().await?;
    let mut activated = portal.receive_activated().await?;
    let shortcut = NewShortcut::new(SHORTCUT, "Open or close the LinX Sound map").preferred_trigger(PREFERRED);
    let bound = portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await?
        .response()?;
    let Some(binding) = bound.shortcuts().iter().find(|s| s.id() == SHORTCUT) else {
        eprintln!("LinX shortcut unavailable: no Sound Map binding");
        return Ok(());
    };
    eprintln!("LinX shortcut: {} = {}", binding.id(), binding.trigger_description());
    loop {
        use futures_util::future::{select, Either};
        let Either::Right((Some(event), _)) = select(closed.next(), activated.next()).await else {
            break;
        };
        if event.session_handle().as_str() == path && event.shortcut_id() == SHORTCUT {
            pressed.store(true, Ordering::Release);
            if wake.unbounded_send(()).is_err() {
                break;
            }
        }
    }
    Ok(())
}
