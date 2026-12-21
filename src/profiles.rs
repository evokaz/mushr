//! Saved world/character management and per-connection player state.
//!
//! This module keeps command parsing and login/logging/history orchestration
//! independent from the terminal renderer and socket worker.

use crate::{
    automation::parse_command,
    config::{
        CharacterProfile, ConfigStore, Credential, LoginMode as SavedLoginMode, Security,
        WorldProfile,
    },
    logging::{LogOptions, TranscriptLogger},
    login::{LoginAction, LoginConfig, LoginFailure, LoginMachine, LoginState},
    worlds::{CatalogError, WorldCatalog},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};

/// Menu labels and command templates used by the terminal menu.
pub const MENU: &[(&str, &str)] = &[
    ("List worlds", "world list"),
    ("Add world", "world add <name> <host> <port> [plain|tls]"),
    ("Edit world", "world edit <world> <field=value> ..."),
    ("Delete world", "world delete <world>"),
    ("List characters", "character list [world]"),
    (
        "Add character",
        "character add <world> <name> <username> [auto=true] [credential=<key>]",
    ),
    (
        "Edit character",
        "character edit <world> <character> <field=value> ...",
    ),
    ("Delete character", "character delete <world> <character>"),
    (
        "Set character password",
        "character password <world> <character> <password>",
    ),
    (
        "Show settings",
        "settings show <* or world or world/character>",
    ),
    (
        "History settings",
        "settings history <limit=number> [persist=on|off]",
    ),
    (
        "Scrollback settings",
        "settings scrollback <persist=on|off>",
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub world: WorldProfile,
    pub character: Option<CharacterProfile>,
}

impl Profile {
    pub fn login_mode(&self) -> &SavedLoginMode {
        match self.character.as_ref() {
            Some(c) if c.auto_login => c.login.mode.as_ref().unwrap_or(&self.world.login_mode),
            _ => &SavedLoginMode::Manual,
        }
    }
}

/// List manual world entries and one additional entry for every saved character.
pub fn list(store: &ConfigStore) -> Vec<(String, Profile)> {
    let Ok(worlds) = store.load_worlds() else {
        return Vec::new();
    };
    worlds
        .into_iter()
        .flat_map(|world| {
            let manual = std::iter::once((
                world.name.clone(),
                Profile {
                    world: world.clone(),
                    character: None,
                },
            ));
            let characters = world.characters.clone().into_iter().map(move |character| {
                (
                    format!("{} / {}", world.name, character.name),
                    Profile {
                        world: world.clone(),
                        character: Some(character),
                    },
                )
            });
            manual.chain(characters)
        })
        .collect()
}

fn generated_id(name: &str, fallback: &str, mut used: impl FnMut(&str) -> bool) -> String {
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let base = if slug.is_empty() { fallback } else { &slug };
    let mut id = base.to_owned();
    for suffix in 2.. {
        if !used(&id) {
            break;
        }
        id = format!("{base}-{suffix}");
    }
    id
}

fn resolve<'a>(
    value: &str,
    entries: impl Iterator<Item = (&'a str, &'a str)>,
) -> Result<String, String> {
    let mut matches = Vec::new();
    for (id, name) in entries {
        if value == id {
            return Ok(id.into());
        }
        if name.eq_ignore_ascii_case(value) {
            matches.push(id);
        }
    }
    match matches.as_slice() {
        [] => Ok(value.into()),
        [id] => Ok((*id).into()),
        _ => Err(format!(
            "Multiple profiles named {value}. Choose one of {}",
            matches.join(", ")
        )),
    }
}

pub fn world_id(worlds: &[WorldProfile], value: &str) -> Result<String, String> {
    resolve(
        value,
        worlds.iter().map(|w| (w.id.as_str(), w.name.as_str())),
    )
}

pub fn character_id(world: &WorldProfile, value: &str) -> Result<String, String> {
    resolve(
        value,
        world
            .characters
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str())),
    )
}

// Use the stable key as a disambiguator only when a display name cannot
// round-trip to the same entry.
pub fn world_names(worlds: &[WorldProfile]) -> Vec<String> {
    worlds
        .iter()
        .map(|w| {
            if world_id(worlds, &w.name).as_deref() == Ok(w.id.as_str())
                && !w.name.contains('/')
                && w.name != "*"
            {
                w.name.clone()
            } else {
                w.id.clone()
            }
        })
        .collect()
}

pub fn character_names(world: &WorldProfile) -> Vec<String> {
    world
        .characters
        .iter()
        .map(|c| {
            if character_id(world, &c.name).as_deref() == Ok(c.id.as_str()) {
                c.name.clone()
            } else {
                c.id.clone()
            }
        })
        .collect()
}

pub fn character_branch(name: &str, last: bool) -> String {
    let branch = if last { "└─" } else { "├─" };
    format!("  {branch} {name}")
}

/// Tree labels and stable world and character IDs for each selectable row.
pub fn world_tree(worlds: &[WorldProfile]) -> Vec<(String, &str, Option<&str>)> {
    let mut rows = Vec::new();
    for (world, name) in worlds.iter().zip(world_names(worlds)) {
        rows.push((name, world.id.as_str(), None));
        for (i, character) in character_names(world).into_iter().enumerate() {
            rows.push((
                character_branch(&character, i + 1 == world.characters.len()),
                world.id.as_str(),
                Some(world.characters[i].id.as_str()),
            ));
        }
    }
    rows
}

