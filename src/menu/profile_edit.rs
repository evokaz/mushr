use super::*;
use mushr::config::{CharacterProfile, LogRotation, LoggingConfig, LoginMode};

pub(super) struct ProfileEdit {
    pub(super) prefix: String,
    keys: Vec<&'static str>,
    original: Vec<String>,
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

pub(super) fn logging_values(logging: &LoggingConfig, inherited: bool) -> Vec<String> {
    let flag = |value| if value { "on" } else { "off" };
    vec![
        if inherited {
            "inherit"
        } else {
            flag(logging.enabled)
        }
        .into(),
        logging.directory.clone().unwrap_or_default(),
        logging.filename.clone().unwrap_or_default(),
        match logging.rotation {
            LogRotation::Daily => "daily",
            LogRotation::Continuous => "continuous",
            LogRotation::PerConnection => "connection",
        }
        .into(),
        flag(logging.timestamps).into(),
        flag(logging.include_commands).into(),
        flag(logging.preserve_ansi).into(),
    ]
}

impl ProfileEdit {
    pub(super) fn command(&self, values: &[&str]) -> Result<String> {
        if values.len() != self.keys.len() {
            return Err("Incorrect number of fields".into());
        }
        let mut command = self.prefix.clone();
        let inherit_logging = self
            .keys
            .iter()
            .zip(values)
            .any(|(key, value)| *key == "logging" && *value == "inherit");
        for ((key, old), value) in self.keys.iter().zip(&self.original).zip(values) {
            if inherit_logging
                && matches!(
                    *key,
                    "directory" | "filename" | "rotation" | "timestamps" | "commands" | "ansi"
                )
            {
                continue;
            }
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
        protocols: (bool, bool),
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
        let (prefix, mut values) = if let Some(c) = character {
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
                    if world.auto_connect { "on" } else { "off" }.into(),
                    login(&world.login_mode).into(),
                    world.connect_template.clone().unwrap_or_default(),
                    world.username_prompt.clone(),
                    world.password_prompt.clone(),
                    protocol_flag(protocols.0).into(),
                    protocol_flag(protocols.1).into(),
                ],
            )
        };
        let (startup, idle_minutes, idle_send) = match character {
            Some(c) => (c.connect_at_startup, c.idle_minutes, &c.idle_send),
            None => (
                world.connect_at_startup,
                world.idle_minutes,
                &world.idle_send,
            ),
        };
        values.extend([
            protocol_flag(startup).into(),
            idle_minutes.to_string(),
            idle_send.clone(),
        ]);
        let logging = character
            .and_then(|c| c.logging.as_ref())
            .unwrap_or(&world.logging);
        values.extend(logging_values(
            logging,
            character.is_some_and(|c| c.logging.is_none()),
        ));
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
    fn startup_and_idle_settings_are_editable_for_both_profiles() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let character = CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Hero".into(),
            auto_login: false,
            login: Default::default(),
            credential_key: None,
            logging: None,
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
        };
        for (template, target) in [
            ("world edit <world> <field=value> ...", None),
            (
                "character edit <world> <character> <field=value> ...",
                Some(&character),
            ),
        ] {
            let form = Form::for_profile(template, &world, target, (true, true));
            let profile = form.profile.as_ref().unwrap();
            let mut values: Vec<&str> = profile.original.iter().map(String::as_str).collect();
            let index = |key| profile.keys.iter().position(|k| *k == key).unwrap();
            assert_eq!(values[index("startup")], "off");
            assert_eq!(values[index("idle_minutes")], "0");
            values[index("startup")] = "on";
            values[index("idle_minutes")] = "5";
            values[index("idle_send")] = "look around";
            let args = parse_command(&profile.command(&values).unwrap()).unwrap();
            assert!(args.contains(&"startup=on".into()));
            assert!(args.contains(&"idle_minutes=5".into()));
            assert!(args.contains(&"idle_send=look around".into()));
        }
    }

    #[test]
    fn world_auto_connect_is_visible_and_editable() {
        let world = WorldProfile::new("home", "Home", "localhost", 4201);
        let form = Form::for_profile(
            "world edit <world> <field=value> ...",
            &world,
            None,
            (true, true),
        );
        assert_eq!(form.fields[4].0, "Auto connect (on or off)?");
        assert_eq!(form.fields[4].1.text(), "off");
        let mut values: Vec<String> = form
            .fields
            .iter()
            .map(|(_, e)| e.text().to_owned())
            .collect();
        values[4] = "on".into();
        let refs: Vec<&str> = values.iter().map(String::as_str).collect();
        let command = form.profile.as_ref().unwrap().command(&refs).unwrap();
        assert!(command.contains("auto-connect=on"));
    }

    #[test]
    fn filename_variables_are_shown_and_saved_in_profile_editors() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let character = CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Hero".into(),
            auto_login: false,
            login: Default::default(),
            credential_key: None,
            logging: None,
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
        };
        for (template, character) in [
            ("world edit <world> <field=value> ...", None),
            (
                "character edit <world> <character> <field=value> ...",
                Some(&character),
            ),
        ] {
            let mut form = Form::for_profile(template, &world, character, (true, true));
            let profile = form.profile.as_ref().unwrap();
            let mut values = profile
                .original
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            let logging = profile
                .keys
                .iter()
                .position(|key| *key == "logging")
                .unwrap();
            let filename = profile
                .keys
                .iter()
                .position(|key| *key == "filename")
                .unwrap();
            values[logging] = "on";
            values[filename] = "{world}-{char}-{date}.html";
            let command = parse_command(&profile.command(&values).unwrap()).unwrap();
            assert!(
                command
                    .iter()
                    .any(|arg| arg == "filename={world}-{char}-{date}.html")
            );
            form.fields[logging].1.set_text("on");
            form.focus = form
                .visible_fields()
                .iter()
                .position(|&i| i == filename)
                .unwrap();
            let mut frame = vec![String::new(); 30];
            form.draw(&mut frame, 80, "");
            assert!(frame.last().unwrap().contains("{world}  {char}  {date}"));
        }
    }

    #[test]
    fn character_logging_override_and_inheritance() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let character = CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Hero".into(),
            auto_login: false,
            login: Default::default(),
            credential_key: None,
            logging: None,
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
        };
        let form = Form::for_profile(
            "character edit <world> <character> <field=value> ...",
            &world,
            Some(&character),
            (true, true),
        );
        let profile = form.profile.as_ref().unwrap();
        let mut values = profile
            .original
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        let logging = profile
            .keys
            .iter()
            .position(|key| *key == "logging")
            .unwrap();
        let directory = profile
            .keys
            .iter()
            .position(|key| *key == "directory")
            .unwrap();
        assert_eq!(values[logging], "inherit");
        values[logging] = "on";
        values[directory] = "hero logs";
        assert_eq!(
            parse_command(&profile.command(&values).unwrap()).unwrap(),
            [
                "character",
                "edit",
                "world",
                "hero",
                "logging=on",
                "directory=hero logs"
            ]
        );
        values[logging] = "inherit";
        assert!(profile.command(&values).unwrap().is_empty());
    }

    #[test]
    fn world_logging_changes_are_emitted_with_profile_fields() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let form = Form::for_profile(
            "world edit <world> <field=value> ...",
            &world,
            None,
            (true, true),
        );
        let profile = form.profile.as_ref().unwrap();
        let mut values = profile
            .original
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        let logging = profile
            .keys
            .iter()
            .position(|key| *key == "logging")
            .unwrap();
        let ansi = profile.keys.iter().position(|key| *key == "ansi").unwrap();
        values[logging] = "on";
        values[ansi] = "on";
        assert_eq!(
            parse_command(&profile.command(&values).unwrap()).unwrap(),
            ["world", "edit", "world", "logging=on", "ansi=on"]
        );
    }

    #[test]
    fn logging_heading_and_options_follow_the_toggle() {
        let world = WorldProfile::new("world", "World", "example.org", 4201);
        let mut form = Form::for_profile(
            "world edit <world> <field=value> ...",
            &world,
            None,
            (true, true),
        );
        let toggle = form
            .fields
            .iter()
            .position(|(label, _)| *label == "Log transcripts")
            .unwrap();
        form.fields[toggle].1.set_text("off");
        assert_eq!(form.visible_fields().last(), Some(&toggle));
        let rows = form.display_rows();
        assert!(rows.contains(&FormRow::Heading("  Connection protocols")));
        let mut frame = vec![String::new(); 24];
        form.draw(&mut frame, 80, "\x1b[32m");
        assert!(frame.iter().any(|row| row == "\x1b[32m  Logging\x1b[0m"));
        form.fields[toggle].1.set_text("on");
        assert!(form.visible_fields().contains(&(toggle + 1)));
        form.focus = form
            .visible_fields()
            .iter()
            .position(|&i| i == toggle)
            .unwrap();
        assert_eq!(
            form.display_rows()[form.focus + 2],
            FormRow::Field(form.focus)
        );
    }

    #[test]
    fn world_edit_only_emits_changed_fields() {
        let mut world = WorldProfile::new("stable", "My World", "example.org", 4201);
        world.security = Security::Tls;
        let form = Form::for_profile(
            "world edit <world> <field=value> ...",
            &world,
            None,
            (true, true),
        );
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
            connect_at_startup: false,
            idle_minutes: 0,
            idle_send: String::new(),
        };
        let form = Form::for_profile(
            "character edit <world> <character> <field=value> ...",
            &world,
            Some(&character),
            (true, true),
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
