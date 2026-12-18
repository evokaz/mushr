use mushr::{
    config::{ConfigPaths, ConfigStore},
    profiles::{self, Player},
};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("mushr-filenames-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn profile_template_names_the_html_transcript() {
    let dir = TestDir::new();
    let store = ConfigStore::new(ConfigPaths::new(&dir.0));
    profiles::manage(&store, "world add town \"The Town\" localhost 4201 plain").unwrap();
    profiles::manage(&store, "character add town alice Alice Alice auto=off").unwrap();
    profiles::manage(&store, "character edit town alice logging=on ansi=on rotation=daily filename={world}-{char}-{date}.html").unwrap();

    let profile = profiles::list(&store)
        .into_iter()
        .map(|(_, profile)| profile)
        .find(|profile| profile.character.is_some())
        .unwrap();
    assert_eq!(
        profile
            .character
            .as_ref()
            .unwrap()
            .logging
            .as_ref()
            .unwrap()
            .filename
            .as_deref(),
        Some("{world}-{char}-{date}.html")
    );
    let mut player = Player::new(&store, &profile).unwrap();
    player.output_line("Hello from the world");
    drop(player);

    let files: Vec<_> = fs::read_dir(store.paths.logs_directory())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_str().unwrap();
    assert!(
        regex::Regex::new(r"^The Town-alice-\d{4}-\d{2}-\d{2}\.html$")
            .unwrap()
            .is_match(name),
        "{name}"
    );
    assert!(
        fs::read_to_string(&files[0])
            .unwrap()
            .contains("Hello from the world")
    );
}
