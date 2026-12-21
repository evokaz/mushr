//! Persistent mushr configuration.
//!
//! Configuration is deliberately kept in a few small, human-readable JSON files.
//! Secrets live in a separate file so exporting or sharing `worlds.json` does not
//! accidentally disclose passwords. Files are written through a same-directory
//! temporary file and rename, which keeps a completed previous file available when
//! a process is interrupted during a save.

pub mod protocols;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const CONFIG_VERSION: u32 = 1;
pub const OPEN_SESSIONS_FILE: &str = "open-sessions.json";

mod backup;

// Appearance was extended one field at a time. Accept older saved tuples on
// startup and when transferring a configuration between devices.
#[derive(Deserialize)]
#[serde(untagged)]
enum Appearance {
    Current(u8, bool, u16, u16, u16, bool, bool, bool),
    InputWidth(u8, bool, u16, u16, u16),
    OutputWidth(u8, bool, u16, u16),
    InputHeight(u8, bool, u16),
    Original(u8, bool),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum LoginMode {
    #[default]
    Manual,
    Template,
    Prompts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum Security {
    #[default]
    Plain,
    Tls,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogRotation {
    #[default]
    PerConnection,
    Daily,
    Continuous,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoggingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_log_timestamps")]
    pub timestamps: bool,
    #[serde(default)]
    pub include_commands: bool,
    #[serde(default)]
    pub preserve_ansi: bool,
    #[serde(default)]
    pub directory: Option<String>,
    /// Filename template with `{world}`, `{char}` (or `{character}`) and
    /// `{date}` (UTC, YYYY-MM-DD). The directory is configured separately.
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub rotation: LogRotation,
}

fn default_log_timestamps() -> bool {
    true
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            timestamps: true,
            include_commands: false,
            preserve_ansi: false,
            directory: None,
            filename: None,
            rotation: LogRotation::PerConnection,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryConfig {
    #[serde(default = "default_history_limit")]
    pub limit: usize,
    #[serde(default)]
    pub persist: bool,
}

fn default_history_limit() -> usize {
    1_000
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            limit: default_history_limit(),
            persist: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CharacterLogin {
    pub mode: Option<LoginMode>,
    pub template: Option<String>,
    pub username_prompt: Option<String>,
    pub password_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CharacterProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub username: String,
    /// Key into `credentials.json`; the password itself is never persisted here.
    #[serde(default)]
    pub credential_key: Option<String>,
    #[serde(default)]
    pub auto_login: bool,
    #[serde(default)]
    pub connect_at_startup: bool,
    /// Minutes of user inactivity before sending `idle_send`. Zero disables it.
    #[serde(default)]
    pub idle_minutes: u32,
    #[serde(default)]
    pub idle_send: String,
    #[serde(default)]
    pub login: CharacterLogin,
    /// Character-level overrides. `None` inherits the world setting.
    #[serde(default)]
    pub logging: Option<LoggingConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorldProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub security: Security,
    #[serde(default)]
    pub auto_connect: bool,
    #[serde(default)]
    pub connect_at_startup: bool,
    /// Minutes of user inactivity before sending `idle_send`. Zero disables it.
    #[serde(default)]
    pub idle_minutes: u32,
    #[serde(default)]
    pub idle_send: String,
    #[serde(default)]
    pub login_mode: LoginMode,
    /// A template such as `connect {name} {password}` for MUSH/MUX worlds.
    #[serde(default)]
    pub connect_template: Option<String>,
    #[serde(default = "default_username_prompt")]
    pub username_prompt: String,
    #[serde(default = "default_password_prompt")]
    pub password_prompt: String,
    #[serde(default)]
    pub characters: Vec<CharacterProfile>,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default = "default_true")]
    pub inherit_logging: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlobalSettings {
    /// Legacy logging defaults used to load worlds that still reference them.
    #[serde(default, skip_serializing_if = "is_default_logging")]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub history: HistoryConfig,
    #[serde(default)]
    pub persist_scrollback: bool,
}

fn is_default_logging(logging: &LoggingConfig) -> bool {
    *logging == LoggingConfig::default()
}

fn default_username_prompt() -> String {
    "name".to_owned()
}
fn default_password_prompt() -> String {
    "password".to_owned()
}

impl WorldProfile {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            port,
            security: Security::Plain,
            auto_connect: false,
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
            login_mode: LoginMode::Manual,
            connect_template: None,
            username_prompt: default_username_prompt(),
            password_prompt: default_password_prompt(),
            characters: Vec::new(),
            logging: LoggingConfig::default(),
            inherit_logging: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Credential {
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ConfigFile<T> {
    pub version: u32,
    pub data: T,
}

/// A locally opened connection. Saved worlds are resolved by ID on startup.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionTarget {
    World {
        world_id: String,
        character_id: Option<String>,
    },
    Quick {
        host: String,
        port: u16,
        tls: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenSession {
    pub target: SessionTarget,
    #[serde(default)]
    pub disconnected: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenSessions {
    pub sessions: Vec<OpenSession>,
    #[serde(default)]
    pub active: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct CredentialsFile {
    pub credentials: BTreeMap<String, Credential>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigPaths {
    pub root: PathBuf,
}

impl ConfigPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_location() -> Self {
        Self::new(default_config_directory())
    }
    pub fn worlds(&self) -> PathBuf {
        self.root.join("worlds.json")
    }
    pub fn credentials(&self) -> PathBuf {
        self.root.join("credentials.json")
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn history_directory(&self) -> PathBuf {
        self.root.join("history")
    }
    pub fn layouts_directory(&self) -> PathBuf {
        self.root.join("layouts")
    }
    pub fn logs_directory(&self) -> PathBuf {
        self.root.join("logs")
    }
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    pub paths: ConfigPaths,
}

impl ConfigStore {
    pub fn new(paths: ConfigPaths) -> Self {
        Self { paths }
    }
    pub fn at_default_location() -> Self {
        Self::new(ConfigPaths::default_location())
    }

    pub fn load_open_sessions(&self) -> io::Result<OpenSessions> {
        let path = self.paths.root.join(OPEN_SESSIONS_FILE);
        if !path.exists() {
            return Ok(OpenSessions::default());
        }
        let envelope: ConfigFile<OpenSessions> = read_json(&path)?;
        check_version(envelope.version, &path)?;
        Ok(envelope.data)
    }

    pub fn save_open_sessions(&self, sessions: &OpenSessions) -> io::Result<()> {
        write_json_atomic(
            &self.paths.root.join(OPEN_SESSIONS_FILE),
            &ConfigFile {
                version: CONFIG_VERSION,
                data: sessions,
            },
            true,
        )
    }

    pub fn load_appearance(&self) -> (u8, bool, u16, u16, u16, bool, bool, bool) {
        use Appearance::*;
        let (theme, status, height, output, input, online, idle, typed) =
            match read_json(&self.paths.root.join("appearance.json")) {
                Ok(Current(t, s, h, o, i, a, b, c)) => (t, s, h, o, i, a, b, c),
                Ok(InputWidth(t, s, h, o, i)) => (t, s, h, o, i, true, true, true),
                Ok(OutputWidth(t, s, h, o)) => (t, s, h, o, 80, true, true, true),
                Ok(InputHeight(t, s, h)) => (t, s, h, 80, 80, true, true, true),
                Ok(Original(t, s)) => (t, s, 1, 80, 80, true, true, true),
                Err(_) => (36, true, 1, 80, 80, true, true, true),
            };
        (
            theme,
            status,
            height.clamp(1, 20),
            output.max(2),
            input.max(2),
            online,
            idle,
            typed,
        )
    }

    pub fn load_worlds(&self) -> io::Result<Vec<WorldProfile>> {
        load_worlds(&self.paths.worlds())
    }
    pub fn save_worlds(&self, worlds: &[WorldProfile]) -> io::Result<()> {
        save_worlds(&self.paths.worlds(), worlds)
    }
    pub fn load_credentials(&self) -> io::Result<CredentialsFile> {
        load_credentials(&self.paths.credentials())
    }
    pub fn save_credentials(&self, credentials: &CredentialsFile) -> io::Result<()> {
        save_credentials(&self.paths.credentials(), credentials)
    }
    pub fn load_settings(&self) -> io::Result<GlobalSettings> {
        load_settings(&self.paths.settings())
    }
    pub fn save_settings(&self, settings: &GlobalSettings) -> io::Result<()> {
        save_settings(&self.paths.settings(), settings)
    }

    pub fn ensure_directories(&self) -> io::Result<()> {
        fs::create_dir_all(&self.paths.root)?;
        for directory in [
            self.paths.history_directory(),
            self.paths.layouts_directory(),
            self.paths.logs_directory(),
        ] {
            fs::create_dir_all(directory)?;
        }
        Ok(())
    }
}

/// Return the platform's conventional per-user application data directory.
pub fn default_config_directory() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/mushr");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(app_data) = std::env::var_os("APPDATA") {
            return PathBuf::from(app_data).join("mushr");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("mushr");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config/mushr");
    }
    PathBuf::from(".mushr")
}

pub fn load_worlds(path: &Path) -> io::Result<Vec<WorldProfile>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let envelope: ConfigFile<Vec<WorldProfile>> = read_json(path)?;
    check_version(envelope.version, path)?;
    let mut worlds = envelope.data;
    // Older worlds could inherit the global logging configuration. Resolve it
    // when loading so subsequent world saves retain the existing behavior.
    if worlds.iter().any(|world| world.inherit_logging) {
        let settings_path = path.with_file_name("settings.json");
        let logging = load_settings(&settings_path)?.logging;
        for world in &mut worlds {
            if world.inherit_logging {
                world.logging = logging.clone();
                world.inherit_logging = false;
            }
        }
    }
    Ok(worlds)
}

pub fn save_worlds(path: &Path, worlds: &[WorldProfile]) -> io::Result<()> {
    let envelope = ConfigFile {
        version: CONFIG_VERSION,
        data: worlds.to_vec(),
    };
    write_json_atomic(path, &envelope, false)
}

pub fn load_credentials(path: &Path) -> io::Result<CredentialsFile> {
    if !path.exists() {
        return Ok(CredentialsFile::default());
    }
    let envelope: ConfigFile<CredentialsFile> = read_json(path)?;
    check_version(envelope.version, path)?;
    Ok(envelope.data)
}

pub fn save_credentials(path: &Path, credentials: &CredentialsFile) -> io::Result<()> {
    write_json_atomic(
        path,
        &ConfigFile {
            version: CONFIG_VERSION,
            data: credentials,
        },
        true,
    )
}

pub fn load_settings(path: &Path) -> io::Result<GlobalSettings> {
    if !path.exists() {
        return Ok(GlobalSettings::default());
    }
    let envelope: ConfigFile<GlobalSettings> = read_json(path)?;
    check_version(envelope.version, path)?;
    Ok(envelope.data)
}

pub fn save_settings(path: &Path, settings: &GlobalSettings) -> io::Result<()> {
    let envelope = ConfigFile {
        version: CONFIG_VERSION,
        data: settings.clone(),
    };
    write_json_atomic(path, &envelope, false)
}

#[cfg(windows)]
fn private_file(path: &Path) -> io::Result<File> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
        Security::{
            Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{CREATE_NEW, CreateFileW, GetVolumeInformationByHandleW},
    };
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // Protected DACL granting full file access to the owner rights SID only.
    let acl: Vec<_> = "D:P(A;;FA;;;OW)".encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: both UTF-16 strings are terminated and all pointers live through
    // CreateFileW. The returned file owns its handle, the descriptor is copied.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            &attrs,
            CREATE_NEW,
            0,
            null_mut(),
        );
        let error = io::Error::last_os_error();
        LocalFree(descriptor);
        if h == INVALID_HANDLE_VALUE {
            return Err(error);
        }
        let file = File::from_raw_handle(h);
        let mut flags = 0;
        if GetVolumeInformationByHandleW(
            h,
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        ) == 0
            || flags & 8 == 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Cannot verify persistent access controls for private file",
            ));
        }
        Ok(file)
    }
}

fn check_version(version: u32, path: &Path) -> io::Result<()> {
    if version == CONFIG_VERSION {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "unsupported configuration version {version} in {}",
            path.display()
        ),
    ))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let mut file = File::open(path)?;
    let mut contents = String::new();
    file.read_to_string(&mut contents)?;
    serde_json::from_str(&contents).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid JSON in {}: {error}", path.display()),
        )
    })
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T, private: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = path.with_extension(format!("tmp-{}-{nonce}", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let write_result = (|| {
        #[cfg(windows)]
        let mut file = if private {
            private_file(&temporary)?
        } else {
            options.open(&temporary)?
        };
        #[cfg(unix)]
        let mut file = options.open(&temporary)?;
        file.write_all(&json)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&temporary, path)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_defaults_and_customization() {
        let defaults: GlobalSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.history.limit, 1_000);
        assert!(!defaults.history.persist);
        let custom: GlobalSettings =
            serde_json::from_str(r#"{"history":{"limit":123,"persist":true}}"#).unwrap();
        assert_eq!(custom.history.limit, 123);
        assert!(custom.history.persist);
    }

    fn test_directory(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "mushr-config-test-{}-{}",
            std::process::id(),
            label
        ));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn appearance_preserves_legacy_values_and_defaults_counters() {
        let root = test_directory("legacy-appearance");
        fs::create_dir_all(&root).unwrap();
        let store = ConfigStore::new(ConfigPaths::new(&root));
        fs::write(root.join("appearance.json"), "[32,false,3,100,90]").unwrap();
        assert_eq!(
            store.load_appearance(),
            (32, false, 3, 100, 90, true, true, true)
        );
        fs::write(
            root.join("appearance.json"),
            "[32,false,3,100,90,false,true,false]",
        )
        .unwrap();
        assert_eq!(
            store.load_appearance(),
            (32, false, 3, 100, 90, false, true, false)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_global_logging_is_resolved_for_each_world() {
        let root = test_directory("legacy-logging");
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut inherited = WorldProfile::new("one", "One", "localhost", 1);
        inherited.inherit_logging = true;
        let mut explicit = WorldProfile::new("two", "Two", "localhost", 2);
        explicit.logging.include_commands = true;
        store.save_worlds(&[inherited, explicit.clone()]).unwrap();
        let mut settings = GlobalSettings::default();
        settings.logging.enabled = true;
        store.save_settings(&settings).unwrap();
        let worlds = store.load_worlds().unwrap();
        assert!(worlds[0].logging.enabled);
        assert!(!worlds[0].inherit_logging);
        assert_eq!(worlds[1], explicit);
        store.save_worlds(&worlds).unwrap();
        assert_eq!(store.load_worlds().unwrap(), worlds);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn worlds_round_trip_with_defaults() {
        let root = test_directory("roundtrip");
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut world = WorldProfile::new("ares", "AresMUSH", "example.invalid", 4201);
        world.security = Security::Tls;
        world.characters.push(CharacterProfile {
            id: "nimvale".into(),
            name: "Nimvale".into(),
            username: "Nimvale".into(),
            credential_key: Some("ares/nimvale".into()),
            auto_login: true,
            login: Default::default(),
            logging: None,
            ..Default::default()
        });
        let mut legacy = serde_json::to_value(&world).unwrap();
        legacy.as_object_mut().unwrap().remove("auto_connect");
        for field in ["connect_at_startup", "idle_minutes", "idle_send"] {
            legacy.as_object_mut().unwrap().remove(field);
            legacy["characters"][0]
                .as_object_mut()
                .unwrap()
                .remove(field);
        }
        legacy["inherit_history"] = serde_json::json!(false);
        legacy["history"] = serde_json::json!({"limit": 25, "persist": true});
        legacy["characters"][0]["history"] = serde_json::json!({"limit": 50});
        assert_eq!(
            serde_json::from_value::<WorldProfile>(legacy).unwrap(),
            world
        );
        store.save_worlds(&[world.clone()]).unwrap();
        assert_eq!(store.load_worlds().unwrap(), vec![world]);
        let text = fs::read_to_string(store.paths.worlds()).unwrap();
        assert!(text.contains("\"version\": 1"));
        assert!(!text.contains("history"));
        assert!(!text.contains("secret"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn credentials_are_separate_and_round_trip() {
        let root = test_directory("credentials");
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut credentials = CredentialsFile::default();
        credentials.credentials.insert(
            "world/character".into(),
            Credential {
                password: "secret".into(),
            },
        );
        store.save_credentials(&credentials).unwrap();
        assert_eq!(store.load_credentials().unwrap(), credentials);
        assert!(!store.paths.worlds().exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(store.paths.credentials())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unsupported_versions_are_rejected() {
        let root = test_directory("version");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("worlds.json"), r#"{"version":99,"data":[]}"#).unwrap();
        let error = load_worlds(&root.join("worlds.json")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let _ = fs::remove_dir_all(root);
    }
}