// Normalize display names and the shorter add syntax before dispatching to
// the catalog, which continues to use stable keys for edits and credentials.
fn normalize(store: &ConfigStore, words: &mut Vec<String>) -> Result<(), String> {
    if words.len() < 3 {
        return Ok(());
    }
    let worlds = store.load_worlds().map_err(|e| e.to_string())?;
    match (words[0].as_str(), words[1].as_str()) {
        ("world", "add") => {
            // Legacy syntax has an extra ID preceding the name.
            if words.len() == 5
                || words
                    .get(5)
                    .is_some_and(|word| word.parse::<u16>().is_err())
            {
                let id = generated_id(&words[2], "world", |id| worlds.iter().any(|w| w.id == id));
                words.insert(2, id);
            }
        }
        ("world", _) => words[2] = world_id(&worlds, &words[2])?,
        ("character" | "char", _) => {
            words[2] = world_id(&worlds, &words[2])?;
            if let Some(world) = worlds.iter().find(|w| w.id == words[2]) {
                if words[1] == "add" {
                    if words.len() == 5 || words.get(5).is_some_and(|s| s.contains('=')) {
                        let id = generated_id(&words[3], "character", |id| {
                            world.characters.iter().any(|c| c.id == id)
                        });
                        words.insert(3, id);
                    }
                } else if words.len() > 3 {
                    words[3] = character_id(world, &words[3])?;
                }
            }
        }
        ("settings", _) if words[2] != "*" => {
            let (name, character) = words[2]
                .split_once('/')
                .map_or((words[2].as_str(), None), |(w, c)| (w, Some(c)));
            let id = world_id(&worlds, name)?;
            words[2] = match (worlds.iter().find(|w| w.id == id), character) {
                (Some(world), Some(c)) => format!("{id}/{}", character_id(world, c)?),
                _ => id,
            };
        }
        _ => {}
    }
    Ok(())
}

/// Execute a small, scriptable world/character management command.
pub fn manage(store: &ConfigStore, command: &str) -> Result<String, String> {
    let mut words = parse_command(command).map_err(|error| error.to_string())?;
    normalize(store, &mut words)?;
    if words.is_empty() {
        return Err("a management command is required".into());
    }
    match words[0].as_str() {
        "world" => manage_world(store, &words[1..]),
        "character" | "char" => manage_character(store, &words[1..], None),
        "settings" => manage_settings(store, &words[1..]),
        "help" => {
            Ok("world list|add|edit|delete; character list|add|edit|delete; settings show".into())
        }
        _ => Err("expected world, character, settings, or help".into()),
    }
}

fn load_catalog(store: &ConfigStore) -> Result<WorldCatalog, String> {
    WorldCatalog::load(store).map_err(|error| error.to_string())
}
fn save_catalog(store: &ConfigStore, catalog: &WorldCatalog) -> Result<(), String> {
    catalog.save(store).map_err(|error| error.to_string())
}
fn catalog_error(error: CatalogError) -> String {
    error.to_string()
}

// Keep protocol preferences in their existing file so older configurations
// and the protocols command continue to work.
fn world_protocol_fields(
    store: &ConfigStore,
    id: &str,
    fields: &[String],
) -> Result<
    (
        Vec<String>,
        Option<crate::config::protocols::ProtocolOptions>,
    ),
    String,
> {
    use crate::config::protocols;
    let mut remaining = Vec::new();
    let mut gmcp = None;
    let mut mccp = None;
    for field in fields {
        match field.split_once('=') {
            Some(("gmcp", value)) => gmcp = Some(parse_bool(value)?),
            Some(("mccp2", value)) => mccp = Some(parse_bool(value)?),
            _ => remaining.push(field.clone()),
        }
    }
    if gmcp.is_none() && mccp.is_none() {
        return Ok((remaining, None));
    }
    let mut options = protocols::load(store).map_err(|e| e.to_string())?;
    let current = protocols::effective(&options, id);
    options.insert(
        id.to_owned(),
        (gmcp.unwrap_or(current.0), mccp.unwrap_or(current.1)),
    );
    Ok((remaining, Some(options)))
}

fn save_catalog_with_protocols(
    store: &ConfigStore,
    original: &WorldCatalog,
    updated: &WorldCatalog,
    protocols: Option<crate::config::protocols::ProtocolOptions>,
) -> Result<(), String> {
    save_catalog(store, updated)?;
    if let Some(options) = protocols
        && let Err(error) = crate::config::protocols::save(store, &options)
    {
        return match save_catalog(store, original) {
            Ok(()) => Err(error.to_string()),
            Err(rollback) => Err(format!("{error}; could not restore worlds: {rollback}")),
        };
    }
    Ok(())
}

