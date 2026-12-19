use super::*;
use mushr::config::LoginMode;
#[path = "pane_edit.rs"]
mod pane_edit;
#[path = "trigger_picker.rs"]
mod trigger_picker;
pub(super) use pane_edit::{requires_rule, targets as rule_targets};
#[path = "profile_edit.rs"]
mod profile_edit;
#[path = "settings_edit.rs"]
mod settings_edit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormRow {
    Heading(&'static str),
    Field(usize),
}

enum PasswordView {
    Hidden,
    Visible,
    // Read-only preview, kept separate from the replacement field.
    Saved(InputBuffer),
}

pub(super) struct Form {
    password_view: PasswordView,
    template: &'static str,
    fields: Vec<(&'static str, InputBuffer)>,
    focus: usize,
    profile: Option<profile_edit::ProfileEdit>,
    character_world: Option<String>,
    inherited_login: Option<LoginMode>,
    show_overrides: bool,
    settings: Option<settings_edit::SettingsEdit>,
    loaded_target: Option<String>,
    alias_original: Option<String>,
    macro_original: Option<String>,
    trigger_picker: Option<trigger_picker::TriggerPicker>,
}

pub(super) fn trigger_actions(rule: &mushr::automation::TriggerRule) -> Vec<String> {
    use mushr::automation::TriggerAction as A;
    rule.actions
        .iter()
        .map(|action| match action {
            A::Align(alignment) => format!("align:{}", alignment.as_str()),
            A::Padding(p) => format!("padding:{p}"),
            A::Border => "border".into(),
            A::Bell => "bell".into(),
            A::Hide => "hide".into(),
            A::Activity => "activity".into(),
            A::MoveTo(p) => format!("move:{}", quoted(p)),
            A::CopyTo(p) => format!("copy:{}", quoted(p)),
            A::Highlight {
                foreground,
                background,
            } => {
                let fg = foreground.as_deref().unwrap_or("default");
                match background {
                    Some(bg) => format!("highlight:{fg},{bg}"),
                    None => format!("highlight:{fg}"),
                }
            }
        })
        .collect()
}

fn protocol_flag(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

impl Form {
    pub(super) fn for_alias(rule: &mushr::automation::AliasRule) -> Self {
        let mut form = Self::new("alias add <name> <template>");
        form.alias_original = Some(rule.name.clone());
        form.fields[0].1.set_text(&rule.name);
        form.fields[1].1.set_text(&rule.template);
        form
    }

    pub(super) fn for_macro(rule: &mushr::automation::MacroRule) -> Self {
        let mut form = Self::new("macro add <key> <command>");
        form.fields[0].1.set_text(&rule.key);
        form.fields[1].1.set_text(&rule.command);
        form.macro_original = Some(rule.key.clone());
        form
    }

    pub(super) fn for_trigger(
        template: &'static str,
        rule: &mushr::automation::TriggerRule,
    ) -> Self {
        use mushr::automation::TriggerPattern as P;
        let mut form = Self::new(template);
        let (kind, pattern) = match &rule.pattern {
            P::Literal(p) => ("literal", p),
            P::Regex(p) => ("regex", p),
        };
        let mut actions = trigger_actions(rule);
        actions.push(format!("enabled={}", rule.enabled));
        actions.push(format!("case={}", rule.case_sensitive));
        actions.push(format!("priority={}", rule.priority));
        actions.push(format!("suppress={}", rule.suppress));
        for (field, value) in form.fields.iter_mut().zip([
            rule.name.as_str(),
            kind,
            pattern.as_str(),
            &actions.join(" "),
        ]) {
            field.1.set_text(value);
        }
        form
    }
    pub(super) fn new(template: &'static str) -> Self {
        let mut form = Self {
            password_view: PasswordView::Hidden,
            template,
            fields: fields::labels(template)
                .into_iter()
                .map(|label| (label, InputBuffer::new()))
                .collect(),
            focus: 0,
            profile: None,
            character_world: None,
            inherited_login: None,
            show_overrides: false,
            settings: None,
            loaded_target: None,
            alias_original: None,
            macro_original: None,
            trigger_picker: None,
        };
        if template.starts_with("world add ") {
            form.fields[4].1.set_text("off");
            form.fields[11].1.set_text("off");
            form.fields[12].1.set_text("0");
        }
        form
    }

    pub(super) fn set_protocol_defaults(&mut self, (gmcp, mccp2): (bool, bool)) {
        self.fields[9].1.set_text(protocol_flag(gmcp));
        self.fields[10].1.set_text(protocol_flag(mccp2));
    }

    pub(super) fn for_character_add(template: &'static str, world: &WorldProfile) -> Self {
        let mut form = Self::new(template);
        form.fields.remove(0);
        form.character_world = Some(world.id.clone());
        form.inherited_login = Some(world.login_mode.clone());
        form.fields[4].1.set_text("manual");
        form.fields[8].1.set_text("off");
        form.fields[9].1.set_text("0");
        for ((_, editor), value) in form.fields[11..]
            .iter_mut()
            .zip(profile_edit::logging_values(&world.logging, true))
        {
            editor.set_text(&value);
        }
        form.fields.push(("Password", InputBuffer::new()));
        form
    }

    pub(super) fn for_app(template: &'static str, app: &App) -> Self {
        let mut form = Self::new(template);
        if template.starts_with("settings scrollback ")
            && let Some(session) = app.sessions.get(app.active)
        {
            let mut limit = InputBuffer::new();
            limit.set_text(session.panes.scrollback_limit().to_string());
            form.fields.push((fields::SCROLLBACK_LIMIT_LABEL, limit));
            return form;
        }
        if template.starts_with("pane origin ")
            && let Some(session) = app.sessions.get(app.active)
        {
            let panes = &session.panes;
            let name = panes.active();
            form.fields[0].1.set_text(name);
            if let Some(origin) = pane_edit::value(template, panes, name) {
                form.fields[1].1.set_text(&origin);
            }
            return form;
        }
        let value = if template.starts_with("input height ") {
            Some(app.input_height.to_string())
        } else if template.starts_with("output width ") {
            Some(app.output_width.to_string())
        } else if template.starts_with("input width ") {
            Some(app.input_width.to_string())
        } else {
            app.rule_panes()
                .and_then(|p| pane_edit::initial(template, p))
        };
        if let (Some(value), Some((_, editor))) = (value, form.fields.first_mut()) {
            editor.set_text(value);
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
        if self.template.starts_with("settings history ")
            || self.template.starts_with("settings scrollback ")
        {
            if self.settings.is_none() {
                self.load_settings(store)?;
            }
            return Ok(());
        }
        if self.fields.len() < 2 || self.profile.is_some() || self.character_world.is_some() {
            return Ok(());
        }
        let target = self.fields[0].1.text().to_owned();
        if self.loaded_target.as_ref() == Some(&target) {
            return Ok(());
        }
        if self.template.starts_with("protocols ") {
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

    fn password_focused(&self) -> bool {
        self.visible_fields()
            .get(self.focus)
            .is_some_and(|&i| self.fields[i].0 == "Password")
    }

    pub(super) fn picking_trigger_action(&self) -> bool {
        self.trigger_picker.is_some()
    }

    pub(super) fn mask_password(&mut self) {
        self.password_view = PasswordView::Hidden;
    }

    fn toggle_password(&mut self, store: &ConfigStore) -> Result<()> {
        if !matches!(self.password_view, PasswordView::Hidden) {
            self.mask_password();
        } else if self.template.starts_with("character edit ")
            && self.fields.last().unwrap().1.text().is_empty()
            && !self.fields[3].1.text().is_empty()
        {
            let credentials = store.load_credentials().map_err(|e| e.to_string())?;
            let saved = credentials
                .credentials
                .get(self.fields[3].1.text())
                .ok_or("No saved password")?;
            let mut preview = InputBuffer::new();
            preview.set_text(clean(&saved.password));
            self.password_view = PasswordView::Saved(preview);
        } else {
            self.password_view = PasswordView::Visible;
        }
        Ok(())
    }

    pub(super) fn hint(&self, controls: &Controls) -> String {
        if self.password_focused() {
            let Some(key) = controls.key_for_action("hide") else {
                return " Bind a shortcut to hide to toggle password visibility".into();
            };
            let hint = match self.password_view {
                PasswordView::Hidden => "Show password",
                PasswordView::Visible => "Hide password",
                PasswordView::Saved(_) => "Hide saved password    Type to replace",
            };
            return format!(" {}  {hint}", key.to_uppercase());
        }
        if let Some(picker) = &self.trigger_picker {
            return picker.hint();
        }
        if self.template.starts_with("trigger add ") && self.focus == self.visible_fields().len() {
            return " Enter to save this trigger".into();
        }
        match self
            .visible_fields()
            .get(self.focus)
            .map(|&i| self.fields[i].0)
        {
            Some("Auto connect (on or off)?") => {
                " ← → Reconnect restored tabs for this world and its characters."
            }
            Some("Connect at Startup (on or off)?") => {
                " ← → Open this profile on startup even if its tab was closed."
            }
            Some("Idle minutes (0 disables)?") => {
                " Send after this many minutes without an outgoing command. Zero turns it off."
            }
            Some("Send if idle?") => " Send this line once per idle interval. Saved as plain text.",
            _ => self.default_hint(),
        }
        .into()
    }

    fn default_hint(&self) -> &'static str {
        if self.template.starts_with("alias add ") {
            " Example   Name: at   Template: attack $*   ($1 = first argument)"
        } else if self.template.starts_with("macro add ") {
            " Try alt-g or F12. The macro overrides that shortcut while playing."
        } else if self.template.starts_with("trigger add ") {
            match self.focus {
                0 => " Name this trigger. Reusing a name replaces the rule in this scope.",
                1 => " ← → Choose literal text or a regular expression",
                2 => " Enter the pattern without quotes. Example   pages you:",
                _ => " Enter to choose actions, colors, pane destinations and formatting",
            }
        } else if self.template.starts_with("pane origin ") {
            " ← → Choose a pane and where its first message appears. New messages stay in order."
        } else if self.template.starts_with("scope ") {
            " ← → Choose which rules to edit. Character overrides world, then global."
        } else if self.template.starts_with("alias preview ") {
            " Enter a command such as at goblin. Nothing will be sent."
        } else if self.template.starts_with("trigger preview ") {
            " Enter sample incoming text to see matches without running actions."
        } else if requires_rule(self.template) && self.focus == 0 {
            " ← → Choose a saved rule in the current scope"
        } else if self.template.starts_with("trigger priority ") {
            " Higher numbers run first. Equal priorities run in name order."
        } else if self.template.starts_with("trigger suppress ") {
            " ← → On stops later triggers from matching the same line."
        } else if self.template.starts_with("character password ") {
            " Password stored as plaintext"
        } else if self.template.starts_with("character add ")
            || self.template.starts_with("character edit ")
        {
            " Blank username uses Name. Blank password keeps the saved password."
        } else if self.profile.is_some() {
            " ← → Cycle choices    Confirm saves changed fields only"
        } else {
            " ← → Cycle choices    ? Optional    No quotes needed"
        }
    }

    fn world_add_field_visible(&self, index: usize) -> bool {
        match index {
            6 => self.fields[5].1.text() == "template",
            7 | 8 => self.fields[5].1.text() == "prompts",
            _ => true,
        }
    }

    // Keep the command fields intact while navigating only the visible rows.
    fn visible_fields(&self) -> Vec<usize> {
        let mut rows = if self.inherited_login.is_some() {
            let mut rows = vec![0, 1, self.fields.len() - 1, 4];
            match self.fields[4].1.text() {
                "template" => rows.push(5),
                "prompts" => rows.extend([6, 7]),
                "inherit" if self.show_overrides => match self.inherited_login {
                    Some(LoginMode::Template) => rows.push(5),
                    Some(LoginMode::Prompts) => rows.extend([6, 7]),
                    _ => {}
                },
                _ => {}
            }
            rows.extend(8..self.fields.len() - 1);
            rows
        } else if self.template.starts_with("world add ") {
            (0..self.fields.len())
                .filter(|&i| self.world_add_field_visible(i))
                .collect()
        } else {
            (0..self.fields.len()).collect()
        };
        if let Some(position) = rows
            .iter()
            .position(|&i| self.fields[i].0 == "Log transcripts")
            && self.fields[rows[position]].1.text() != "on"
        {
            rows.truncate(position + 1);
        }
        rows
    }

    // A heading occupies a display row without taking keyboard focus.
    fn display_rows(&self) -> Vec<FormRow> {
        let mut rows = Vec::new();
        for (focus, index) in self.visible_fields().into_iter().enumerate() {
            match self.fields[index].0 {
                "Log transcripts" => rows.push(FormRow::Heading("  Logging")),
                "GMCP (on or off)" if self.template.starts_with("world ") => {
                    rows.push(FormRow::Heading("  Connection protocols"));
                }
                _ => {}
            }
            rows.push(FormRow::Field(focus));
        }
        rows
    }

    // Recompute on mode changes only, so clearing a field keeps the cursor in place.
    fn update_overrides(&mut self) {
        self.show_overrides = match self.inherited_login {
            Some(LoginMode::Template) => !self.fields[5].1.text().is_empty(),
            Some(LoginMode::Prompts) => self.fields[6..8].iter().any(|(_, e)| !e.text().is_empty()),
            _ => false,
        };
    }

    fn start(&self, height: usize) -> usize {
        let rows = self.display_rows();
        let position = rows
            .iter()
            .position(|&row| row == FormRow::Field(self.focus))
            .unwrap_or(rows.len());
        (position + 1).saturating_sub(height - 4)
    }

    fn cycle(&mut self, store: &ConfigStore, panes: Option<&Panes>, forward: bool) -> Result<bool> {
        let Some(&index) = self.visible_fields().get(self.focus) else {
            return Ok(false);
        };
        let (label, editor) = &self.fields[index];
        let label = *label;
        let mut current = editor.text();
        let mut options = Vec::new();
        if let Some(fixed) = fields::choices(self.template, label) {
            if self.profile.is_none() && current.is_empty() && fixed == ["plain", "tls"] {
                current = "plain";
            }
            let fixed = match panes {
                Some(panes) if self.template.starts_with("scope ") => panes.available_scopes(),
                _ => fixed,
            };
            if current.is_empty() && fixed == ["literal", "regex"] {
                current = "literal";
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
        let selected = options
            .iter()
            .position(|v| v == current)
            .or_else(|| options.iter().position(|v| v.eq_ignore_ascii_case(current)));
        let choice = match selected {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        if current != options[choice]
            && label == "World"
            && self.fields.get(1).is_some_and(|f| f.0 == "Character")
        {
            self.fields[1].1.clear();
        }
        self.fields[index].1.set_text(&options[choice]);
        if label == "Login method?" {
            self.update_overrides();
            self.fields[2].1.set_text(if options[choice] == "manual" {
                "false"
            } else {
                "true"
            });
        }
        Ok(true)
    }

    fn has_clear_scrollback(&self) -> bool {
        self.template.starts_with("settings scrollback ")
    }

    fn key(&mut self, key: Key, height: usize) -> bool {
        let visible = self.visible_fields();
        let button = visible.len();
        let last = button + usize::from(self.profile.is_some() || self.has_clear_scrollback());
        match key {
            Key::Action(a) if a == "enter" && (button..=last).contains(&self.focus) => return true,
            Key::Action(a) if matches!(a.as_str(), "left" | "right") && self.focus >= button => {
                if last != button {
                    self.focus = if self.focus == button { last } else { button };
                }
            }
            Key::Action(a) if matches!(a.as_str(), "enter" | "tab" | "down") => {
                self.focus = (self.focus + 1) % (last + 1);
            }
            Key::Action(a) if a == "up" => {
                self.focus = if self.focus == 0 {
                    button
                } else {
                    self.focus - 1
                };
            }
            Key::Mouse(x, y, 0, false) if height >= 6 && (2..height - 2).contains(&y) => {
                let index = self.start(height) + y - 2;
                let rows = self.display_rows();
                if let Some(FormRow::Field(focus)) = rows.get(index) {
                    self.focus = *focus;
                } else if index == rows.len() {
                    if (2..13).contains(&x) {
                        self.focus = button;
                        return true;
                    }
                    if (self.profile.is_some() && (14..24).contains(&x))
                        || (self.has_clear_scrollback() && (14..42).contains(&x))
                    {
                        self.focus = last;
                        return true;
                    }
                }
            }
            _ if self.focus < button => {
                let field = &mut self.fields[visible[self.focus]];
                if !matches!(field.0, "Login method?" | "Log transcripts") {
                    edit(&mut field.1, key);
                }
            }
            _ => {}
        }
        false
    }

    pub(super) fn draw(
        &self,
        rows: &mut [String],
        width: usize,
        accent: &str,
    ) -> Option<(usize, usize)> {
        if let Some(picker) = &self.trigger_picker {
            return picker.draw(rows, width, accent);
        }
        let height = rows.len();
        let start = self.start(height);
        let mut cursor = None;
        let visible = self.visible_fields();
        let display = self.display_rows();
        let label_width = visible
            .iter()
            .map(|&i| self.fields[i].0.width())
            .max()
            .unwrap_or(0)
            .min(width / 2);
        for (y, row) in rows.iter_mut().enumerate().take(height - 2).skip(2) {
            let i = start + y - 2;
            if let Some(FormRow::Heading(title)) = display.get(i) {
                *row = format!("{accent}{}\x1b[0m", clip(title, width));
            } else if let Some(&FormRow::Field(focus)) = display.get(i) {
                let selected = focus == self.focus;
                let index = visible[focus];
                let (label, editor) = &self.fields[index];
                let prefix = format!(
                    "{} {} │ ",
                    if selected { "›" } else { " " },
                    padded(
                        if self.profile.is_some() || self.character_world.is_some() {
                            label.trim_end_matches('?')
                        } else {
                            label
                        },
                        label_width
                    )
                );
                let mask = *label == "Password"
                    && (!selected || matches!(self.password_view, PasswordView::Hidden));
                let editor = match &self.password_view {
                    PasswordView::Saved(preview) if selected && *label == "Password" => preview,
                    _ => editor,
                };
                let (mut line, col) = input_row(editor, &prefix, mask, width);
                if let Some(options) = fields::choices(self.template, label) {
                    let text = if *label == "Login method?" && editor.text() == "inherit" {
                        match self.inherited_login {
                            Some(LoginMode::Manual) => "inherit (manual)",
                            Some(LoginMode::Template) => "inherit (template)",
                            Some(LoginMode::Prompts) => "inherit (prompts)",
                            None => "inherit",
                        }
                    } else if self.profile.is_none()
                        && editor.text().is_empty()
                        && options == ["plain", "tls"]
                    {
                        "plain"
                    } else if editor.text().is_empty() && options == ["literal", "regex"] {
                        "literal"
                    } else if editor.text().is_empty() {
                        "—"
                    } else {
                        editor.text()
                    };
                    line = clip(&format!("{prefix}‹ {text} ›"), width);
                }
                if self.template.starts_with("trigger add ")
                    && index == 3
                    && editor.text().is_empty()
                {
                    line = clip(&format!("{prefix}Enter to choose actions"), width);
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
                let confirm = if self.focus == visible.len() {
                    "\x1b[7m  [ Confirm ]\x1b[0m"
                } else {
                    "  [ Confirm ]"
                };
                let delete = if self.has_clear_scrollback() {
                    if self.focus == visible.len() + 1 {
                        "\x1b[7m [ Clear saved scrollback ]\x1b[0m"
                    } else {
                        " [ Clear saved scrollback ]"
                    }
                } else if self.profile.is_some() {
                    if self.focus == visible.len() + 1 {
                        "\x1b[7m [ Delete ]\x1b[0m"
                    } else {
                        " [ Delete ]"
                    }
                } else {
                    ""
                };
                *row = format!("{confirm}{delete}");
                break;
            }
        }
        let filename_focused = visible
            .get(self.focus)
            .is_some_and(|&index| self.fields[index].0 == "Filename?");
        rows[height - 1] = clip(
            if filename_focused {
                " Filename variables  {world}  {char}  {date}"
            } else {
                " Tab / ↑ ↓  Move    Enter  Next or confirm    Esc  Back"
            },
            width,
        );
        cursor
    }
}

impl App {
    pub(super) fn save_character_form(&mut self, command: &str) -> Result<()> {
        let password = self
            .overlay
            .as_ref()
            .and_then(|o| o.back.as_ref())
            .and_then(|o| o.fields.as_ref())
            .and_then(|f| f.fields.last())
            .filter(|(label, _)| *label == "Password")
            .ok_or("Missing password field")?
            .1
            .text();
        self.notice = profiles::save_character_with_password(&self.store, command, password)?;
        self.refresh_idle_settings()?;
        self.finish_form();
        Ok(())
    }

    pub(super) fn form_key(&mut self, key: Key, height: usize) -> Result<()> {
        let o = self.overlay.as_mut().unwrap();
        let panes = o
            .back
            .as_deref()
            .and_then(Overlay::rule_target)
            .map(|r| &r.panes)
            .or_else(|| self.sessions.get(self.active).map(|s| &s.panes));
        let form = o.fields.as_mut().unwrap();
        if let Some(picker) = &mut form.trigger_picker {
            match picker.key(key) {
                Some(true) => {
                    let value = picker.value();
                    form.fields[3].1.set_text(&value);
                    form.trigger_picker = None;
                }
                Some(false) => form.trigger_picker = None,
                None => {}
            }
            return Ok(());
        }
        if form.template.starts_with("trigger add ")
            && form.focus == 3
            && matches!(&key, Key::Action(a) if a == "enter")
        {
            let mut picker = trigger_picker::TriggerPicker::new(form.fields[3].1.text())?;
            if let Some(panes) = panes {
                picker.destinations = panes
                    .layout()
                    .pane_ids()
                    .filter(|&id| id != "main")
                    .map(str::to_owned)
                    .collect();
            }
            form.trigger_picker = Some(picker);
            return Ok(());
        }
        if matches!(&key, Key::Action(a) if a == "hide") && form.password_focused() {
            return form.toggle_password(&self.store);
        }
        if matches!(form.password_view, PasswordView::Saved(_))
            && matches!(key, Key::Text(_) | Key::Paste(_))
        {
            form.mask_password();
        }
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
        if submit && form.has_clear_scrollback() && form.focus == form.visible_fields().len() + 1 {
            return self.confirm_clear_scrollback();
        }
        if submit
            && let Some(profile) = &form.profile
            && form.focus == form.visible_fields().len() + 1
        {
            let target = mushr::automation::parse_command(&profile.prefix)
                .map_err(|error| error.to_string())?;
            let (world_id, character_id) = match target.as_slice() {
                [kind, action, world] if kind == "world" && action == "edit" => (world, None),
                [kind, action, world, character] if kind == "character" && action == "edit" => {
                    (world, Some(character))
                }
                _ => return Err("Invalid profile target".into()),
            };
            let target = self.saved_profile(world_id, character_id.map(String::as_str))?;
            if let Some(character) = &target.character {
                self.profile_form(
                    "Delete character",
                    "character delete <world> <character>",
                    &target.world,
                    Some(character),
                )?;
            } else {
                self.profile_form("Delete world", "world delete <world>", &target.world, None)?;
            }
            return Ok(());
        }
        if submit || from != form.focus {
            form.mask_password();
        }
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
        let mut values = form
            .fields
            .iter()
            .map(|(_, editor)| editor.text())
            .collect::<Vec<_>>();
        let save_password =
            form.inherited_login.is_some() && values.pop().is_some_and(|p| !p.is_empty());
        if form.inherited_login.is_some() && values[1].is_empty() {
            values[1] = values[0];
        }
        let template = form.template;
        if template.starts_with("world add ") {
            // Keep drafts when switching modes, but submit only the active login fields.
            for (index, value) in values.iter_mut().enumerate() {
                if !form.world_add_field_visible(index) {
                    *value = "";
                }
            }
            // Leave untouched defaults inherited from the wildcard preference.
            let (gmcp, mccp2) = network::features(&self.store, "*")?;
            if values[9..11] == [protocol_flag(gmcp), protocol_flag(mccp2)] {
                values[9..11].fill("");
            }
        }
        if template.starts_with("settings scrollback ") {
            let (persist, limit) = form.scrollback_changes(&values)?;
            return self.save_scrollback_settings(persist, limit);
        }
        let command = if let Some(original) = &form.macro_original {
            if values.len() != 2 || values[0].trim().is_empty() || values[1].trim().is_empty() {
                return Err("Key and command are required".into());
            }
            format!(
                "macro edit {} {} {}",
                quoted(original),
                quoted(values[0]),
                quoted(values[1])
            )
        } else if let Some(original) = &form.alias_original {
            if values.len() != 2 || values[0].trim().is_empty() || values[1].trim().is_empty() {
                return Err("Name and template are required".into());
            }
            format!(
                "alias edit {} {} {}",
                quoted(original),
                quoted(values[0]),
                quoted(values[1])
            )
        } else if let Some(world) = &form.character_world {
            if values[11] != "on" {
                values[12..].fill("");
            }
            let mut args = vec![world.as_str()];
            args.extend(values);
            fields::command(template, &args)?
        } else if let Some(profile) = &form.profile {
            let changes = profile.command(&values)?;
            if save_password && changes.is_empty() {
                profile.prefix.clone()
            } else {
                changes
            }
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
        if save_password {
            self.overlay(
                "Save plaintext password on disk?",
                vec![
                    ("Cancel".into(), Choice::Back),
                    ("Confirm".into(), Choice::SaveCharacter(command)),
                ],
            );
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
