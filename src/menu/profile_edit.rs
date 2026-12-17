use super::*;
use mushr::config::{CharacterProfile, LoginMode};

pub(super) struct ProfileEdit {
    pub(super) prefix: String,
    keys: Vec<&'static str>,
    original: Vec<String>,
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

impl ProfileEdit {
    pub(super) fn command(&self, values: &[&str]) -> Result<String> {
        if values.len() != self.keys.len() {
            return Err("Incorrect number of fields".into());
        }
        let mut command = self.prefix.clone();
        for ((key, old), value) in self.keys.iter().zip(&self.original).zip(values) {
            if old != value {
                if matches!(
                    *key,
                    "name" | "host" | "port" | "security" | "login" | "auto"
                ) && value.is_empty()
                {
                    return Err(format!("{key} cannot be empty"));
                }
                command.push(' ');
                command.push_str(&quote(&format!("{key}={value}")));
            }
        }
        if command == self.prefix {
            return Ok(String::new());
        }
        Ok(command)
    }
}

impl Form {
    pub(in crate::menu) fn for_profile(
        template: &'static str,
        world: &WorldProfile,
        character: Option<&CharacterProfile>,
    ) -> Self {
        let security = match world.security {
            Security::Plain => "plain",
            Security::Tls => "tls",
        };
        let login = |mode: &LoginMode| match mode {
            LoginMode::Manual => "manual",
            LoginMode::Template => "template",
            LoginMode::Prompts => "prompts",
        };
        let keys = fields::edit_keys(template);
        let (prefix, values) = if let Some(c) = character {
            (
                format!("character edit {} {}", quote(&world.id), quote(&c.id)),
                vec![
                    c.name.clone(),
                    c.username.clone(),
                    c.auto_login.to_string(),
                    c.credential_key.clone().unwrap_or_default(),
                    if c.auto_login {
                        c.login.mode.as_ref().map(login).unwrap_or("inherit")
                    } else {
                        "manual"
                    }
                    .into(),
                    c.login.template.clone().unwrap_or_default(),
                    c.login.username_prompt.clone().unwrap_or_default(),
                    c.login.password_prompt.clone().unwrap_or_default(),
                ],
            )
        } else {
            (
                format!("world edit {}", quote(&world.id)),
                vec![
                    world.name.clone(),
                    world.host.clone(),
                    world.port.to_string(),
                    security.into(),
                    login(&world.login_mode).into(),
                    world.connect_template.clone().unwrap_or_default(),
                    world.username_prompt.clone(),
                    world.password_prompt.clone(),
                ],
            )
        };
        let mut form = Self::new(template);
        form.fields.drain(..if character.is_some() { 2 } else { 1 });
        assert_eq!(form.fields.len(), values.len());
        for ((_, editor), value) in form.fields.iter_mut().zip(&values) {
            editor.set_text(value);
        }
        form.inherited_login = character.map(|_| world.login_mode.clone());
        if character.is_some() {
            form.fields.push(("Password", InputBuffer::new()));
        }
        form.update_overrides();
        form.profile = Some(ProfileEdit {
            prefix,
            keys,
            original: values,
        });
        form
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::automation::parse_command;

    #[test]
    fn world_edit_only_emits_changed_fields() {
        let mut world = WorldProfile::new("stable", "My World", "example.org", 4201);
        world.security = Security::Tls;
        let form = Form::for_profile("world edit <world> <field=value> ...", &world, None);
        assert_eq!(form.fields[0].1.text(), "My World");
        assert_eq!(form.fields[3].1.text(), "tls");
        let profile = form.profile.as_ref().unwrap();
        let mut values = form
            .fields
            .iter()
            .map(|(_, e)| e.text())
            .collect::<Vec<_>>();
        assert_eq!(profile.command(&values).unwrap(), "");
        values[0] = "New World";
        assert_eq!(
            parse_command(&profile.command(&values).unwrap()).unwrap(),
            ["world", "edit", "stable", "name=New World"]
        );
    }

    #[test]
    fn character_edit_preserves_target_and_can_clear_credential() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let character = CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Hero".into(),
            auto_login: true,
            login: Default::default(),
            credential_key: Some("world/hero".into()),
            logging: None,
            history: None,
        };
        let form = Form::for_profile(
            "character edit <world> <character> <field=value> ...",
            &world,
            Some(&character),
        );
        let profile = form.profile.as_ref().unwrap();
        let mut values = form
            .fields
            .iter()
            .map(|(_, e)| e.text())
            .collect::<Vec<_>>();
        values.pop();
        values[3] = "";
        assert_eq!(
            parse_command(&profile.command(&values).unwrap()).unwrap(),
            ["character", "edit", "world", "hero", "credential="]
        );
    }
}