fn manage_world(store: &ConfigStore, args: &[String]) -> Result<String, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("world requires list, add, edit, or delete".into());
    };
    let mut catalog = load_catalog(store)?;
    match action {
        "list" => {
            if catalog.profiles().is_empty() {
                return Ok("No worlds saved".into());
            }
            Ok(catalog
                .profiles()
                .iter()
                .map(|world| format!("{} {} {}:{}", world.id, world.name, world.host, world.port))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "add" => {
            if args.len() < 5 {
                return Err(
                    "usage: world add <name> <host> <port> [plain|tls] [field=value ...]".into(),
                );
            }
            let mut world = WorldProfile::new(&args[1], &args[2], &args[3], parse_port(&args[4])?);
            let mut fields = &args[5..];
            if let Some(security) = fields.first().filter(|value| !value.contains('=')) {
                world.security = parse_security(security)?;
                fields = &fields[1..];
            }
            let original = catalog.clone();
            let (fields, protocols) = world_protocol_fields(store, &world.id, fields)?;
            let world = apply_world_fields(world, &fields)?;
            catalog.add(world).map_err(catalog_error)?;
            save_catalog_with_protocols(store, &original, &catalog, protocols)?;
            Ok(format!("world added: {}", args[1]))
        }
        "edit" => {
            if args.len() < 3 {
                return Err("usage: world edit <world> field=value ...".into());
            }
            let id = &args[1];
            let Some(existing) = catalog.get(id).cloned() else {
                return Err(format!("world not found: {id}"));
            };
            let original = catalog.clone();
            let (fields, protocols) = world_protocol_fields(store, id, &args[2..])?;
            let world = apply_world_fields(existing, &fields)?;
            catalog.replace(world).map_err(catalog_error)?;
            save_catalog_with_protocols(store, &original, &catalog, protocols)?;
            Ok(format!("world updated: {id}"))
        }
        "delete" => {
            let Some(id) = args.get(1) else {
                return Err("usage: world delete <world>".into());
            };
            let original = catalog.clone();
            catalog.delete(id).map_err(catalog_error)?;
            let mut options = crate::config::protocols::load(store).map_err(|e| e.to_string())?;
            let protocols = options.remove(id).map(|_| options);
            save_catalog_with_protocols(store, &original, &catalog, protocols)?;
            Ok(format!("world deleted: {id}"))
        }
        _ => Err("world requires list, add, edit, or delete".into()),
    }
}

/// The masked field never enters the command parser or command history.
pub fn save_character_with_password(
    store: &ConfigStore,
    command: &str,
    password: &str,
) -> Result<String, String> {
    let mut words = parse_command(command).map_err(|e| e.to_string())?;
    normalize(store, &mut words)?;
    if words.first().map(String::as_str) != Some("character")
        || !matches!(words.get(1).map(String::as_str), Some("add" | "edit"))
    {
        return Err("Expected a character form".into());
    }
    manage_character(store, &words[1..], Some(password))
}

fn save_character(
    store: &ConfigStore,
    catalog: &mut WorldCatalog,
    mut world: WorldProfile,
    id: &str,
    password: Option<&str>,
) -> Result<(), String> {
    let Some(password) = password else {
        catalog.replace(world).map_err(catalog_error)?;
        return save_catalog(store, catalog);
    };
    if password.is_empty() || password.contains(['\r', '\n']) {
        return Err("Enter a nonempty, single-line password".into());
    }
    let character = world
        .characters
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or("Character unavailable")?;
    let key = character
        .credential_key
        .get_or_insert_with(|| format!("{}/{id}", world.id))
        .clone();
    catalog.replace(world).map_err(catalog_error)?;
    let previous = store.load_credentials().map_err(|e| e.to_string())?;
    let mut updated = previous.clone();
    updated.credentials.insert(
        key,
        Credential {
            password: password.into(),
        },
    );
    store
        .save_credentials(&updated)
        .map_err(|e| e.to_string())?;
    if let Err(error) = save_catalog(store, catalog) {
        store
            .save_credentials(&previous)
            .map_err(|e| format!("{error}. Could not restore credentials: {e}"))?;
        return Err(error);
    }
    Ok(())
}

fn manage_character(
    store: &ConfigStore,
    args: &[String],
    password: Option<&str>,
) -> Result<String, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("character requires list, add, edit, or delete".into());
    };
    let mut catalog = load_catalog(store)?;
    match action {
        "list" => {
            let Some(world_id) = args.get(1) else {
                let worlds = catalog.profiles();
                if worlds.is_empty() {
                    return Ok("No worlds saved".into());
                }
                let rows: Vec<_> = world_tree(worlds)
                    .into_iter()
                    .map(|(label, _, _)| label)
                    .collect();
                return Ok(rows.join("\n"));
            };
            let Some(world) = catalog.get(world_id) else {
                return Err(format!("world not found: {world_id}"));
            };
            if world.characters.is_empty() {
                return Ok(format!("No characters saved for {world_id}"));
            }
            Ok(world
                .characters
                .iter()
                .map(|character| {
                    format!(
                        "{}\t{}\t{}",
                        character.id, character.name, character.username
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "add" => {
            if args.len() < 5 {
                return Err(
                    "usage: character add <world> <name> <username> [auto=true] [credential=key]"
                        .into(),
                );
            }
            let world_id = &args[1];
            let Some(existing) = catalog.get(world_id).cloned() else {
                return Err(format!("world not found: {world_id}"));
            };
            let mut character = CharacterProfile {
                id: args[2].clone(),
                name: args[3].clone(),
                username: args[4].clone(),
                credential_key: None,
                auto_login: false,
                connect_at_startup: false,
                idle_minutes: 0,
                idle_send: String::new(),
                login: Default::default(),
                logging: None,
            };
            apply_character_fields(&mut character, &existing.logging, &args[5..])?;
            let mut world = existing;
            world.characters.push(character.clone());
            save_character(store, &mut catalog, world, &character.id, password)?;
            Ok(format!("character added: {}/{}", world_id, character.id))
        }
        "edit" => {
            if args.len() < 3 || (args.len() == 3 && password.is_none()) {
                return Err("usage: character edit <world> <character> field=value ...".into());
            }
            let world_id = &args[1];
            let Some(mut world) = catalog.get(world_id).cloned() else {
                return Err(format!("world not found: {world_id}"));
            };
            let world_logging = world.logging.clone();
            let Some(character) = world
                .characters
                .iter_mut()
                .find(|character| character.id == args[2].as_str())
            else {
                return Err(format!("character not found: {}/{}", world_id, args[2]));
            };
            apply_character_fields(character, &world_logging, &args[3..])?;
            save_character(store, &mut catalog, world, &args[2], password)?;
            Ok(format!("character updated: {}/{}", world_id, args[2]))
        }
        "password" => {
            if args.len() < 4 {
                return Err("usage: character password <world> <character> <password>".into());
            }
            let world_id = &args[1];
            let character_id = &args[2];
            let world = catalog
                .get(world_id)
                .cloned()
                .ok_or_else(|| format!("world not found: {world_id}"))?;
            save_character(store, &mut catalog, world, character_id, Some(&args[3]))?;
            Ok(format!("password saved for {world_id}/{character_id}"))
        }
        "delete" => {
            if args.len() < 3 {
                return Err("usage: character delete <world> <character>".into());
            }
            let world_id = &args[1];
            let Some(mut world) = catalog.get(world_id).cloned() else {
                return Err(format!("world not found: {world_id}"));
            };
            let before = world.characters.len();
            world
                .characters
                .retain(|character| character.id != args[2].as_str());
            if before == world.characters.len() {
                return Err(format!("character not found: {}/{}", world_id, args[2]));
            }
            catalog.replace(world).map_err(catalog_error)?;
            save_catalog(store, &catalog)?;
            Ok(format!("character deleted: {}/{}", world_id, args[2]))
        }
        _ => Err("character requires list, add, edit, or delete".into()),
    }
}

fn show_settings(store: &ConfigStore, args: &[String]) -> Result<String, String> {
    if args.first().map(String::as_str) != Some("show") {
        return Err("usage: settings show <world>".into());
    }
    let Some(id) = args.get(1) else {
        return Err("usage: settings show <world>".into());
    };
    let defaults = store.load_settings().map_err(|e| e.to_string())?;
    let history = defaults.history;
    if id == "*" {
        return Ok(format!(
            "*\nhistory_limit={} history_persist={} scrollback_persist={}",
            history.limit, history.persist, defaults.persist_scrollback
        ));
    }
    let (name, ch) = id
        .split_once('/')
        .map_or((id.as_str(), None), |(n, c)| (n, Some(c)));
    let catalog = load_catalog(store)?;
    let world = catalog.get(name).ok_or("Unknown world")?;
    let logging = if let Some(ch) = ch {
        let character = world
            .characters
            .iter()
            .find(|c| c.id == ch)
            .ok_or("Unknown character")?;
        character.logging.as_ref().unwrap_or(&world.logging)
    } else {
        &world.logging
    };
    Ok(format!(
        "{id}\nlogging={} timestamps={} commands={} ansi={} rotation={:?}\ndirectory={} filename={}\nhistory_limit={} history_persist={} scrollback_persist={}",
        logging.enabled,
        logging.timestamps,
        logging.include_commands,
        logging.preserve_ansi,
        logging.rotation,
        logging.directory.as_deref().unwrap_or("logs"),
        logging.filename.as_deref().unwrap_or("{world}-{character}"),
        history.limit,
        history.persist,
        defaults.persist_scrollback
    ))
}

fn manage_settings(store: &ConfigStore, args: &[String]) -> Result<String, String> {
    match args.first().map(String::as_str) {
        Some("show") => show_settings(store, args),
        Some("scrollback") => {
            if args.len() != 2 {
                return Err("usage: settings scrollback persist=on|off".into());
            }
            let value = args[1]
                .strip_prefix("persist=")
                .ok_or("usage: settings scrollback persist=on|off")?;
            let mut global = store.load_settings().map_err(|e| e.to_string())?;
            global.persist_scrollback = parse_bool(value)?;
            store.save_settings(&global).map_err(|e| e.to_string())?;
            Ok("Saved global scrollback settings. Applies on connection.".into())
        }
        Some("history") => {
            let mut global = store.load_settings().map_err(|e| e.to_string())?;
            if args.len() == 1 {
                return Err("usage: settings history limit=number persist=on|off".into());
            }
            for field in &args[1..] {
                match field.split_once('=') {
                    Some(("limit", value)) => {
                        global.history.limit = value
                            .parse::<usize>()
                            .ok()
                            .filter(|n| *n > 0)
                            .ok_or("Command history limit must be positive")?
                    }
                    Some(("persist", value)) => global.history.persist = parse_bool(value)?,
                    _ => return Err(format!("Invalid global history option {field}")),
                }
            }
            store.save_settings(&global).map_err(|e| e.to_string())?;
            Ok("Saved global history settings. Applies on connection.".into())
        }
        _ => Err("usage: settings show|history|scrollback ...".into()),
    }
}

fn parse_login_mode(value: &str) -> Result<SavedLoginMode, String> {
    match value {
        "manual" => Ok(SavedLoginMode::Manual),
        "template" => Ok(SavedLoginMode::Template),
        "prompts" => Ok(SavedLoginMode::Prompts),
        _ => Err("login must be manual, template, or prompts".into()),
    }
}

fn apply_world_fields(mut world: WorldProfile, fields: &[String]) -> Result<WorldProfile, String> {
    for field in fields {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| format!("expected field=value, got {field}"))?;
        match key {
            "name" => world.name = value.to_owned(),
            "host" => world.host = value.to_owned(),
            "port" => world.port = parse_port(value)?,
            "security" => world.security = parse_security(value)?,
            "auto-connect" => world.auto_connect = parse_bool(value)?,
            "startup" => world.connect_at_startup = parse_bool(value)?,
            "idle_minutes" => world.idle_minutes = parse_idle_minutes(value)?,
            "idle_send" => world.idle_send = value.to_owned(),
            "login" => world.login_mode = parse_login_mode(value)?,
            "template" => world.connect_template = (!value.is_empty()).then(|| value.to_owned()),
            "username-prompt" => world.username_prompt = value.to_owned(),
            "password-prompt" => world.password_prompt = value.to_owned(),
            "logging" | "enabled" | "timestamps" | "commands" | "ansi" | "directory"
            | "filename" | "rotation" => {
                apply_logging_field(&mut world.logging, key, value)?;
                world.inherit_logging = false;
            }
            _ => return Err(format!("unknown world field: {key}")),
        }
    }
    Ok(world)
}

fn apply_logging_field(
    logging: &mut crate::config::LoggingConfig,
    key: &str,
    value: &str,
) -> Result<(), String> {
    match key {
        "logging" | "enabled" => logging.enabled = parse_bool(value)?,
        "timestamps" => logging.timestamps = parse_bool(value)?,
        "commands" => logging.include_commands = parse_bool(value)?,
        "ansi" => logging.preserve_ansi = parse_bool(value)?,
        "directory" => logging.directory = (!value.is_empty()).then(|| value.to_owned()),
        "filename" => logging.filename = (!value.is_empty()).then(|| value.to_owned()),
        "rotation" => {
            logging.rotation = match value {
                "daily" => crate::config::LogRotation::Daily,
                "connection" => crate::config::LogRotation::PerConnection,
                "continuous" => crate::config::LogRotation::Continuous,
                _ => return Err("Use daily, connection or continuous".into()),
            };
        }
        _ => return Err(format!("unknown logging field: {key}")),
    }
    Ok(())
}

fn apply_character_fields(
    character: &mut CharacterProfile,
    world_logging: &crate::config::LoggingConfig,
    fields: &[String],
) -> Result<(), String> {
    for field in fields {
        let (key, value) = field
            .split_once('=')
            .ok_or_else(|| format!("expected field=value, got {field}"))?;
        match key {
            "name" => character.name = value.to_owned(),
            "username" => character.username = value.to_owned(),
            "login" => {
                character.login.mode = match value {
                    "" | "inherit" => None,
                    _ => Some(parse_login_mode(value)?),
                }
            }
            "template" => character.login.template = (!value.is_empty()).then(|| value.to_owned()),
            "username-prompt" => {
                character.login.username_prompt = (!value.is_empty()).then(|| value.to_owned())
            }
            "password-prompt" => {
                character.login.password_prompt = (!value.is_empty()).then(|| value.to_owned())
            }
            "auto" | "auto-login" => character.auto_login = parse_bool(value)?,
            "startup" => character.connect_at_startup = parse_bool(value)?,
            "idle_minutes" => character.idle_minutes = parse_idle_minutes(value)?,
            "idle_send" => character.idle_send = value.to_owned(),
            "logging" | "enabled" | "timestamps" | "commands" | "ansi" | "directory"
            | "filename" | "rotation" => {
                if key == "logging" && value == "inherit" {
                    character.logging = None;
                } else {
                    let logging = character
                        .logging
                        .get_or_insert_with(|| world_logging.clone());
                    apply_logging_field(logging, key, value)?;
                }
            }
            "credential" => {
                character.credential_key = (!value.is_empty()).then(|| value.to_owned())
            }
            _ => return Err(format!("unknown character field: {key}")),
        }
    }
    Ok(())
}

fn parse_idle_minutes(value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| "Idle minutes must be a nonnegative integer".into())
}

fn parse_port(value: &str) -> Result<u16, String> {
    let port: u16 = value
        .parse()
        .map_err(|_| "port must be a number from 1 to 65535".to_owned())?;
    if port == 0 {
        Err("port must be a number from 1 to 65535".into())
    } else {
        Ok(port)
    }
}

fn parse_security(value: &str) -> Result<Security, String> {
    match value {
        "plain" => Ok(Security::Plain),
        "tls" => Ok(Security::Tls),
        _ => Err("security must be plain or tls".into()),
    }
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("expected boolean, got {value}")),
    }
}

