use mushr::config::{ConfigPaths, ConfigStore};
use mushr::controls::{Controls, Key};
use std::{fs, path::PathBuf, time::SystemTime};

fn store() -> (ConfigStore, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "mushr-arrow-test-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    (ConfigStore::new(ConfigPaths::new(&root)), root)
}

#[test]
fn legacy_arrow_bindings_migrate_and_custom_actions_survive() {
    let (store, root) = store();
    fs::write(
        root.join("keybindings.json"),
        r#"{"bindings":{"wordleft":"wordleft","wordright":"home"},"mouse":false}"#,
    )
    .unwrap();
    let mut controls = Controls::new(&store).unwrap();
    assert_eq!(
        controls.feed(b"\x1b[1;5D", false),
        vec![Key::Action("prev".into())]
    );
    assert_eq!(
        controls.feed(b"\x1b[1;5C", false),
        vec![Key::Action("home".into())]
    );
    assert!(!controls.mouse_enabled());
    controls.command("reset").unwrap();
    assert_eq!(
        controls.feed(b"\x1b[1;5C", false),
        vec![Key::Action("next".into())]
    );
    controls.command("unbind ctrl-right").unwrap();
    controls.command("bind ctrl-right wordright").unwrap();
    let mut reloaded = Controls::new(&store).unwrap();
    assert_eq!(
        reloaded.feed(b"\x1b[1;5C", false),
        vec![Key::Action("wordright".into())]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn absent_legacy_binding_remains_unbound() {
    let (store, root) = store();
    fs::write(root.join("keybindings.json"), r#"{"bindings":{}}"#).unwrap();
    let mut controls = Controls::new(&store).unwrap();
    assert!(controls.feed(b"\x1b[1;5D\x1b[1;5C", false).is_empty());
    fs::remove_dir_all(root).unwrap();
}
