use super::*;
#[path = "pane_edit.rs"]
mod pane_edit;
#[path = "profile_edit.rs"]
mod profile_edit;
#[path = "settings_edit.rs"]
mod settings_edit;

pub(super) struct Form {
    template: &'static str,
    fields: Vec<(&'static str, InputBuffer)>,
    focus: usize,
    profile: Option<profile_edit::ProfileEdit>,
    character_world: Option<String>,
    settings: Option<settings_edit::SettingsEdit>,
    loaded_target: Option<String>,
}

impl Form {
    pub(super) fn new(template: &'static str) -> Self {
        Self {
            template,
            fields: fields::labels(template)
                .into_iter()
                .map(|label| (label, InputBuffer::new()))
                .collect(),
            focus: 0,
            profile: None,
            character_world: None,
            settings: None,
            loaded_target: None,
        }
    }

    pub(super) fn for_character_add(template: &'static str, world_id: &str) -> Self {
        let mut form = Self::new(template);
        form.fields.remove(0);
        form.character_world = Some(world_id.into());
        form
    }

    pub(super) fn for_app(template: &'static str, app: &App) -> Self {
        let mut form = Self::new(template);
        let value = if template.starts_with("input height ") {
            Some(app.input_height.to_string())
        } else {
            app.sessions
                .get(app.active)
                .and_then(|s| pane_edit::initial(template, &s.panes))
        };
        if let Some(value) = value {
            form.fields[0].1.set_text(value);
        }
        form
    }

    pub(super) fn set_scope(&mut self, app: &App, scope: &str) -> Result<()> {
        self.fields[0].1.set_text(scope);
        self.load_target(&app.store, None, &app.controls)?;
        self.focus = 1;
        Ok(())
    }

    fn load_target(
        &mut self,
        store: &ConfigStore,
        panes: Option<&Panes>,
        controls: &Controls,
    ) -> Result<()> {
        if self.fields.len() < 2 || self.profile.is_some() || self.character_world.is_some() {
            return Ok(());
        }
        let target = self.fields[0].1.text().to_owned();
        if self.loaded_target.as_ref() == Some(&target) {
            return Ok(());
        }
        if self.template.starts_with("settings logging ")
            || self.template.starts_with("settings history ")
            || self.template.starts_with("protocols ")
        {
            if target.is_empty() {
                return Err("Choose a scope first".into());
            }
            self.load_settings(store)?;
        } else if self.template.starts_with("bind ") {
            self.fields[1]
                .1
                .set_text(controls.binding(&target).unwrap_or_default());
        } else if let Some(panes) = panes
            && let Some(value) = pane_edit::value(self.template, panes, &target)
        {
            self.fields[1].1.set_text(value);
        }
        self.loaded_target = Some(target);
        Ok(())
    }

    pub(super) fn hint(&self) -> &'static str {
        if self.template.starts_with("character password ") {
            " Password stored as plaintext"
        } else if self.profile.is_some() {
            " ← → Cycle choices    Confirm saves changed fields only"
        } else if self.settings.as_ref().is_some_and(|s| s.inherited) {
            " Inherited settings • Editing a value creates an override"
        } else {
            " ← → Cycle choices    ? Optional    No quotes needed"
        }
    }

    fn start(&self, height: usize) -> usize {
        (self.focus + 1).saturating_sub(height - 4)
    }