/// Runtime state for one selected world/character profile.
pub struct Player {
    pub profile: Profile,
    login: LoginMachine,
    logger: Option<TranscriptLogger>,
    history: Vec<String>,
    history_limit: usize,
    history_path: Option<PathBuf>,
    password: String,
    redaction_buffer: String,
    last_error: Option<String>,
}

impl Player {
    /// Prevent session shutdown from writing old commands into a replaced configuration.
    pub fn discard_history(&mut self) {
        self.history_path = None;
        self.history.clear();
    }

    pub fn new(store: &ConfigStore, profile: &Profile) -> Result<Self, String> {
        Self::prepare(store, profile, true)
    }

    /// Restore history and redaction without starting a transcript or requiring a login.
    pub fn offline(store: &ConfigStore, profile: &Profile) -> Result<Self, String> {
        Self::prepare(store, profile, false)
    }

    fn prepare(store: &ConfigStore, profile: &Profile, connecting: bool) -> Result<Self, String> {
        let global = store.load_settings().map_err(|error| error.to_string())?;
        let character = profile.character.as_ref();
        let effective_logging = character
            .and_then(|character| character.logging.clone())
            .or_else(|| {
                profile
                    .world
                    .inherit_logging
                    .then(|| global.logging.clone())
            })
            .unwrap_or_else(|| profile.world.logging.clone());
        let effective_history = global.history;
        let mut effective_profile = profile.clone();
        effective_profile.world.logging = effective_logging.clone();

        effective_profile.world.inherit_logging = false;

        let profile = &effective_profile;
        let credentials = store
            .load_credentials()
            .map_err(|error| error.to_string())?;
        let credential_key = character.and_then(|character| character.credential_key.as_deref());
        let credential = credential_key.and_then(|key| credentials.credentials.get(key));
        let password = credential.map(|c| c.password.clone()).unwrap_or_default();
        let world = &profile.world;
        let mut config = if let Some(c) = character.filter(|c| connecting && c.auto_login) {
            let mode = profile.login_mode();
            if !matches!(mode, SavedLoginMode::Manual) && credential.is_none() {
                return Err(
                    "Missing password. Use /character edit to set a password before auto-login"
                        .into(),
                );
            }
            match mode {
                SavedLoginMode::Manual => LoginConfig::manual(),
                SavedLoginMode::Template => LoginConfig::template(
                    &c.username,
                    &password,
                    c.login
                        .template
                        .as_deref()
                        .or(world.connect_template.as_deref())
                        .unwrap_or("connect {name} {password}"),
                ),
                SavedLoginMode::Prompts => LoginConfig::prompts(
                    &c.username,
                    &password,
                    c.login
                        .username_prompt
                        .as_ref()
                        .unwrap_or(&world.username_prompt),
                    c.login
                        .password_prompt
                        .as_ref()
                        .unwrap_or(&world.password_prompt),
                ),
            }
        } else {
            LoginConfig::manual()
        };
        config.password = password.clone();
        let login = LoginMachine::new(config)
            .map_err(|error| format!("invalid login configuration: {error:?}"))?;
        let history_path = effective_history
            .persist
            .then(|| history_path(store, &effective_profile));
        let mut history = if let Some(path) = &history_path {
            load_history(path).map_err(|error| error.to_string())?
        } else {
            Vec::new()
        };
        history.retain(|entry| password.is_empty() || !entry.contains(&password));
        history.drain(..history.len().saturating_sub(effective_history.limit.max(1)));
        let logger = if connecting && effective_profile.world.logging.enabled {
            let options = LogOptions::for_connection(
                &store.paths.logs_directory(),
                &effective_profile.world.name,
                character.map(|character| character.id.as_str()),
                &effective_profile.world.logging,
            );
            Some(TranscriptLogger::start(options).map_err(|error| error.to_string())?)
        } else {
            None
        };
        Ok(Self {
            profile: effective_profile,
            login,
            logger,
            history,
            history_limit: effective_history.limit.max(1),
            history_path,
            password,
            redaction_buffer: String::new(),
            last_error: None,
        })
    }

