//! Keyboard, mouse, paste, and configurable shortcut decoding.
//!
//! The decoder accepts arbitrary input fragments. Escape sequences may span
//! calls to [`Controls::feed`], which matters when stdin is read one byte at a time.

use crate::config::ConfigStore;
pub use crate::terminal::Screen;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::PathBuf};

/// A decoded user input event. Mouse coordinates are zero based.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Key {
    Text(char),
    Shortcut(String),
    Paste(String),
    TerminalFocus(bool),
    Mouse(usize, usize, u16, bool),
    Action(String),
}

/// Menu labels and command templates used by a future menu renderer.
pub const MENU: &[(&str, &str)] = &[
    ("Bind shortcut", "bind <key> <action>"),
    ("Unbind shortcut", "unbind <key>"),
    ("Reset shortcuts", "reset"),
    ("Enable mouse", "mouse on"),
    ("Disable mouse", "mouse off"),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ControlsFile {
    #[serde(default = "default_bindings")]
    bindings: BTreeMap<String, String>,
    #[serde(default = "default_mouse")]
    mouse: bool,
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    copy_mode_migrated: bool,
}

fn default_mouse() -> bool {
    true
}
fn default_bindings() -> BTreeMap<String, String> {
    [
        ("f1", "help"),
        ("f2", "menu"),
        ("f3", "worlds"),
        ("f4", "history"),
        ("f5", "split"),
        ("f6", "nextpane"),
        ("f7", "prev"),
        ("f8", "next"),
        ("f9", "quick"),
        ("f10", "quit"),
        ("f11", "hide"),
        ("up", "up"),
        ("down", "down"),
        ("left", "left"),
        ("right", "right"),
        ("home", "home"),
        ("end", "end"),
        ("delete", "delete"),
        ("backspace", "backspace"),
        ("enter", "enter"),
        ("esc", "esc"),
        ("tab", "tab"),
        ("pageup", "pageup"),
        ("pagedown", "pagedown"),
        ("live", "live"),
        ("ctrl-left", "prev"),
        ("ctrl-right", "next"),
        ("ctrl-c", "interrupt"),
        ("ctrl-g", "copy-mode"),
        ("alt-1", "select1"),
        ("alt-2", "select2"),
        ("alt-3", "select3"),
        ("alt-4", "select4"),
        ("alt-5", "select5"),
        ("alt-6", "select6"),
        ("alt-7", "select7"),
        ("alt-8", "select8"),
        ("alt-9", "select9"),
    ]
    .into_iter()
    .map(|(key, action)| (key.to_owned(), action.to_owned()))
    .collect()
}
pub const ACTIONS: &[&str] = &[
    "help",
    "menu",
    "worlds",
    "history",
    "split",
    "nextpane",
    "prev",
    "next",
    "quit",
    "quick",
    "hide",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "wordleft",
    "wordright",
    "delete",
    "backspace",
    "enter",
    "esc",
    "tab",
    "pageup",
    "pagedown",
    "live",
    "select1",
    "select2",
    "select3",
    "select4",
    "select5",
    "select6",
    "select7",
    "select8",
    "select9",
    "interrupt",
    "copy-mode",
];
fn allowed_action(action: &str) -> bool {
    ACTIONS.contains(&action)
}

pub struct Controls {
    bindings: BTreeMap<String, String>,
    order: Vec<String>,
    mouse: bool,
    pending: Vec<u8>,
    paste: Option<Vec<u8>>,
    path: PathBuf,
}

impl Controls {
    pub fn new(store: &ConfigStore) -> Result<Self, String> {
        let path = store.paths.root.join("keybindings.json");
        let file = match fs::read_to_string(&path) {
            Ok(value) => serde_json::from_str::<ControlsFile>(&value)
                .map_err(|error| format!("could not parse {}: {error}", path.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => ControlsFile {
                bindings: default_bindings(),
                mouse: default_mouse(),
                order: Vec::new(),
                copy_mode_migrated: true,
            },
            Err(error) => return Err(format!("could not read {}: {error}", path.display())),
        };
        let mut saved_bindings = file.bindings;
        // Add the new default to older files without overwriting a custom binding.
        if !file.copy_mode_migrated {
            saved_bindings
                .entry("ctrl-g".into())
                .or_insert_with(|| "copy-mode".into());
        }
        // Older versions named the Ctrl-arrow keys after their editing actions.
        // Preserve custom actions and leave unbound keys absent.
        for (old, key, new_action) in [
            ("wordleft", "ctrl-left", "prev"),
            ("wordright", "ctrl-right", "next"),
        ] {
            if let Some(action) = saved_bindings.remove(old) {
                saved_bindings.entry(key.into()).or_insert_with(|| {
                    if action == old {
                        new_action.into()
                    } else {
                        action
                    }
                });
            }
        }
        let mut bindings = BTreeMap::new();
        for (key, action) in saved_bindings {
            if !valid_key_name(&key) {
                return Err(format!("invalid key binding name: {key}"));
            }
            if !allowed_action(&action) {
                return Err(format!("invalid shortcut action: {action}"));
            }
            bindings.insert(key, action);
        }
        let mut order = Vec::new();
        // Prefer function keys for existing files without an explicit order.
        for key in file
            .order
            .into_iter()
            .chain(["f7".into(), "f8".into()])
            .chain(bindings.keys().cloned())
        {
            if bindings.contains_key(&key) && !order.contains(&key) {
                order.push(key);
            }
        }
        Ok(Self {
            bindings,
            order,
            mouse: file.mouse,
            pending: Vec::new(),
            paste: None,
            path,
        })
    }
    pub fn mouse_enabled(&self) -> bool {
        self.mouse
    }

    /// Decode keyboard and SGR mouse input. `timeout` means that no byte is expected immediately.
    pub fn feed(&mut self, bytes: &[u8], timeout: bool) -> Vec<Key> {
        self.feed_mode(bytes, timeout, false)
    }

    /// Decode physical shortcut keys without applying the current bindings.
    pub fn feed_raw(&mut self, bytes: &[u8], timeout: bool) -> Vec<Key> {
        self.feed_mode(bytes, timeout, true)
    }

    fn feed_mode(&mut self, bytes: &[u8], timeout: bool, raw: bool) -> Vec<Key> {
        self.pending.extend_from_slice(bytes);
        let mut result = Vec::new();
        loop {
            if self.paste.is_some() {
                const END: &[u8] = b"\x1b[201~";
                if let Some(index) = find_bytes(self.paste.as_ref().expect("checked above"), END) {
                    let paste = self.paste.take().expect("checked above");
                    let body = paste[..index].to_vec();
                    let trailing = paste[index + END.len()..].to_vec();
                    self.pending.splice(0..0, trailing);
                    result.push(Key::Paste(String::from_utf8_lossy(&body).into_owned()));
                    continue;
                }
                if self.pending.is_empty() {
                    break;
                }
                let paste = self.paste.as_mut().expect("checked above");
                paste.append(&mut self.pending);
                if paste.len() > 1024 * 1024 {
                    let body = paste.split_off(1024 * 1024);
                    result.push(Key::Paste(String::from_utf8_lossy(paste).into_owned()));
                    *paste = body;
                }
                continue;
            }
            if self.pending.is_empty() {
                break;
            }
            if let [0x1b, b'[', focus @ (b'I' | b'O'), ..] = self.pending.as_slice() {
                result.push(Key::TerminalFocus(*focus == b'I'));
                self.pending.drain(..3);
                continue;
            }
            if self.pending[0] == 0x1b {
                match decode_escape(&self.pending, timeout) {
                    Decode::NeedMore => break,
                    Decode::Consumed(count, key) => {
                        self.pending.drain(..count);
                        if let Some(decoded) = key
                            && let Some(key) = self.apply(decoded, raw)
                        {
                            result.push(key);
                        }
                    }
                    Decode::PasteStart(count) => {
                        self.pending.drain(..count);
                        self.paste = Some(Vec::new());
                    }
                }
                continue;
            }
            let byte = self.pending[0];
            let key = match byte {
                3 => self.decode_action("ctrl-c", raw),
                8 | 127 => self.decode_action("backspace", raw),
                9 => self.decode_action("tab", raw),
                10 | 13 => self.decode_action("enter", raw),
                1..=26 => self.decode_action(&format!("ctrl-{}", (byte + 96) as char), raw),
                0..=31 => None,
                _ => match std::str::from_utf8(&self.pending) {
                    Ok(text) => {
                        let character = text.chars().next().expect("non-empty UTF-8 input");
                        self.pending.drain(..character.len_utf8());
                        Some(Key::Text(character))
                    }
                    Err(error) if error.error_len().is_none() && !timeout => break,
                    Err(error) if error.valid_up_to() > 0 => {
                        let character =
                            String::from_utf8_lossy(&self.pending[..error.valid_up_to()])
                                .chars()
                                .next()
                                .unwrap_or('\u{fffd}');
                        self.pending
                            .drain(..character.len_utf8().min(self.pending.len()));
                        Some(Key::Text(character))
                    }
                    Err(_) => {
                        self.pending.drain(..1);
                        Some(Key::Text('\u{fffd}'))
                    }
                },
            };
            if byte <= 31 || byte == 127 {
                self.pending.drain(..1);
            }
            if let Some(key) = key {
                result.push(key);
            }
        }
        result
    }

    /// Handle `bind`, `unbind`, `reset`, and `mouse on|off` commands.
    pub fn command(&mut self, command: &str) -> Result<String, String> {
        let words: Vec<_> = command.split_whitespace().collect();
        match words.as_slice() {
            ["bind", key, action] => {
                let key = normalize_key(key)?;
                let action = action.to_ascii_lowercase();
                if !allowed_action(&action) {
                    return Err(format!("unknown action: {action}"));
                }
                if let Some(old) = self.bindings.get(&key)
                    && old != &action
                {
                    return Err(format!("{key} already runs {old}. Unbind it first."));
                }
                if self.bindings.get(&key) != Some(&action) {
                    self.remap(&action, None, Some(&key))?;
                }
                Ok(format!("bound {key} to {action}"))
            }
            ["unbind", key] => {
                let key = normalize_key(key)?;
                if let Some(action) = self.bindings.get(&key)
                    && matches!(action.as_str(), "enter" | "esc" | "menu" | "down" | "up")
                    && self.bindings.values().filter(|a| *a == action).count() == 1
                {
                    return Err(format!("Bind another key to {action} first"));
                }
                if let Some(action) = self.bindings.get(&key).cloned() {
                    self.remap(&action, Some(&key), None)?;
                }
                Ok(format!("unbound {key}"))
            }
            ["reset"] => {
                let previous = (self.bindings.clone(), self.order.clone(), self.mouse);
                self.bindings = default_bindings();
                self.order = ["f7".into(), "f8".into()]
                    .into_iter()
                    .chain(
                        self.bindings
                            .keys()
                            .filter(|k| k.as_str() != "f7" && k.as_str() != "f8")
                            .cloned(),
                    )
                    .collect();
                self.mouse = default_mouse();
                if let Err(error) = self.save() {
                    (self.bindings, self.order, self.mouse) = previous;
                    return Err(error.to_string());
                }
                Ok("shortcuts reset".into())
            }
            ["mouse", value] if *value == "on" || *value == "off" => {
                let previous = self.mouse;
                self.mouse = *value == "on";
                if let Err(error) = self.save() {
                    self.mouse = previous;
                    return Err(error.to_string());
                }
                Ok(format!(
                    "mouse {}",
                    if self.mouse { "enabled" } else { "disabled" }
                ))
            }
            ["help"] => Ok("bind <key> <action> | unbind <key> | reset | mouse on|off".into()),
            _ => Err("usage: bind <key> <action>, unbind <key>, reset, mouse on|off".into()),
        }
    }

    pub fn binding(&self, key: &str) -> Option<&str> {
        self.bindings
            .get(&normalize_key(key).ok()?)
            .map(String::as_str)
    }

    pub fn key_for_action(&self, action: &str) -> Option<&str> {
        self.order
            .iter()
            .find(|key| self.bindings.get(*key).is_some_and(|a| a == action))
            .map(String::as_str)
    }
    pub fn keys_for_action(&self, action: &str) -> Vec<String> {
        self.order
            .iter()
            .filter(|key| self.bindings.get(*key).is_some_and(|a| a == action))
            .cloned()
            .collect()
    }
    /// Replace, add or remove a binding in one saved operation.
    pub fn remap(
        &mut self,
        action: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<(), String> {
        if !allowed_action(action) {
            return Err(format!("unknown action: {action}"));
        }
        let old = old.map(normalize_key).transpose()?;
        let new = new.map(normalize_key).transpose()?;
        if let Some(key) = &old
            && self.bindings.get(key).map(String::as_str) != Some(action)
        {
            return Err(format!("{key} is not bound to {action}"));
        }
        let previous = self.bindings.clone();
        let previous_order = self.order.clone();
        // Insert a replacement at the old key's position. New alternatives go last.
        let position = old
            .as_ref()
            .and_then(|key| self.order.iter().position(|k| k == key));
        if let Some(key) = &old {
            self.bindings.remove(key);
            self.order.retain(|k| k != key);
        }
        if let Some(key) = new {
            self.bindings.insert(key.clone(), action.into());
            self.order.retain(|k| k != &key);
            self.order.insert(
                position.unwrap_or(self.order.len()).min(self.order.len()),
                key,
            );
        }
        for required in ["enter", "esc", "menu", "down", "up"] {
            if previous.values().any(|a| a == required)
                && !self.bindings.values().any(|a| a == required)
            {
                self.bindings = previous;
                self.order = previous_order;
                return Err(format!("Bind another key to {required} first"));
            }
        }
        if let Err(error) = self.save() {
            self.bindings = previous;
            self.order = previous_order;
            return Err(error.to_string());
        }
        Ok(())
    }
    pub fn bindings(&self) -> Vec<String> {
        self.bindings
            .iter()
            .map(|(key, action)| format!("{key}={action}"))
            .collect()
    }
    fn action(&self, key: &str) -> Option<Key> {
        self.bindings.get(key).cloned().map(Key::Action)
    }
    fn decode_action(&self, key: &str, raw: bool) -> Option<Key> {
        if raw {
            Some(Key::Shortcut(key.into()))
        } else {
            self.action(key)
        }
    }
    fn apply(&self, key: DecodedKey, raw: bool) -> Option<Key> {
        match key {
            // Contextual trigger-list keys also work with existing keybinding files.
            DecodedKey::Token(token) if matches!(token.as_str(), "shift-up" | "shift-down") => {
                Some(Key::Action(token))
            }
            DecodedKey::Token(token) => self.decode_action(&token, raw),
            DecodedKey::Mouse(x, y, button, release) if self.mouse => {
                Some(Key::Mouse(x, y, button, release))
            }
            DecodedKey::Mouse(..) => None,
        }
    }
    fn save(&self) -> io::Result<()> {
        crate::config::write_json_atomic(
            &self.path,
            &ControlsFile {
                bindings: self.bindings.clone(),
                mouse: self.mouse,
                order: self.order.clone(),
                copy_mode_migrated: true,
            },
            false,
        )
    }
}

#[derive(Debug)]
enum Decode {
    NeedMore,
    Consumed(usize, Option<DecodedKey>),
    PasteStart(usize),
}
#[derive(Debug)]
enum DecodedKey {
    Token(String),
    Mouse(usize, usize, u16, bool),
}

fn decode_escape(bytes: &[u8], timeout: bool) -> Decode {
    if bytes.starts_with(b"\x1b\x1b") {
        return Decode::Consumed(1, Some(DecodedKey::Token("esc".into())));
    }
    if bytes == [0x1b] {
        return if timeout {
            Decode::Consumed(1, Some(DecodedKey::Token("esc".into())))
        } else {
            Decode::NeedMore
        };
    }
    if !timeout && bytes.len() < 6 && b"\x1b[200~".starts_with(bytes) {
        return Decode::NeedMore;
    }
    if bytes.starts_with(b"\x1b[200~") {
        return Decode::PasteStart(6);
    }
    let sequences: &[(&[u8], &str)] = &[
        (b"\x1bOP", "f1"),
        (b"\x1bOQ", "f2"),
        (b"\x1bOR", "f3"),
        (b"\x1bOS", "f4"),
        (b"\x1b[15~", "f5"),
        (b"\x1b[17~", "f6"),
        (b"\x1b[18~", "f7"),
        (b"\x1b[19~", "f8"),
        (b"\x1b[20~", "f9"),
        (b"\x1b[21~", "f10"),
        (b"\x1b[23~", "f11"),
        (b"\x1b[24~", "f12"),
        (b"\x1b[1;2A", "shift-up"),
        (b"\x1b[1;2B", "shift-down"),
        (b"\x1b[A", "up"),
        (b"\x1b[B", "down"),
        (b"\x1b[C", "right"),
        (b"\x1b[D", "left"),
        (b"\x1b[H", "home"),
        (b"\x1b[F", "end"),
        (b"\x1b[1~", "home"),
        (b"\x1b[4~", "end"),
        (b"\x1b[3~", "delete"),
        (b"\x1b[5~", "pageup"),
        (b"\x1b[6~", "pagedown"),
        (b"\x1b[1;5F", "live"),
        (b"\x1b[1;5D", "ctrl-left"),
        (b"\x1b[1;5C", "ctrl-right"),
    ];
    for (sequence, token) in sequences {
        if !timeout && sequence.starts_with(bytes) && bytes.len() < sequence.len() {
            return Decode::NeedMore;
        }
        if bytes.starts_with(sequence) {
            return Decode::Consumed(sequence.len(), Some(DecodedKey::Token((*token).into())));
        }
    }
    if bytes.starts_with(b"\x1b[<") {
        if let Some(end) = bytes.iter().position(|byte| *byte == b'M' || *byte == b'm') {
            if let Some((button, x, y)) = std::str::from_utf8(&bytes[3..end])
                .ok()
                .and_then(parse_mouse)
            {
                return Decode::Consumed(
                    end + 1,
                    Some(DecodedKey::Mouse(
                        x.saturating_sub(1),
                        y.saturating_sub(1),
                        button,
                        bytes[end] == b'm',
                    )),
                );
            }
        } else if !timeout && bytes.len() < 64 {
            return Decode::NeedMore;
        }
    }
    if bytes.len() >= 2 && bytes[1].is_ascii_alphanumeric() {
        return Decode::Consumed(
            2,
            Some(DecodedKey::Token(format!(
                "alt-{}",
                (bytes[1] as char).to_ascii_lowercase()
            ))),
        );
    }
    if !timeout && bytes.len() < 8 {
        Decode::NeedMore
    } else {
        Decode::Consumed(1, Some(DecodedKey::Token("esc".into())))
    }
}
fn parse_mouse(text: &str) -> Option<(u16, usize, usize)> {
    let mut parts = text.split(';');
    Some((
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
pub fn normalize_key(key: &str) -> Result<String, String> {
    let key = key.to_ascii_lowercase();
    if valid_key_name(&key) {
        Ok(key)
    } else {
        Err(format!("invalid key name: {key}"))
    }
}
fn valid_key_name(key: &str) -> bool {
    default_bindings().contains_key(key)
        || key == "f12"
        || key
            .strip_prefix("alt-")
            .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric())
        || key.strip_prefix("ctrl-").is_some_and(|s| {
            s.len() == 1
                && s.as_bytes()[0].is_ascii_lowercase()
                && !matches!(s, "h" | "i" | "j" | "m")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigPaths, ConfigStore};

    fn controls() -> Controls {
        let root = std::env::temp_dir().join(format!(
            "mushr-controls-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        Controls::new(&ConfigStore::new(ConfigPaths::new(root))).unwrap()
    }
    #[test]
    fn decodes_fragmented_function_keys_and_defaults() {
        let mut controls = controls();
        assert_eq!(
            controls.feed(b"\x07", false),
            vec![Key::Action("copy-mode".into())]
        );
        assert_eq!(
            controls.feed(b"\x7f\x1b1x", false),
            vec![
                Key::Action("backspace".into()),
                Key::Action("select1".into()),
                Key::Text('x')
            ]
        );
        assert!(controls.feed(b"\x1b[1", false).is_empty());
        assert_eq!(
            controls.feed(b"5~", false),
            vec![Key::Action("split".into())]
        );
    }
    #[test]
    fn copy_mode_migrates_without_overwriting_custom_or_unbound_keys() {
        let controls = controls();
        fs::create_dir_all(controls.path.parent().unwrap()).unwrap();
        fs::write(&controls.path, r#"{"bindings":{"ctrl-g":"help"}}"#).unwrap();
        let store = ConfigStore::new(ConfigPaths::new(controls.path.parent().unwrap()));
        let mut reloaded = Controls::new(&store).unwrap();
        assert_eq!(reloaded.binding("ctrl-g"), Some("help"));
        reloaded.command("unbind ctrl-g").unwrap();
        assert_eq!(Controls::new(&store).unwrap().binding("ctrl-g"), None);
        fs::write(&controls.path, r#"{"bindings":{"f1":"help"}}"#).unwrap();
        assert_eq!(
            Controls::new(&store).unwrap().binding("ctrl-g"),
            Some("copy-mode")
        );
    }
    #[test]
    fn decodes_sgr_mouse_and_paste() {
        let mut controls = controls();
        assert_eq!(
            controls.feed(b"\x1b[<64;3;4M", false),
            vec![Key::Mouse(2, 3, 64, false)]
        );
        assert_eq!(
            controls.feed(b"\x1b[<32;7;9M\x1b[<0;7;9m", false),
            vec![Key::Mouse(6, 8, 32, false), Key::Mouse(6, 8, 0, true)]
        );
        for byte in b"\x1b[200~hello " {
            assert!(controls.feed(&[*byte], false).is_empty());
        }
        assert_eq!(
            controls.feed(b"world\x1b[201~x", false),
            vec![Key::Paste("hello world".into()), Key::Text('x')]
        );
        controls.command("mouse off").unwrap();
        assert!(controls.feed(b"\x1b[<0;1;1M", false).is_empty());
    }
    #[test]
    fn commands_persist_bindings_and_mouse_setting() {
        let mut controls = controls();
        assert!(controls.command("bind f2 worlds").is_err());
        controls.command("bind f12 menu").unwrap();
        controls.command("unbind f2").unwrap();
        assert!(
            controls
                .command("bind f2 worlds")
                .unwrap()
                .contains("worlds")
        );
        assert_eq!(
            controls.feed(b"\x1bOQ", false),
            vec![Key::Action("worlds".into())]
        );
        assert_eq!(controls.command("mouse off").unwrap(), "mouse disabled");
        assert!(!controls.mouse_enabled());
        controls.command("unbind f2").unwrap();
        let store = ConfigStore::new(ConfigPaths::new(controls.path.parent().unwrap()));
        let mut reloaded = Controls::new(&store).unwrap();
        assert!(reloaded.feed(b"\x1bOQ", false).is_empty());
        reloaded.command("reset").unwrap();
        assert_eq!(
            reloaded.feed(b"\x1bOQ", false),
            vec![Key::Action("menu".into())]
        );
    }
    #[test]
    fn lone_escape_waits_for_timeout() {
        let mut controls = controls();
        assert!(controls.feed(b"\x1b", false).is_empty());
        assert_eq!(controls.feed(b"", true), vec![Key::Action("esc".into())]);
        assert_eq!(
            controls.feed(b"\x1b[1;5F", false),
            vec![Key::Action("live".into())]
        );
    }

    #[test]
    fn consecutive_escapes_decode_separately() {
        let mut controls = controls();
        assert_eq!(
            controls.feed(b"\x1b\x1b", false),
            vec![Key::Action("esc".into())]
        );
        assert_eq!(controls.feed(b"", true), vec![Key::Action("esc".into())]);
    }

    #[test]
    fn raw_capture_and_remap_preserve_physical_keys() {
        let mut controls = controls();
        assert!(controls.feed_raw(b"\x1b[2", false).is_empty());
        assert_eq!(
            controls.feed_raw(b"4~", false),
            vec![Key::Shortcut("f12".into())]
        );
        assert_eq!(
            controls.feed_raw(b"\x03", false),
            vec![Key::Shortcut("ctrl-c".into())]
        );
        controls.remap("menu", Some("f2"), Some("f12")).unwrap();
        assert_eq!(controls.keys_for_action("menu"), vec!["f12"]);
        assert!(controls.remap("worlds", None, Some("f12")).is_err());
        assert_eq!(controls.binding("f12"), Some("menu"));
        controls.remap("worlds", Some("f3"), Some("f4")).unwrap();
        assert_eq!(controls.binding("f4"), Some("worlds"));
        assert_eq!(controls.binding("f3"), None);
        assert_eq!(
            controls.feed(b"\x1b[24~", false),
            vec![Key::Action("menu".into())]
        );
    }
    #[test]
    fn shortcut_order_survives_replacement_removal_and_reload() {
        let mut controls = controls();
        assert_eq!(controls.keys_for_action("prev"), vec!["f7", "ctrl-left"]);
        controls.remap("prev", Some("f7"), Some("f12")).unwrap();
        controls.remap("prev", None, Some("alt-p")).unwrap();
        assert_eq!(
            controls.keys_for_action("prev"),
            vec!["f12", "ctrl-left", "alt-p"]
        );
        controls.remap("prev", Some("f12"), None).unwrap();
        assert_eq!(controls.key_for_action("prev"), Some("ctrl-left"));
        let store = ConfigStore::new(ConfigPaths::new(
            controls.path.parent().unwrap().to_path_buf(),
        ));
        let reloaded = Controls::new(&store).unwrap();
        assert_eq!(reloaded.keys_for_action("prev"), vec!["ctrl-left", "alt-p"]);
    }
}