    fn cycle(&mut self, store: &ConfigStore, panes: Option<&Panes>, forward: bool) -> Result<bool> {
        let Some(&(label, ref editor)) = self.fields.get(self.focus) else {
            return Ok(false);
        };
        let mut current = editor.text();
        let mut options = Vec::new();
        if let Some(fixed) = fields::choices(self.template, label) {
            if self.profile.is_none() && current.is_empty() && fixed == ["plain", "tls"] {
                current = "plain";
            }
            options.extend(fixed.iter().map(|s| s.to_string()));
        } else if matches!(
            label,
            "World" | "World or *" | "Character" | "Scope (*, world or world/character)"
        ) {
            let worlds = store.load_worlds().map_err(|e| e.to_string())?;
            if label == "Character" {
                let id = profiles::world_id(&worlds, self.fields[0].1.text())?;
                let world = worlds
                    .iter()
                    .find(|w| w.id == id)
                    .ok_or("Choose a world first")?;
                options = profiles::character_names(world);
            } else {
                if label != "World" {
                    options.push("*".into());
                }
                for (world, name) in worlds.iter().zip(profiles::world_names(&worlds)) {
                    options.push(name.clone());
                    if label.starts_with("Scope") {
                        options.extend(
                            profiles::character_names(world)
                                .into_iter()
                                .map(|c| format!("{name}/{c}")),
                        );
                    }
                }
            }
        } else if self.focus == 0
            && let Some(panes) = panes
        {
            options = pane_edit::targets(self.template, panes);
            if options.is_empty() {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
        if options.is_empty() {
            return Err(format!("No saved {}s", label.to_lowercase()));
        }
        let n = options.len();
        let index = match options.iter().position(|v| v.eq_ignore_ascii_case(current)) {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        if current != options[index]
            && label == "World"
            && self.fields.get(1).is_some_and(|f| f.0 == "Character")
        {
            self.fields[1].1.clear();
        }
        self.fields[self.focus].1.set_text(&options[index]);
        Ok(true)
    }

    fn key(&mut self, key: Key, height: usize) -> bool {
        let button = self.fields.len();
        match key {
            Key::Action(a) if a == "enter" && self.focus == button => return true,
            Key::Action(a) if matches!(a.as_str(), "enter" | "tab" | "down") => {
                self.focus = (self.focus + 1) % (button + 1);
            }
            Key::Action(a) if a == "up" => {
                self.focus = (self.focus + button) % (button + 1);
            }
            Key::Mouse(x, y, 0, false) if height >= 6 && (2..height - 2).contains(&y) => {
                let index = self.start(height) + y - 2;
                if index < button {
                    self.focus = index;
                } else if index == button && (2..13).contains(&x) {
                    return true;
                }
            }
            _ if self.focus < button => edit(&mut self.fields[self.focus].1, key),
            _ => {}
        }
        false
    }

    pub(super) fn draw(&self, rows: &mut [String], width: usize) -> Option<(usize, usize)> {
        let height = rows.len();
        let start = self.start(height);
        let mut cursor = None;
        let label_width = self
            .fields
            .iter()
            .map(|(label, _)| label.width())
            .max()
            .unwrap_or(0)
            .min(width / 2);
        for (y, row) in rows.iter_mut().enumerate().take(height - 2).skip(2) {
            let i = start + y - 2;
            let selected = i == self.focus;
            if let Some((label, editor)) = self.fields.get(i) {
                let prefix = format!(
                    "{} {} │ ",
                    if selected { "›" } else { " " },
                    padded(
                        if self.profile.is_some() {
                            label.trim_end_matches('?')
                        } else {
                            label
                        },
                        label_width
                    )
                );
                let mask =
                    self.template.starts_with("character password ") && i + 1 == self.fields.len();
                let (mut line, col) = input_row(editor, &prefix, mask, width);
                if let Some(options) = fields::choices(self.template, label) {
                    let text = if self.profile.is_none()
                        && editor.text().is_empty()
                        && options == ["plain", "tls"]
                    {
                        "plain"
                    } else if editor.text().is_empty() {
                        "—"
                    } else {
                        editor.text()
                    };
                    line = clip(&format!("{prefix}‹ {text} ›"), width);
                }
                if selected {
                    if fields::choices(self.template, label).is_none() {
                        cursor = Some((col, y));
                    }
                    *row = format!("\x1b[7m{}\x1b[0m", padded(&line, width));
                } else {
                    *row = line;
                }
            } else {
                let button = clip("  [ Confirm ]", width);
                *row = if selected {
                    format!("\x1b[7m{button}\x1b[0m")
                } else {
                    button
                };
                break;
            }
        }
        rows[height - 1] = clip(
            " Tab / ↑ ↓  Move    Enter  Next or confirm    Esc  Back",
            width,
        );
        cursor
    }
}

impl App {
    pub(super) fn form_key(&mut self, key: Key, height: usize) -> Result<()> {
        let panes = self.sessions.get(self.active).map(|s| &s.panes);
        let o = self.overlay.as_mut().unwrap();
        let form = o.fields.as_mut().unwrap();
        if let Key::Action(a) = &key
            && matches!(a.as_str(), "left" | "right")
            && form.cycle(&self.store, panes, a == "right")?
        {
            if form.focus == 0 {
                form.load_target(&self.store, panes, &self.controls)?;
            }
            return Ok(());
        }
        let from = form.focus;
        let submit = form.key(key, height);
        if from == 0
            && (submit || form.focus != 0)
            && let Err(error) = form.load_target(&self.store, panes, &self.controls)
        {
            form.focus = 0;
            return Err(error);
        }
        if !submit {
            return Ok(());
        }
        let values = form
            .fields
            .iter()
            .map(|(_, editor)| editor.text())
            .collect::<Vec<_>>();
        let template = form.template;
        let command = if let Some(world) = &form.character_world {
            let mut args = vec![world.as_str()];
            args.extend(values);
            fields::command(template, &args)?
        } else if let Some(profile) = &form.profile {
            profile.command(&values)?
        } else if form.settings.is_some() {
            form.settings_command(&values)?
        } else {
            fields::command(template, &values)?
        };
        if command.is_empty() {
            self.finish_form();
            self.notice = "No changes".into();
            return Ok(());
        }
        let run = Choice::Run(template, command);
        if (form.profile.is_none() && destructive(&o.title))
            || template.starts_with("character password ")
        {
            let title = if destructive(&o.title) {
                "Confirm change?"
            } else {
                "Save plaintext password on disk?"
            };
            self.overlay(
                title,
                vec![("Cancel".into(), Choice::Back), ("Confirm".into(), run)],
            );
            Ok(())
        } else {
            self.choose(run)
        }
    }
}
