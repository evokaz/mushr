use super::*;

pub(super) struct SettingsEdit {
    original: Vec<String>,
}

impl Form {
    pub(in crate::menu) fn load_settings(&mut self, store: &ConfigStore) -> Result<()> {
        if self.template.starts_with("settings scrollback ") {
            let settings = store.load_settings().map_err(|e| e.to_string())?;
            let mut values = vec![
                if settings.persist_scrollback {
                    "on"
                } else {
                    "off"
                }
                .to_owned(),
            ];
            if self.fields.len() == 2 {
                values.push(self.fields[1].1.text().to_owned());
            }
            for ((_, editor), value) in self.fields.iter_mut().zip(&values) {
                editor.set_text(value);
            }
            self.settings = Some(SettingsEdit { original: values });
            return Ok(());
        }
        if self.template.starts_with("settings history ") {
            let history = store.load_settings().map_err(|e| e.to_string())?.history;
            let values = vec![
                history.limit.to_string(),
                if history.persist { "on" } else { "off" }.to_owned(),
            ];
            for ((_, editor), value) in self.fields.iter_mut().zip(&values) {
                editor.set_text(value);
            }
            self.settings = Some(SettingsEdit { original: values });
            return Ok(());
        }
        if !self.template.starts_with("protocols ") {
            return Ok(());
        }
        let scope = self.fields[0].1.text();
        let worlds = store.load_worlds().map_err(|e| e.to_string())?;
        let id = profiles::world_id(&worlds, scope)?;
        if scope != "*" && !worlds.iter().any(|world| world.id == id) {
            return Err("Unknown world".into());
        }
        let (gmcp, mccp) = crate::network::features(store, &id)?;
        let flag = |value: bool| if value { "on" } else { "off" };
        let values = vec![scope.to_owned(), flag(gmcp).into(), flag(mccp).into()];
        if values.len() != self.fields.len() {
            return Err("Unexpected settings fields".into());
        }
        for ((_, editor), value) in self.fields.iter_mut().zip(&values) {
            editor.set_text(value);
        }
        self.settings = Some(SettingsEdit { original: values });
        Ok(())
    }

    pub(super) fn scrollback_changes(
        &self,
        values: &[&str],
    ) -> Result<(Option<String>, Option<usize>)> {
        let original = &self
            .settings
            .as_ref()
            .ok_or("Settings not loaded")?
            .original;
        if values.len() != original.len() || !(1..=2).contains(&values.len()) {
            return Err("Unexpected settings fields".into());
        }
        if !matches!(values[0], "on" | "off") {
            return Err("Persist must be on or off".into());
        }
        let limit = if values.len() == 2 {
            Some(
                values[1]
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("Enter positive line limit")?,
            )
        } else {
            None
        };
        let persist = (values[0] != original[0]).then(|| values[0].to_owned());
        let limit = limit.filter(|_| values[1] != original[1]);
        Ok((persist, limit))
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
            return Ok(format!(
                "settings history limit={} persist={}",
                values[0], values[1]
            ));
        }
        fields::command(self.template, values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::config::ConfigPaths;

    #[test]
    fn scrollback_settings_are_global() {
        let root =
            std::env::temp_dir().join(format!("mushr-scrollback-settings-{}", std::process::id()));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        assert!(!store.load_settings().unwrap().persist_scrollback);
        let template = profiles::MENU
            .iter()
            .find(|(label, _)| *label == "Scrollback settings")
            .unwrap()
            .1;
        let mut form = Form::new(template);
        form.load_settings(&store).unwrap();
        assert_eq!(form.fields[0].1.text(), "off");
        assert_eq!(form.scrollback_changes(&["off"]).unwrap(), (None, None));
        let (persist, limit) = form.scrollback_changes(&["on"]).unwrap();
        assert_eq!(limit, None);
        profiles::manage(
            &store,
            &format!("settings scrollback persist={}", persist.unwrap()),
        )
        .unwrap();
        assert!(store.load_settings().unwrap().persist_scrollback);
        assert!(profiles::manage(&store, "settings scrollback persist=invalid").is_err());
        profiles::manage(&store, "settings scrollback persist=off").unwrap();
        assert!(!store.load_settings().unwrap().persist_scrollback);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scrollback_form_validates_scoped_limit() {
        let root = std::env::temp_dir().join(format!(
            "mushr-scrollback-limit-form-{}",
            std::process::id()
        ));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut form = Form::new("settings scrollback <persist=on|off>");
        let mut limit = InputBuffer::new();
        limit.set_text("500");
        form.fields.push((fields::SCROLLBACK_LIMIT_LABEL, limit));
        form.load_settings(&store).unwrap();
        assert_eq!(
            form.scrollback_changes(&["off", "500"]).unwrap(),
            (None, None)
        );
        assert_eq!(
            form.scrollback_changes(&["on", "600"]).unwrap(),
            (Some("on".into()), Some(600))
        );
        assert_eq!(
            form.scrollback_changes(&["off", "600"]).unwrap(),
            (None, Some(600))
        );
        assert!(form.scrollback_changes(&["off", "0"]).is_err());
        assert!(form.scrollback_changes(&["invalid", "500"]).is_err());
        std::fs::remove_dir_all(root).unwrap_or(());
    }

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
        assert_eq!(form.settings_command(&["321", "on"]).unwrap(), "");
        let cmd = form.settings_command(&["456", "on"]).unwrap();
        assert!(cmd.contains("limit=456"));
        profiles::manage(&store, &cmd).unwrap();
        let settings = store.load_settings().unwrap();
        assert_eq!(settings.history.limit, 456);
        assert!(settings.history.persist);
        std::fs::remove_dir_all(root).unwrap();
    }
}
