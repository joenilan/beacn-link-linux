use beacn_linx_core::preferences::Preferences;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "linx-prefs-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> PathBuf {
        self.0.join("linx/preferences")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn default_and_toggle_survive_reopen() {
    let fixture = Fixture::new();
    let (mut store, enabled) = Preferences::load(fixture.path()).unwrap();
    assert!(enabled);
    assert!(!fixture.path().exists()); // viewing never writes
    store.save(false).unwrap();
    let (mut reopened, enabled) = Preferences::load(fixture.path()).unwrap();
    assert!(!enabled);
    reopened.save(true).unwrap();
    assert!(Preferences::load(fixture.path()).unwrap().1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(fixture.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn unknown_settings_and_external_changes_are_preserved() {
    let fixture = Fixture::new();
    let (mut store, _) = Preferences::load(fixture.path()).unwrap();
    fs::create_dir_all(fixture.path().parent().unwrap()).unwrap();
    fs::write(fixture.path(), "future settings\n").unwrap();
    assert!(store.save(false).is_err());
    assert!(Preferences::load(fixture.path()).is_err());
    assert_eq!(
        fs::read_to_string(fixture.path()).unwrap(),
        "future settings\n"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_file_and_app_directory_are_refused() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    fs::create_dir(fixture.0.join("linx")).unwrap();
    let target = fixture.0.join("other");
    fs::write(&target, "keep").unwrap();
    symlink(&target, fixture.path()).unwrap();
    assert!(Preferences::load(fixture.path()).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    fs::remove_file(fixture.path()).unwrap();
    fs::remove_dir(fixture.0.join("linx")).unwrap();
    fs::create_dir(fixture.0.join("elsewhere")).unwrap();
    symlink(fixture.0.join("elsewhere"), fixture.0.join("linx")).unwrap();
    assert!(Preferences::load(fixture.path()).is_err());
}

#[test]
fn appearance_and_auto_connect_use_independent_private_records() {
    use beacn_linx_core::preferences::{Accent, AppearanceSettings};
    let fixture = Fixture::new();
    let path = fixture.path().with_file_name("appearance");
    let (mut audio, _) = Preferences::load(fixture.path()).unwrap();
    let mut windows = AppearanceSettings::load(path.clone()).unwrap();
    windows.set_light(false);
    assert!(!path.exists());
    audio.save(false).unwrap();
    let original = fs::read(fixture.path()).unwrap();
    windows.set_minimal(true);
    windows.set_accent(Accent::Rose);
    windows.set_light(true);
    assert!(!windows.unsaved());
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
    audio.save(true).unwrap();
    let reopened = AppearanceSettings::load(path.clone()).unwrap();
    assert_eq!(reopened.current(), windows.current());
    assert!(reopened.current().minimal && reopened.current().light);
    assert_eq!(reopened.current().accent, Accent::Rose);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn appearance_conflict_keeps_the_session_and_preserves_the_external_file() {
    use beacn_linx_core::preferences::AppearanceSettings;
    let fixture = Fixture::new();
    let path = fixture.path().with_file_name("appearance");
    let mut windows = AppearanceSettings::load(path.clone()).unwrap();
    windows.set_light(true);
    fs::write(&path, "external settings\n").unwrap();
    windows.set_minimal(true);
    windows.set_light(false);
    assert!(windows.unsaved() && windows.current().minimal && !windows.current().light);
    assert!(AppearanceSettings::load(path.clone()).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "external settings\n");
    assert!(!fixture.path().exists());
}

#[cfg(unix)]
#[test]
fn appearance_refuses_oversize_and_linked_files() {
    use beacn_linx_core::preferences::AppearanceSettings;
    let fixture = Fixture::new();
    let path = fixture.path().with_file_name("appearance");
    fs::create_dir(fixture.0.join("linx")).unwrap();
    fs::write(fixture.path(), vec![0; 4097]).unwrap();
    assert!(AppearanceSettings::load(fixture.path()).is_err());
    std::os::unix::fs::symlink(fixture.path(), &path).unwrap();
    assert!(AppearanceSettings::load(path).is_err());
}
