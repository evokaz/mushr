//! Select the saved profiles that opt in to startup connections.

use mushr::{
    config::{SessionTarget, WorldProfile},
    profiles::{self, Profile},
};

pub fn requested_target(worlds: &[WorldProfile], value: &str) -> Result<SessionTarget, String> {
    let lookup = |name| {
        let id = profiles::world_id(worlds, name)?;
        Ok::<_, String>(worlds.iter().find(|w| w.id == id))
    };
    // A complete world name takes precedence over the character separator.
    if let Some(world) = lookup(value)? {
        return Ok(SessionTarget::World {
            world_id: world.id.clone(),
            character_id: None,
        });
    }
    let unknown = || format!("Unknown world or character: {value}");
    let (name, character) = value.split_once('.').ok_or_else(unknown)?;
    let world = lookup(name)?.ok_or_else(unknown)?;
    let id = profiles::character_id(world, character)?;
    if !world.characters.iter().any(|c| c.id == id) {
        return Err(unknown());
    }
    Ok(SessionTarget::World {
        world_id: world.id.clone(),
        character_id: Some(id),
    })
}

pub fn profiles(worlds: &[WorldProfile]) -> Vec<Profile> {
    let mut profiles = Vec::new();
    for world in worlds {
        if world.connect_at_startup {
            profiles.push(Profile {
                world: world.clone(),
                character: None,
            });
        }
        for character in &world.characters {
            if character.connect_at_startup {
                profiles.push(Profile {
                    world: world.clone(),
                    character: Some(character.clone()),
                });
            }
        }
    }
    profiles
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::config::CharacterProfile;

    #[test]
    fn selects_only_opted_in_worlds_and_characters() {
        let mut world = WorldProfile::new("test", "Test", "localhost", 1234);
        world.characters.push(CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: String::new(),
            credential_key: None,
            auto_login: false,
            login: Default::default(),
            logging: None,
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
        });
        assert!(profiles(&[world.clone()]).is_empty());
        world.characters[0].connect_at_startup = true;
        let selected = profiles(&[world.clone()]);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].character.as_ref().unwrap().id, "hero");
        world.connect_at_startup = true;
        let selected = profiles(&[world]);
        assert_eq!(selected.len(), 2);
        assert!(selected[0].character.is_none());
        assert!(selected[1].character.is_some());
    }
}