    /// Begin automatic login. Returned strings are complete CRLF-terminated commands.
    pub fn connected(&mut self) -> Vec<String> {
        self.login
            .start(Instant::now())
            .into_iter()
            .filter_map(|action| match action {
                LoginAction::Send(command) => {
                    if !command.sensitive {
                        self.log_command(&command.text);
                    }
                    Some(command.text)
                }
                _ => None,
            })
            .collect()
    }

    /// Idle commands must wait until the automatic login flow has finished.
    pub fn idle_ready(&self) -> bool {
        self.login.state() == LoginState::Complete
    }

    /// Feed server text to the prompt matcher and return any login commands to send.
    pub fn receive(&mut self, text: &str) -> Vec<String> {
        self.login
            .receive(text.as_bytes(), Instant::now())
            .into_iter()
            .filter_map(|action| match action {
                LoginAction::Send(command) => {
                    if !command.sensitive {
                        self.log_command(&command.text);
                    }
                    Some(command.text)
                }
                _ => None,
            })
            .collect()
    }

    /// Advance login timeout handling and return a user-facing status when it changes.
    pub fn tick(&mut self) -> Option<String> {
        self.login
            .tick(Instant::now())
            .into_iter()
            .find_map(|action| match action {
                LoginAction::Retry { attempt } => Some(format!(
                    "login prompt timed out, retrying attempt {attempt}"
                )),
                LoginAction::Failed(LoginFailure::TimedOut { attempts }) => {
                    Some(format!("login timed out after {attempts} attempt(s)"))
                }
                LoginAction::Failed(LoginFailure::ConnectionClosed) => {
                    Some("connection closed during login".into())
                }
                _ => None,
            })
    }

