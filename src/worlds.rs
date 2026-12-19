//! Validation and management helpers for saved world profiles.

use crate::config::{ConfigStore, WorldProfile};
use std::{fmt, io};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    EmptyId,
    InvalidId,
    EmptyName,
    EmptyHost,
    InvalidPort,
    EmptyCharacterId,
    DuplicateCharacterId(String),
    CharacterNeedsUsername(String),
    IdleNeedsCommand(String),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => write!(output, "world id cannot be empty"),
            Self::InvalidId => write!(
                output,
                "world id may contain only letters, numbers, '.', '_' and '-'"
            ),
            Self::EmptyName => write!(output, "world name cannot be empty"),
            Self::EmptyHost => write!(output, "world host cannot be empty"),
            Self::InvalidPort => write!(output, "world port must be between 1 and 65535"),
            Self::EmptyCharacterId => write!(output, "character id cannot be empty"),
            Self::DuplicateCharacterId(id) => write!(output, "duplicate character id: {id}"),
            Self::CharacterNeedsUsername(id) => {
                write!(output, "auto-login character {id} needs a username")
            }
            Self::IdleNeedsCommand(id) => write!(output, "idle sending for {id} needs a command"),
        }
    }
}

impl std::error::Error for ValidationError {}

pub fn validate_world(profile: &WorldProfile) -> Result<(), ValidationError> {
    if profile.id.trim().is_empty() {
        return Err(ValidationError::EmptyId);
    }
    if !profile
        .id
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-'))
    {
        return Err(ValidationError::InvalidId);
    }
    if profile.name.trim().is_empty() {
        return Err(ValidationError::EmptyName);
    }
    if profile.host.trim().is_empty() {
        return Err(ValidationError::EmptyHost);
    }
    if profile.port == 0 {
        return Err(ValidationError::InvalidPort);
    }
    if profile.idle_minutes > 0 && profile.idle_send.trim().is_empty() {
        return Err(ValidationError::IdleNeedsCommand(profile.id.clone()));
    }
    let mut ids = std::collections::BTreeSet::new();
    for character in &profile.characters {
        if character.id.trim().is_empty() {
            return Err(ValidationError::EmptyCharacterId);
        }
        if !ids.insert(&character.id) {
            return Err(ValidationError::DuplicateCharacterId(character.id.clone()));
        }
        if character.auto_login && character.username.trim().is_empty() {
            return Err(ValidationError::CharacterNeedsUsername(
                character.id.clone(),
            ));
        }
        if character.idle_minutes > 0 && character.idle_send.trim().is_empty() {
            return Err(ValidationError::IdleNeedsCommand(character.id.clone()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Invalid(ValidationError),
    DuplicateWorldId(String),
    WorldNotFound(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => error.fmt(output),
            Self::DuplicateWorldId(id) => write!(output, "world id already exists: {id}"),
            Self::WorldNotFound(id) => write!(output, "world id not found: {id}"),
        }
    }
}

impl std::error::Error for CatalogError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldCatalog {
    profiles: Vec<WorldProfile>,
}

impl WorldCatalog {
    pub fn new(profiles: Vec<WorldProfile>) -> Result<Self, CatalogError> {
        let mut catalog = Self::default();
        for profile in profiles {
            catalog.add(profile)?;
        }
        Ok(catalog)
    }

    pub fn load(store: &ConfigStore) -> io::Result<Self> {
        Self::new(store.load_worlds()?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub fn profiles(&self) -> &[WorldProfile] {
        &self.profiles
    }
    pub fn get(&self, id: &str) -> Option<&WorldProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut WorldProfile> {
        self.profiles.iter_mut().find(|profile| profile.id == id)
    }

    pub fn add(&mut self, profile: WorldProfile) -> Result<(), CatalogError> {
        validate_world(&profile).map_err(CatalogError::Invalid)?;
        if self.get(&profile.id).is_some() {
            return Err(CatalogError::DuplicateWorldId(profile.id));
        }
        self.profiles.push(profile);
        self.profiles.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(())
    }

    pub fn replace(&mut self, profile: WorldProfile) -> Result<(), CatalogError> {
        validate_world(&profile).map_err(CatalogError::Invalid)?;
        let Some(index) = self
            .profiles
            .iter()
            .position(|existing| existing.id == profile.id)
        else {
            return Err(CatalogError::WorldNotFound(profile.id));
        };
        self.profiles[index] = profile;
        self.profiles.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<WorldProfile, CatalogError> {
        let Some(index) = self.profiles.iter().position(|profile| profile.id == id) else {
            return Err(CatalogError::WorldNotFound(id.to_owned()));
        };
        Ok(self.profiles.remove(index))
    }

    pub fn save(&self, store: &ConfigStore) -> io::Result<()> {
        store.save_worlds(&self.profiles)
    }
}

pub fn list_worlds(store: &ConfigStore) -> io::Result<Vec<WorldProfile>> {
    Ok(WorldCatalog::load(store)?.profiles.to_vec())
}

pub fn add_world(store: &ConfigStore, profile: WorldProfile) -> Result<(), AddWorldError> {
    let mut catalog = WorldCatalog::load(store).map_err(AddWorldError::Io)?;
    catalog.add(profile).map_err(AddWorldError::Validation)?;
    catalog.save(store).map_err(AddWorldError::Io)
}

pub fn delete_world(store: &ConfigStore, id: &str) -> Result<WorldProfile, DeleteWorldError> {
    let mut catalog = WorldCatalog::load(store).map_err(DeleteWorldError::Io)?;
    let removed = catalog.delete(id).map_err(DeleteWorldError::Validation)?;
    catalog.save(store).map_err(DeleteWorldError::Io)?;
    Ok(removed)
}

#[derive(Debug)]
pub enum AddWorldError {
    Io(io::Error),
    Validation(CatalogError),
}
#[derive(Debug)]
pub enum DeleteWorldError {
    Io(io::Error),
    Validation(CatalogError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CharacterProfile, ConfigPaths, LoginMode};

    fn profile(id: &str, name: &str) -> WorldProfile {
        let mut value = WorldProfile::new(id, name, "mud.example", 4000);
        value.login_mode = LoginMode::Prompts;
        value
    }

    #[test]
    fn catalog_validates_and_sorts_profiles() {
        let catalog = WorldCatalog::new(vec![profile("z", "Zulu"), profile("a", "Alpha")]).unwrap();
        assert_eq!(
            catalog
                .profiles()
                .iter()
                .map(|world| world.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "z"]
        );
        assert!(matches!(
            WorldCatalog::new(vec![profile("bad id", "Bad")]),
            Err(CatalogError::Invalid(ValidationError::InvalidId))
        ));
    }

    #[test]
    fn duplicate_and_character_validation_are_actionable() {
        let mut catalog = WorldCatalog::default();
        catalog.add(profile("a", "Alpha")).unwrap();
        assert_eq!(
            catalog.add(profile("a", "Again")),
            Err(CatalogError::DuplicateWorldId("a".into()))
        );
        let mut invalid = profile("b", "Beta");
        invalid.characters.push(CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: String::new(),
            credential_key: None,
            auto_login: true,
            login: Default::default(),
            logging: None,
            ..Default::default()
        });
        assert!(matches!(
            catalog.add(invalid),
            Err(CatalogError::Invalid(
                ValidationError::CharacterNeedsUsername(_)
            ))
        ));
    }

    #[test]
    fn add_list_delete_round_trip() {
        let root = std::env::temp_dir().join(format!("mushr-worlds-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = ConfigStore::new(ConfigPaths::new(&root));
        add_world(&store, profile("a", "Alpha")).unwrap();
        assert_eq!(list_worlds(&store).unwrap().len(), 1);
        assert_eq!(delete_world(&store, "a").unwrap().id, "a");
        assert!(list_worlds(&store).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}
