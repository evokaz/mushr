use super::*;

pub(super) struct SettingsEdit {
    original: Vec<String>,
    pub(super) inherited: bool,
}

impl Form {
    pub(in crate::menu) fn load_settings(&mut self, store: &ConfigStore) -> Result<()> {
        if self.template.starts_with("settings history ") {
            let history = store.load_settings().map_err(|e| e.to_string())?.history;
            let values = vec![history.limit.to_string(), if history.persist { "on" } else { "off" }.to_owned()];
            for ((_, editor), value) in self.fields.iter_mut().zip(&values) {
                editor.set_text(value);
            }
            self.settings = Some(SettingsEdit { original: values, inherited: false });
            return Ok(());
        }
        if !(self.template.starts_with("settings logging ")
            || self.template.starts_with("protocols "))
        {
            return Ok(());
        }
        let scope = self.fields[0].1.text().to_owned();
        if scope.is_empty() {
            self.settings = None;
            return Ok(());
        }
        let worlds = store.load_worlds().map_err(|e| e.to_string())?;
        let (world_name, character) = scope
            .split_once('/')
            .map_or((scope.as_str(), None), |(w, c)| (w, Some(c)));
        let id = profiles::world_id(&worlds, world_name)?;
        let world = if scope == "*" {
            None
        } else {
            Some(worlds.iter().find(|w| w.id == id).ok_or("Unknown world")?)
        };
        let ch = if let (Some(world), Some(name)) = (world, character) {
            let id = profiles::character_id(world, name)?;
            Some(
                world
                    .characters
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("Unknown character")?,
            )
        } else {
            None
        };
        let global = store.load_settings().map_err(|e| e.to_string())?;
        let logging = ch
            .and_then(|c| c.logging.as_ref())
            .or_else(|| world.filter(|w| !w.inherit_logging).map(|w| &w.logging))
            .unwrap_or(&global.logging);
        let flag = |value: bool| if value { "on" } else { "off" };
        let values: Vec<String> = if self.template.starts_with("settings logging ") {
            let rotation = match logging.rotation {
                mushr::config::LogRotation::Daily => "daily",
                mushr::config::LogRotation::PerConnection => "connection",
            };
            vec![
                scope.clone(),
                flag(logging.enabled).into(),
                logging.directory.clone().unwrap_or_default(),
                logging.filename.clone().unwrap_or_default(),
                rotation.into(),
                flag(logging.timestamps).into(),
                flag(logging.include_commands).into(),
                flag(logging.preserve_ansi).into(),
                String::new(),
            ]
        } else {
            let (gmcp, mccp) = crate::network::features(store, &id)?;
            vec![scope.clone(), flag(gmcp).into(), flag(mccp).into()]
        };
        if values.len() != self.fields.len() {
            return Err("Unexpected settings fields".into());
        }
        for ((_, editor), value) in self.fields.iter_mut().zip(&values) {
            editor.set_text(value);
        }
        let inherited = if self.template.starts_with("settings logging ") {
            ch.map_or_else(
                || world.is_some_and(|w| w.inherit_logging),
                |c| c.logging.is_none(),
            )
        } else {
            false
        };
        self.settings = Some(SettingsEdit {
            original: values,
            inherited,
        });
        Ok(())
    }

    pub(super) fn settings_command(&self, values: &[&str]) -> Result<String> {
        let original = &self
            .settings
            .as_ref()
            .ok_or("Settings not loaded")?
            .original;
        if values.len() != original.len() {
            return Err("Unexpected settings fields".into());
        }
        if values.iter().zip(original).all(|(v, o)| *v == o) {
            return Ok(String::new());
        }
        if self.template.starts_with("settings history ") {
            if values.len() != 2 || values.iter().any(|v| v.is_empty()) {
                return Err("Limit and persist are required".into());
            }
            return Ok(format!("settings history limit={} persist={}", values[0], values[1]));
        }
        if self.template.starts_with("protocols ") {
            return fields::command(self.template, values);
        }
        let mut changed = values.to_vec();
        let logging = self.template.starts_with("settings logging ");
        for (i, value) in values.iter().enumerate().take(values.len() - 1).skip(1) {
            if value.is_empty() && !(logging && matches!(i, 2 | 3)) {
                return Err(format!(
                    "{} cannot be empty",
                    self.fields[i].0.trim_end_matches('?')
                ));
            }
        }
        for i in 1..values.len() {
            if values[i] == original[i] {
                changed[i] = "";
            }
        }
        // An empty directory or filename removes an existing override.
        let mut command = fields::command(self.template, &changed)?;
        if self.template.starts_with("settings logging ") {
            for (i, key) in [(2, "directory"), (3, "filename")] {
                if values[i].is_empty() && !original[i].is_empty() {
                    command.push(' ');
                    command.push_str(key);
                    command.push('=');
                }
            }
        }
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::config::ConfigPaths;

    #[test]
    fn history_settings_are_global() {
        let root = std::env::temp_dir().join(format!("mushr-settings-edit-{}", std::process::id()));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        profiles::manage(&store, "world add Town localhost 4201").unwrap();
        let mut global = store.load_settings().unwrap();
        global.history.limit = 321;
        global.history.persist = true;
        store.save_settings(&global).unwrap();
        let template = profiles::MENU
            .iter()
            .find(|(label, _)| *label == "History settings")
            .unwrap()
            .1;
        let mut form = Form::new(template);
        form.load_settings(&store).unwrap();
        assert_eq!(form.fields[0].1.text(), "321");
        assert_eq!(form.fields[1].1.text(), "on");
        assert_eq!(
            form.settings_command(&["321", "on"]).unwrap(),
            ""
        );
        let cmd = form.settings_command(&["456", "on"]).unwrap();
        assert!(cmd.contains("limit=456"));
        profiles::manage(&store, &cmd).unwrap();
        let settings = store.load_settings().unwrap();
        assert_eq!(settings.history.limit, 456);
        assert!(settings.history.persist);
        std::fs::remove_dir_all(root).unwrap();
    }
}