    pub fn output_line(&mut self, ansi: &str) {
        if let Some(logger) = &self.logger
            && let Err(e) = logger.append_output(self.redact(ansi))
        {
            self.last_error = Some(e.to_string())
        }
    }
    pub fn output(&mut self, ansi: &str) {
        if self.logger.is_none() {
            return;
        }
        self.redaction_buffer.push_str(ansi);
        let safe = self.redact(&self.redaction_buffer);
        self.redaction_buffer = safe;
        let hold = self.password.chars().count().saturating_sub(1);
        if self.redaction_buffer.chars().count() <= hold {
            return;
        }
        let mut split = self
            .redaction_buffer
            .char_indices()
            .nth(self.redaction_buffer.chars().count() - hold)
            .map(|(index, _)| index)
            .unwrap_or(self.redaction_buffer.len());
        if let Some(marker_start) = self.redaction_buffer.rfind("<redacted>") {
            let marker_end = marker_start + "<redacted>".len();
            if marker_start < split && marker_end > split {
                split = marker_end;
            }
        }
        let output = self.redaction_buffer[..split].to_owned();
        self.redaction_buffer.drain(..split);
        if let Some(logger) = &self.logger
            && let Err(error) = logger.append_output(output)
        {
            self.last_error = Some(error.to_string());
        }
    }

    pub fn sent(&mut self, command: &str, outgoing: &str) {
        let secret = self.sensitive()
            || (!self.password.is_empty()
                && (command.contains(&self.password) || outgoing.contains(&self.password)));
        if !secret && !command.trim().is_empty() {
            self.history.push(command.to_owned());
            if self.history.len() > self.history_limit {
                let remove = self.history.len() - self.history_limit;
                self.history.drain(..remove);
            }
        }
        if !secret {
            self.log_command(outgoing);
        }
    }

    pub fn history_limit(&self) -> usize {
        self.history_limit
    }
    pub fn history(&self) -> Vec<String> {
        self.history.clone()
    }
    pub fn redact(&self, text: &str) -> String {
        crate::login::redact_secrets(text, [self.password.as_str()])
    }
    pub fn sensitive(&self) -> bool {
        self.login.state() == LoginState::WaitingForPassword
    }
    pub fn has_logger(&self) -> bool {
        self.logger.is_some()
    }

