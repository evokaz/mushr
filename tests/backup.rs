use mushr::{
    automation::{AliasRule, AutomationRegistry, TriggerRule},
    config::{ConfigPaths, ConfigStore, Credential, WorldProfile},
    controls::Controls,
    layout::Layout,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "mushr-backup-test-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn store(&self, name: &str) -> ConfigStore {
        ConfigStore::new(ConfigPaths::new(self.0.join(name)))
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn populate(store: &ConfigStore) {
    store.ensure_directories().unwrap();
    let mut world = WorldProfile::new("town", "Town", "localhost", 4201);
    world.characters.push(mushr::config::CharacterProfile {
        id: "alice".into(),
        name: "Alice".into(),
        username: "Alice".into(),
        credential_key: Some("town/alice".into()),
        auto_login: true,
        login: Default::default(),
        logging: None,
        ..Default::default()
    });
    store.save_worlds(&[world]).unwrap();
    let mut credentials = store.load_credentials().unwrap();
    credentials.credentials.insert(
        "town/alice".into(),
        Credential {
            password: "secret".into(),
        },
    );
    store.save_credentials(&credentials).unwrap();
    let mut settings = store.load_settings().unwrap();
    settings.history.limit = 123;
    store.save_settings(&settings).unwrap();
    let mut automation = AutomationRegistry::default();
    automation
        .global_mut()
        .add_alias(AliasRule::new("hi", "say hello"));
    automation
        .character_mut("town", "alice")
        .add_trigger(TriggerRule::literal("greet", "hello", vec![]));
    fs::write(
        store.paths.root.join("automation.json"),
        automation.to_json().unwrap(),
    )
    .unwrap();
    fs::write(
        store.paths.layouts_directory().join("town-alice.json"),
        Layout::single("main").to_json().unwrap(),
    )
    .unwrap();
    Controls::new(store)
        .unwrap()
        .remap("help", Some("f1"), Some("f12"))
        .unwrap();
    fs::write(
        store.paths.history_directory().join("town-alice.history"),
        b"history",
    )
    .unwrap();
    fs::write(store.paths.root.join("open-sessions.json"), b"local tabs").unwrap();
    fs::write(store.paths.logs_directory().join("town.log"), b"log").unwrap();
}

#[test]
fn backup_transfers_configuration_and_credentials() {
    let dir = TestDir::new();
    let source = dir.store("source");
    populate(&source);
    let backup = dir.0.join("portable backup.json");
    source.export_backup(&backup).unwrap();
    let target = dir.store("target");
    target.ensure_directories().unwrap();
    fs::write(target.paths.history_directory().join("old.history"), b"old").unwrap();
    fs::write(target.paths.logs_directory().join("old.log"), b"keep").unwrap();
    let tabs = target.paths.root.join("open-sessions.json");
    assert!(target.export_backup(&tabs).is_err());
    fs::write(&tabs, b"old tabs").unwrap();
    target.import_backup(&backup).unwrap();
    assert!(!tabs.exists());
    assert_eq!(target.load_worlds().unwrap(), source.load_worlds().unwrap());
    assert_eq!(
        target.load_credentials().unwrap(),
        source.load_credentials().unwrap()
    );
    assert_eq!(
        target.load_settings().unwrap(),
        source.load_settings().unwrap()
    );
    for name in [
        "automation.json",
        "keybindings.json",
        "layouts/town-alice.json",
    ] {
        let target_json: serde_json::Value =
            serde_json::from_slice(&fs::read(target.paths.root.join(name)).unwrap()).unwrap();
        let source_json: serde_json::Value =
            serde_json::from_slice(&fs::read(source.paths.root.join(name)).unwrap()).unwrap();
        assert_eq!(target_json, source_json, "{name}");
    }
    assert!(
        !target
            .paths
            .history_directory()
            .join("old.history")
            .exists()
    );
    assert!(
        !target
            .paths
            .history_directory()
            .join("town-alice.history")
            .exists()
    );
    assert!(!target.paths.logs_directory().join("town.log").exists());
    assert_eq!(
        fs::read(target.paths.logs_directory().join("old.log")).unwrap(),
        b"keep"
    );
}

#[test]
fn reset_clears_configuration_and_history_preserving_logs_and_unrelated_files() {
    let dir = TestDir::new();
    let store = dir.store("source");
    populate(&store);
    fs::write(store.paths.root.join("unrelated.txt"), b"keep").unwrap();
    store.factory_reset().unwrap();
    assert!(!store.paths.root.join("open-sessions.json").exists());
    assert!(store.load_worlds().unwrap().is_empty());
    assert!(store.load_credentials().unwrap().credentials.is_empty());
    assert_eq!(store.load_settings().unwrap(), Default::default());
    assert!(!store.paths.root.join("automation.json").exists());
    assert!(!store.paths.root.join("keybindings.json").exists());
    assert!(
        !store
            .paths
            .layouts_directory()
            .join("town-alice.json")
            .exists()
    );
    assert!(
        !store
            .paths
            .history_directory()
            .join("town-alice.history")
            .exists()
    );
    assert_eq!(
        fs::read(store.paths.logs_directory().join("town.log")).unwrap(),
        b"log"
    );
    assert_eq!(
        fs::read(store.paths.root.join("unrelated.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn invalid_import_leaves_existing_configuration_intact() {
    let dir = TestDir::new();
    let store = dir.store("source");
    populate(&store);
    let worlds = store.load_worlds().unwrap();
    let credentials = store.load_credentials().unwrap();
    let invalid = dir.0.join("invalid.json");
    fs::write(&invalid, b"{ invalid json").unwrap();
    assert!(store.import_backup(&invalid).is_err());
    for bad in [
        serde_json::json!({"version": 1, "files": {"open-sessions.json": {}}}),
        serde_json::json!({"version": 999, "files": {}}),
        serde_json::json!({"version": 1, "files": {"layouts/../../outside.json": {}}}),
        serde_json::json!({"version": 1, "files": {"keybindings.json": {"mouse": "yes"}}}),
        serde_json::json!({"version": 1, "files": {"automation.json": false}}),
        serde_json::json!({"version": 1, "files": {"worlds.json": {"version":1,"data":null}}}),
    ] {
        fs::write(&invalid, bad.to_string()).unwrap();
        assert!(store.import_backup(&invalid).is_err(), "{bad}");
    }
    assert!(!dir.0.join("outside.json").exists());
    assert_eq!(
        fs::read(store.paths.root.join("open-sessions.json")).unwrap(),
        b"local tabs"
    );
    assert_eq!(store.load_worlds().unwrap(), worlds);
    assert_eq!(store.load_credentials().unwrap(), credentials);
    assert!(
        store
            .paths
            .history_directory()
            .join("town-alice.history")
            .exists()
    );
}

#[test]
fn export_never_overwrites_an_existing_file() {
    let dir = TestDir::new();
    let store = dir.store("source");
    populate(&store);
    let backup = dir.0.join("existing.json");
    fs::write(&backup, b"existing data").unwrap();
    assert!(store.export_backup(&backup).is_err());
    assert_eq!(fs::read(backup).unwrap(), b"existing data");
}

#[cfg(unix)]
#[test]
fn exported_backup_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new();
    let store = dir.store("source");
    populate(&store);
    let backup = dir.0.join("backup.json");
    store.export_backup(&backup).unwrap();
    assert_eq!(
        fs::metadata(backup).unwrap().permissions().mode() & 0o077,
        0
    );
}
