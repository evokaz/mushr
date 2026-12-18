//! Portable configuration backups. History and logs stay on the device.
use super::*;
use serde_json::Value;
use std::cell::Cell;

const FILES: &[&str] = &[
    "worlds.json",
    "credentials.json",
    "settings.json",
    "appearance.json",
    "protocols.json",
    "keybindings.json",
    "automation.json",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    version: u32,
    files: BTreeMap<String, Value>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn allowed(name: &str) -> bool {
    if FILES.contains(&name) {
        return true;
    }
    let Some(file) = name.strip_prefix("layouts/") else {
        return false;
    };
    file.ends_with(".json")
        && !file.starts_with('.')
        && file
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

// Only touch application-owned files. Reject links instead of following them.
fn regular(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(invalid(format!(
            "Expected a regular file: {}",
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(invalid(format!("Expected a directory: {}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn config_names(root: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for &name in FILES {
        if regular(&root.join(name))? {
            names.push(name.to_owned());
        }
    }
    let layouts = root.join("layouts");
    if directory(&layouts)? {
        for entry in fs::read_dir(layouts)? {
            let entry = entry?;
            let name = format!("layouts/{}", entry.file_name().to_string_lossy());
            if allowed(&name) && regular(&entry.path())? {
                names.push(name);
            }
        }
    }
    Ok(names)
}

fn validate_file(name: &str, value: &Value) -> io::Result<()> {
    let json = || serde_json::to_string(value).map_err(|e| invalid(e.to_string()));
    let bad = |e: serde_json::Error| invalid(format!("{name}: {e}"));
    match name {
        "worlds.json" => {
            let data: ConfigFile<Vec<WorldProfile>> = serde_json::from_value(value.clone())
                .map_err(|e| invalid(format!("{name}: {e}")))?;
            check_version(data.version, Path::new(name))?;
        }
        "credentials.json" => {
            let data: ConfigFile<CredentialsFile> = serde_json::from_value(value.clone())
                .map_err(|e| invalid(format!("{name}: {e}")))?;
            check_version(data.version, Path::new(name))?;
        }
        "settings.json" => {
            let data: ConfigFile<GlobalSettings> = serde_json::from_value(value.clone())
                .map_err(|e| invalid(format!("{name}: {e}")))?;
            check_version(data.version, Path::new(name))?;
        }
        "automation.json" => {
            let registry =
                crate::automation::AutomationRegistry::from_json(&json()?).map_err(bad)?;
            // Compile all scopes so invalid trigger patterns cannot be installed.
            for rules in std::iter::once(&registry.global)
                .chain(registry.worlds.values())
                .chain(
                    registry
                        .characters
                        .values()
                        .flat_map(|characters| characters.values()),
                )
            {
                rules.trigger_set().map_err(|e| invalid(e.to_string()))?;
            }
        }
        "protocols.json" => {
            serde_json::from_value::<BTreeMap<String, (bool, bool)>>(value.clone()).map_err(bad)?;
        }
        "appearance.json" => {
            serde_json::from_value::<Appearance>(value.clone()).map_err(bad)?;
        }
        _ if name.starts_with("layouts/") && name.ends_with(".meta.json") => {
            serde_json::from_value::<crate::panes::PaneMetadata>(value.clone()).map_err(bad)?;
        }
        _ if name.starts_with("layouts/") => {
            crate::layout::Layout::from_json(&json()?).map_err(bad)?;
        }
        _ => {}
    }
    Ok(())
}

struct Stage(PathBuf, Cell<bool>);
impl Stage {
    fn new(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = root.join(format!(".config-stage-{}-{nonce}", std::process::id()));
        fs::create_dir(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = fs::set_permissions(&path, fs::Permissions::from_mode(0o700)) {
                let _ = fs::remove_dir(&path);
                return Err(e);
            }
        }
        Ok(Self(path, Cell::new(false)))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // A failed rollback must never erase the only remaining copy.
        if self.1.get() {
            return;
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl ConfigStore {
    /// Create a new private backup file. Existing files are never overwritten.
    pub fn export_backup(&self, path: &Path) -> io::Result<()> {
        // Protect managed paths even when the target file does not exist yet.
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = fs::canonicalize(parent)?;
        if self.paths.root.exists() {
            let root = fs::canonicalize(&self.paths.root)?;
            let managed_file =
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        OPEN_SESSIONS_FILE.eq_ignore_ascii_case(name)
                            || FILES.iter().any(|file| file.eq_ignore_ascii_case(name))
                    });
            if (parent == root && managed_file)
                || parent.starts_with(root.join("layouts"))
                || parent.starts_with(root.join("history"))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Save the backup outside the configuration directory",
                ));
            }
        }
        let mut files = BTreeMap::new();
        for name in config_names(&self.paths.root)? {
            let value: Value = read_json(&self.paths.root.join(&name))?;
            validate_file(&name, &value)?;
            files.insert(name, value);
        }
        let bytes = serde_json::to_vec_pretty(&Backup {
            version: CONFIG_VERSION,
            files,
        })
        .map_err(|e| invalid(e.to_string()))?;
        #[cfg(windows)]
        let mut file = private_file(path)?;
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?
        };
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }

    pub fn import_backup(&self, path: &Path) -> io::Result<()> {
        let backup: Backup = read_json(path)?;
        check_version(backup.version, path)?;
        for (name, value) in &backup.files {
            if !allowed(name) {
                return Err(invalid(format!("Unexpected backup entry: {name}")));
            }
            validate_file(name, value)?;
        }
        let stage = Stage::new(&self.paths.root)?;
        let candidate = stage.0.join("candidate");
        fs::create_dir(&candidate)?;
        for (name, value) in &backup.files {
            write_json_atomic(&candidate.join(name), value, true)?;
        }
        let candidate_store = ConfigStore::new(ConfigPaths::new(&candidate));
        candidate_store.load_worlds()?;
        candidate_store.load_credentials()?;
        candidate_store.load_settings()?;
        crate::controls::Controls::new(&candidate_store).map_err(io::Error::other)?;
        self.replace_config(&stage, Some((&candidate, &backup.files)))
    }

    /// Remove application configuration and command history, leaving logs intact.
    pub fn factory_reset(&self) -> io::Result<()> {
        let stage = Stage::new(&self.paths.root)?;
        self.replace_config(&stage, None)
    }

    fn replace_config(
        &self,
        stage: &Stage,
        candidate: Option<(&Path, &BTreeMap<String, Value>)>,
    ) -> io::Result<()> {
        let root = &self.paths.root;
        let mut names = config_names(root)?;
        // Open tabs are local to this configuration and never travel in backups.
        if regular(&root.join(OPEN_SESSIONS_FILE))? {
            names.push(OPEN_SESSIONS_FILE.into());
        }
        let history = self.paths.history_directory();
        if directory(&history)? {
            for entry in fs::read_dir(&history)? {
                let entry = entry?;
                let name = format!("history/{}", entry.file_name().to_string_lossy());
                if name.ends_with(".history") && regular(&entry.path())? {
                    names.push(name);
                }
            }
        }
        let previous = stage.0.join("previous");
        fs::create_dir(&previous)?;
        let mut moved = Vec::new();
        let mut installed = Vec::new();
        let result = (|| {
            for name in &names {
                let dest = previous.join(name);
                fs::create_dir_all(dest.parent().unwrap())?;
                fs::rename(root.join(name), &dest)?;
                moved.push(name.clone());
            }
            if let Some((source, files)) = candidate {
                for name in files.keys() {
                    let dest = root.join(name);
                    fs::create_dir_all(dest.parent().unwrap())?;
                    fs::rename(source.join(name), &dest)?;
                    installed.push(name.clone());
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut rollback_error = None;
            for name in installed.iter().rev() {
                if let Err(e) = fs::remove_file(root.join(name)) {
                    rollback_error = Some(e);
                }
            }
            for name in moved.iter().rev() {
                if let Err(e) = fs::rename(previous.join(name), root.join(name)) {
                    rollback_error = Some(e);
                }
            }
            if let Some(e) = rollback_error {
                stage.1.set(true);
                return Err(io::Error::other(format!(
                    "{error}; rollback failed: {e}; recovery at {}",
                    previous.display()
                )));
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_install_restores_previous_configuration() {
        let root = std::env::temp_dir().join(format!(
            "mushr-backup-rollback-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let world = WorldProfile::new("one", "One", "localhost", 1234);
        store.save_worlds(std::slice::from_ref(&world)).unwrap();
        fs::create_dir_all(store.paths.history_directory()).unwrap();
        let history = store.paths.history_directory().join("one-manual.history");
        fs::write(&history, "history").unwrap();
        let stage = Stage::new(&root).unwrap();
        let files = BTreeMap::from([("worlds.json".to_owned(), Value::Null)]);
        // The missing source forces installation to fail after moving old files.
        assert!(
            store
                .replace_config(&stage, Some((&root.join("missing"), &files)))
                .is_err()
        );
        assert_eq!(store.load_worlds().unwrap(), vec![world]);
        assert_eq!(fs::read_to_string(history).unwrap(), "history");
        drop(stage);
        fs::remove_dir_all(root).unwrap();
    }
}