    /// Catch writer failures even when no further output is queued.
    pub fn poll_log_error(&mut self) -> bool {
        if let Some(error) = self.logger.as_ref().and_then(TranscriptLogger::path_error)
            && self.last_error.as_ref() != Some(&error)
        {
            self.last_error = Some(error);
            return true;
        }
        false
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn log_command(&mut self, command: &str) {
        let command = self.redact(command);
        if let Some(logger) = &self.logger
            && let Err(error) = logger.append_command(command)
        {
            self.last_error = Some(error.to_string());
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(path) = &self.history_path {
            let _ = save_history(path, &self.history);
        }
        if let Some(logger) = self.logger.take() {
            if !self.redaction_buffer.is_empty() {
                let _ = logger.append_output(self.redact(&self.redaction_buffer));
            }
            let _ = logger.shutdown();
        }
    }
}

fn history_path(store: &ConfigStore, profile: &Profile) -> PathBuf {
    let character = profile
        .character
        .as_ref()
        .map(|character| character.id.as_str())
        .unwrap_or("manual");
    store.paths.history_directory().join(format!(
        "{}-{}.history",
        safe_component(&profile.world.id),
        safe_component(character)
    ))
}

fn safe_component(value: &str) -> String {
    let result: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if result.is_empty() || result == "." || result == ".." {
        "profile".into()
    } else {
        result
    }
}

fn load_history(path: &Path) -> io::Result<Vec<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.lines().map(ToOwned::to_owned).collect()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn save_history(path: &Path, history: &[String]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("history.tmp");
    fs::write(
        &temporary,
        history.join("\n") + if history.is_empty() { "" } else { "\n" },
    )?;
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigPaths, Credential, CredentialsFile, LoginMode as SavedLoginMode};

    fn store(label: &str) -> ConfigStore {
        let root = std::env::temp_dir().join(format!(
            "mushr-profiles-test-{}-{label}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        ConfigStore::new(ConfigPaths::new(root))
    }

    #[test]
    fn management_commands_cover_worlds_and_characters() {
        let store = store("manage");
        manage(&store, "world add ares Ares mud.example 4201 tls").unwrap();
        manage(&store, "character add ares hero Hero Nimvale auto=false").unwrap();
        assert_eq!(list(&store).len(), 2);
        assert_eq!(manage(&store, "character list").unwrap(), "Ares\n  └─ Hero");
        assert_eq!(
            manage(&store, "character list ares").unwrap(),
            "hero\tHero\tNimvale"
        );
        assert!(
            manage(&store, "world edit ares logging=on")
                .unwrap()
                .contains("updated")
        );
        assert!(
            manage(&store, "settings show ares")
                .unwrap()
                .contains("logging=true")
        );
        manage(&store, "character delete ares hero").unwrap();
        assert_eq!(list(&store).len(), 1);
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn world_auto_connect_is_opt_in_and_editable() {
        let store = store("world-auto-connect");
        manage(&store, "world add Home localhost 4201").unwrap();
        manage(&store, "world add Away localhost 4202 auto-connect=on").unwrap();
        let worlds = store.load_worlds().unwrap();
        assert!(!worlds.iter().find(|w| w.id == "home").unwrap().auto_connect);
        assert!(worlds.iter().find(|w| w.id == "away").unwrap().auto_connect);
        manage(&store, "world edit Home auto-connect=true").unwrap();
        manage(&store, "world edit Away auto-connect=off").unwrap();
        assert!(manage(&store, "world edit Home auto-connect=maybe").is_err());
        let worlds = store.load_worlds().unwrap();
        assert!(worlds.iter().find(|w| w.id == "home").unwrap().auto_connect);
        assert!(!worlds.iter().find(|w| w.id == "away").unwrap().auto_connect);
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn startup_and_idle_settings_are_opt_in_and_editable() {
        let store = store("startup-idle");
        manage(&store, "world add Home localhost 4201").unwrap();
        manage(&store, "character add Home hero Hero Hero").unwrap();
        let world = store.load_worlds().unwrap().remove(0);
        assert!(!world.connect_at_startup && world.idle_minutes == 0);
        assert!(!world.characters[0].connect_at_startup && world.characters[0].idle_minutes == 0);
        manage(
            &store,
            "world edit Home startup=on idle_minutes=5 idle_send=look",
        )
        .unwrap();
        manage(
            &store,
            "character edit Home hero startup=on idle_minutes=10 idle_send=pose",
        )
        .unwrap();
        assert!(manage(&store, "world edit Home idle_minutes=-1").is_err());
        assert!(manage(&store, "character edit Home hero idle_send=").is_err());
        let world = store.load_worlds().unwrap().remove(0);
        assert!(world.connect_at_startup && world.idle_minutes == 5 && world.idle_send == "look");
        assert!(world.characters[0].connect_at_startup && world.characters[0].idle_minutes == 10);
        assert_eq!(world.characters[0].idle_send, "pose");
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn world_protocols_preserve_legacy_defaults_and_validate_before_saving() {
        use crate::config::protocols;
        let store = store("world-protocols");
        let mut defaults = protocols::ProtocolOptions::new();
        defaults.insert("*".into(), (false, true));
        protocols::save(&store, &defaults).unwrap();
        manage(&store, "world add Home localhost 4201 gmcp=on").unwrap();
        assert_eq!(protocols::features(&store, "home").unwrap(), (true, true));
        manage(&store, "world edit Home mccp2=off").unwrap();
        assert_eq!(protocols::features(&store, "home").unwrap(), (true, false));
        assert!(manage(&store, "world edit Home gmcp=off port=0").is_err());
        assert!(manage(&store, "world edit Home gmcp=invalid").is_err());
        assert_eq!(protocols::features(&store, "home").unwrap(), (true, false));
        manage(&store, "world delete Home").unwrap();
        manage(&store, "world add Home localhost 4201").unwrap();
        assert_eq!(protocols::features(&store, "home").unwrap(), (false, true));
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn world_add_accepts_optional_edit_fields() {
        let store = store("world-add-fields");
        manage(&store, r#"world add "My World" example.org 4201 tls login=prompts "username-prompt=Name please" password-prompt=Secret"#).unwrap();
        manage(
            &store,
            r#"world add Other localhost 4202 login=template "template=connect {name} {password}""#,
        )
        .unwrap();
        manage(
            &store,
            "world add legacy Legacy localhost 4203 plain login=prompts",
        )
        .unwrap();
        let worlds = store.load_worlds().unwrap();
        let first = worlds.iter().find(|world| world.id == "my-world").unwrap();
        assert_eq!(first.security, Security::Tls);
        assert_eq!(first.login_mode, SavedLoginMode::Prompts);
        assert_eq!(first.username_prompt, "Name please");
        assert_eq!(first.password_prompt, "Secret");
        let other = worlds.iter().find(|world| world.id == "other").unwrap();
        assert_eq!(other.login_mode, SavedLoginMode::Template);
        assert_eq!(
            other.connect_template.as_deref(),
            Some("connect {name} {password}")
        );
        assert!(worlds.iter().any(|world| world.id == "legacy"));
        assert!(manage(&store, "world add Invalid localhost 4204 login=unknown").is_err());
        assert_eq!(store.load_worlds().unwrap().len(), 3);
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn world_list_separates_fields_with_visible_spaces() {
        let store = store("world-list-spacing");
        manage(&store, "world add ares Ares mud.example 4201").unwrap();
        manage(&store, "world add home Home localhost 1234").unwrap();
        let output = manage(&store, "world list").unwrap();
        let lines: Vec<_> = output.lines().collect();
        assert_eq!(
            lines,
            ["ares Ares mud.example:4201", "home Home localhost:1234"]
        );
        assert!(!output.contains('\t'));
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn character_login_overrides_inherit_without_changing_world() {
        let store = store("character-login");
        let player = || Player::new(&store, &list(&store)[1].1).unwrap();
        manage(&store, "world add Home localhost 4201").unwrap();
        manage(
            &store,
            "character add Home Hero Alice auto=true login=template",
        )
        .unwrap();
        assert!(Player::new(&store, &list(&store)[1].1).is_err());
        manage(&store, "character password Home Hero mock_secret").unwrap();
        assert_eq!(player().connected(), ["connect Alice mock_secret\r\n"]);
        manage(
            &store,
            r#"character edit Home Hero "template=login {name} {password}""#,
        )
        .unwrap();
        assert_eq!(player().connected(), ["login Alice mock_secret\r\n"]);
        manage(&store, "character edit Home Hero login=inherit template=").unwrap();
        assert!(player().connected().is_empty());
        manage(&store, "world edit Home login=prompts password-prompt=Code").unwrap();
        manage(&store, "character edit Home Hero username-prompt=Account").unwrap();
        let mut p = player();
        assert!(p.connected().is_empty());
        assert!(p.receive("Name:").is_empty());
        assert_eq!(p.receive("Account:"), ["Alice\r\n"]);
        assert_eq!(p.receive("Code:"), ["mock_secret\r\n"]);
        manage(&store, "character edit Home Hero auto=false login=template").unwrap();
        assert!(player().connected().is_empty());
        assert_eq!(
            store.load_worlds().unwrap()[0].login_mode,
            SavedLoginMode::Prompts
        );
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn discarded_session_does_not_restore_history_on_drop() {
        let store = store("discard-history");
        manage(&store, "world add Home localhost 4201").unwrap();
        manage(&store, "settings history persist=on").unwrap();
        let mut player = Player::new(&store, &list(&store)[0].1).unwrap();
        let path = player.history_path.clone().unwrap();
        player.sent("look", "look\r\n");
        player.discard_history();
        drop(player);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn offline_tab_defers_login_and_logging() {
        let store = store("offline");
        manage(&store, "world add Home localhost 4201 login=prompts").unwrap();
        manage(&store, "world edit Home logging=on").unwrap();
        manage(&store, "character add Home Hero Alice auto=on").unwrap();
        let (_, profile) = list(&store)
            .into_iter()
            .find(|(_, p)| p.character.is_some())
            .unwrap();
        let player = Player::offline(&store, &profile).unwrap();
        assert!(player.logger.is_none());
        assert!(Player::new(&store, &profile).is_err());
        drop(player);
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn prompt_player_keeps_secrets_out_of_history() {
        let store = store("player");
        let mut world = WorldProfile::new("ares", "Ares", "mud.example", 4201);
        world.login_mode = SavedLoginMode::Prompts;
        world.logging.enabled = true;
        manage(&store, "settings history persist=on").unwrap();

        world.inherit_logging = false;
        world.characters.push(CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Nimvale".into(),
            credential_key: Some("ares/hero".into()),
            auto_login: true,
            login: Default::default(),
            logging: None,
            ..Default::default()
        });
        store.save_worlds(&[world.clone()]).unwrap();
        let mut credentials = CredentialsFile::default();
        credentials.credentials.insert(
            "ares/hero".into(),
            Credential {
                password: "secret".into(),
            },
        );
        store.save_credentials(&credentials).unwrap();
        let profile = Profile {
            world,
            character: Some(CharacterProfile {
                id: "hero".into(),
                name: "Hero".into(),
                username: "Nimvale".into(),
                credential_key: Some("ares/hero".into()),
                auto_login: true,
                login: Default::default(),
                logging: None,
                ..Default::default()
            }),
        };
        let mut player = Player::new(&store, &profile).unwrap();
        assert!(player.connected().is_empty());
        assert_eq!(player.receive("Name:"), vec!["Nimvale\r\n"]);
        assert_eq!(player.receive("Password:"), vec!["secret\r\n"]);
        assert!(!player.sensitive());
        player.sent("secret", "secret\r\n");
        player.sent("look", "look\r\n");
        player.output("Welcome secret\n");
        assert_eq!(player.history(), vec!["look"]);
        assert_eq!(player.redact("Welcome secret"), "Welcome <redacted>");
        drop(player);
        let history =
            fs::read_to_string(store.paths.history_directory().join("ares-hero.history")).unwrap();
        assert!(!history.contains("secret"));
        let log = fs::read_to_string(
            fs::read_dir(store.paths.logs_directory())
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path(),
        )
        .unwrap();
        assert!(!log.contains("secret"));
        assert!(log.contains("<redacted>"));
        let _ = fs::remove_dir_all(store.paths.root);
    }

    #[test]
    fn history_is_global_while_logging_can_be_overridden() {
        let store = store("overrides");
        for cmd in [
            "world add a A localhost 4000",
            "character add a bob Bob Bob",
            "settings history limit=100",
            "world edit a logging=on",
            "character edit a bob logging=off",
        ] {
            manage(&store, cmd).unwrap();
        }
        let profiles = list(&store);
        let manual = Player::new(&store, &profiles[0].1).unwrap();
        let bob = Player::new(&store, &profiles[1].1).unwrap();
        assert_eq!(manual.history_limit(), 100);
        assert!(manual.profile.world.logging.enabled);
        assert_eq!(bob.history_limit(), 100);
        assert!(!bob.profile.world.logging.enabled);
        drop((bob, manual));
        for command in [
            "settings history a limit=50",
            "settings history a/bob inherit",
            "settings history inherit",
            "world edit a persist-history=true",
            "settings history limit=0",
        ] {
            assert!(manage(&store, command).is_err());
        }
        assert_eq!(store.load_settings().unwrap().history.limit, 100);
        fs::remove_dir_all(store.paths.root).unwrap();
    }
}
