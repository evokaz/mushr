use super::*;
mod fields;
mod form;
mod macros;
#[cfg(test)]
mod navigation_tests;
mod rule_target;
use rule_target::TargetAction;
mod shortcuts;
mod slash;
#[derive(Clone, Copy, PartialEq, Eq)]
enum BackupAction {
    Export,
    Import,
}

#[derive(Clone)]
enum Choice {
    Manual,
    BackupPath(BackupAction),
    ImportBackup(String),
    FactoryReset,
    ConfirmReset,
    ClearSavedScrollback,
    Trigger(String),
    Alias(String),
    Macro(String),
    RuleTarget(String, Option<String>, Option<String>, Box<TargetAction>),
    Menu(&'static str),
    Action(String),
    Visibility(&'static str),
    WorldEntry(String, Option<String>),
    Switch(usize),
    Form(&'static str, &'static str),
    ProfileWorld(&'static str, &'static str, String),
    ProfileCharacter(&'static str, &'static str, String, String),
    Run(&'static str, String),
    SaveCharacter(String),
    Recall(String),
    Confirm(Box<Choice>),
    Quit,
    Back,
}
type Items = Vec<(String, Choice)>;
const CLEAR_SCROLLBACK_WARNING: &str = "Delete saved scrollback for all worlds, characters and quick connections? Live panes and command history will stay intact.";
const RESET_WARNING: &str = "All worlds, characters, passwords, triggers, aliases, macros, settings and saved history will be deleted. Connections will close.";
const IMPORT_WARNING: &str = "Import replaces all current worlds, characters, passwords, triggers, aliases, macros and settings. Saved history will be deleted and connections will close. Only import a trusted backup.";
const EXPORT_WARNING: &str = "Backup includes plaintext passwords. Keep it private.";
fn wrapped_notice(text: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut lines = vec![];
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + word.width() + 1 > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if line.width() + g.width() > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
fn draw_warning(rows: &mut [String], width: usize, start: usize, warning: &str) {
    let end = rows.len().saturating_sub(2);
    for (row, line) in rows[..end]
        .iter_mut()
        .skip(start)
        .zip(wrapped_notice(warning, width.saturating_sub(2)))
    {
        *row = format!(" {line}");
    }
}

pub(super) struct InfoPane {
    title: &'static str,
    text: String,
    offset: usize,
}

impl InfoPane {
    fn lines(&self, width: usize) -> Vec<(bool, String)> {
        let mut result = Vec::new();
        let mut heading = true;
        for line in self.text.lines() {
            if line.is_empty() {
                result.push((false, String::new()));
            } else {
                for part in wrapped_notice(line, width.saturating_sub(3)) {
                    result.push((heading, part));
                }
            }
            heading = line.is_empty();
        }
        result
    }

    fn draw(&self, rows: &mut [String], width: usize, accent: &str) {
        let height = rows.len() - 1;
        let body = self.lines(width);
        let start = self.offset.min(body.len().saturating_sub(height));
        let title = format!(
            " {}  ·  {}–{} of {}  ·  PgUp/PgDn scroll  ·  Esc close",
            self.title,
            start + 1,
            (start + height).min(body.len()),
            body.len()
        );
        rows[0] = format!("{accent}{}\x1b[0m", input_separator(&title, width));
        for (row, (heading, line)) in rows[1..].iter_mut().zip(body.iter().skip(start)) {
            *row = if *heading {
                format!("{accent} {line}\x1b[0m")
            } else {
                format!("   {line}")
            };
        }
    }
}

impl App {
    fn show_info(&mut self, title: &'static str, text: String) {
        self.overlay = None;
        let opening = self.info_pane.is_none();
        self.info_pane = Some(InfoPane {
            title,
            text: if text.trim().is_empty() {
                "Empty result".into()
            } else {
                text
            },
            offset: 0,
        });
        if opening {
            self.resize_sessions();
        }
    }

    fn info_key(&mut self, key: &Key) -> bool {
        let height = self.info_height().saturating_sub(1) as usize;
        let (up, step) = match key {
            Key::Action(a) if a == "esc" => {
                self.info_pane = None;
                self.resize_sessions();
                return true;
            }
            Key::Action(a) if a == "pageup" || a == "pagedown" => (a == "pageup", height),
            Key::Mouse(_, y, b @ (64 | 65), false)
                if *y > self.output_size().1 as usize
                    && *y <= (self.output_size().1 + self.info_height()) as usize =>
            {
                (*b == 64, 1)
            }
            _ => return false,
        };
        let pane = self.info_pane.as_mut().unwrap();
        let last = pane
            .lines(self.size.0 as usize)
            .len()
            .saturating_sub(height);
        let start = pane.offset.min(last);
        pane.offset = if up {
            start.saturating_sub(step)
        } else {
            (start + step).min(last)
        };
        true
    }
}

pub(super) struct Overlay {
    title: String,
    menu_name: Option<&'static str>,
    items: Items,
    index: usize,
    edit: InputBuffer,
    form: Option<&'static str>,
    fields: Option<form::Form>,
    history: bool,
    command_split: bool,
    dashboard: bool,
    sidebar: bool,
    shortcuts: Option<shortcuts::Editor>,
    backup_path: Option<BackupAction>,
    warning: Option<&'static str>,
    rules: Option<Box<rule_target::RuleTargetContext>>,
    back: Option<Box<Self>>,
}
fn clip(text: &str, width: usize) -> String {
    let mut used = 0;
    clean(text)
        .graphemes(true)
        .take_while(|g| {
            used += g.width();
            used <= width
        })
        .collect()
}
fn edit(input: &mut InputBuffer, key: Key) {
    match key {
        Key::Text(c) if !c.is_control() && input.text().len() < 65536 => input.insert(c),
        Key::Paste(s) => {
            if input.text().len() + s.len() <= 65536 {
                input.insert_str(&clean(&s.replace(['\r', '\n'], " ")))
            }
        }
        Key::Action(a) => {
            match a.as_str() {
                "left" => input.left(),
                "right" => input.right(),
                "wordleft" => input.word_left(),
                "wordright" => input.word_right(),
                "home" => input.home(),
                "end" => input.end(),
                "backspace" => input.backspace(),
                "delete" => input.delete(),
                "up" => input.history_up(),
                "down" => input.history_down(),
                _ => false,
            };
        }
        _ => {}
    }
}
impl Overlay {
    fn grouped(&self) -> bool {
        matches!(self.title.as_str(), "Settings" | "Worlds" | "Appearance")
    }
    fn filtered(&self) -> Vec<&(String, Choice)> {
        let q = self.edit.text().to_lowercase();
        self.items
            .iter()
            .filter(|(s, _)| !self.history || s.to_lowercase().contains(&q))
            .collect()
    }
    fn offset(&self, n: usize) -> usize {
        self.index.saturating_add(1).saturating_sub(n)
    }
    fn mask(&self) -> bool {
        self.form
            .is_some_and(|s| s.to_lowercase().contains("password"))
    }
}
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

impl App {
    fn warning_fits(&self, warning: &str, start: usize) -> bool {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        w >= 12
            && h >= 6
            && start + wrapped_notice(warning, w.saturating_sub(2)).len() <= h.saturating_sub(2)
    }
    fn reload_other_automation(&mut self) {
        // A separate editor may change rules inherited by the active session too.
        let separate_editor = self
            .overlay
            .as_ref()
            .and_then(Overlay::rule_target)
            .is_some();
        for (i, session) in self.sessions.iter_mut().enumerate() {
            if separate_editor || i != self.active {
                let _ = session.panes.reload_automation();
            }
        }
    }

    fn show_aliases(&mut self, selected: Option<&str>) -> Result<()> {
        let panes = self.rule_panes_mut()?;
        panes.reload_automation()?;
        let mut items: Items = panes
            .effective_aliases()
            .into_iter()
            .map(|(rule, origin)| {
                (
                    format!(
                        "{} [{} · {origin}] = {}",
                        rule.name,
                        if rule.enabled { "enabled" } else { "disabled" },
                        rule.template
                    ),
                    Choice::Alias(rule.name),
                )
            })
            .collect();
        if items.is_empty() {
            items.push((
                "No aliases yet. Choose Add alias to create one.".into(),
                Choice::Back,
            ));
        }
        let mut previous = 0;
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| o.title == "Aliases for this scope")
        {
            previous = self.overlay.as_ref().unwrap().index;
            let old = self.overlay.take().unwrap();
            self.overlay = old.back.map(|p| *p);
        }
        self.overlay("Aliases for this scope", items);
        let page = self.overlay.as_mut().unwrap();
        page.index = selected
            .and_then(|name| {
                page.items
                    .iter()
                    .position(|(_, c)| matches!(c, Choice::Alias(n) if n == name))
            })
            .unwrap_or_else(|| previous.min(page.items.len() - 1));
        Ok(())
    }

    fn require_alias_scope(&self, name: &str) -> Result<()> {
        let panes = self.rule_panes().ok_or("Choose a rule scope")?;
        if let Some((_, origin)) = panes
            .effective_aliases()
            .iter()
            .find(|(r, _)| r.name == name)
            && *origin != panes.edit_scope()
        {
            return Err(format!("Choose the {origin} scope to edit this alias"));
        }
        Ok(())
    }

    fn edit_alias(&mut self, name: &str) -> Result<()> {
        self.require_alias_scope(name)?;
        let rule = self
            .rule_panes_mut()?
            .edit_aliases()
            .iter()
            .find(|r| r.name == name)
            .cloned()
            .ok_or("Alias unavailable")?;
        self.overlay("Edit alias", vec![]);
        self.overlay.as_mut().unwrap().fields = Some(form::Form::for_alias(&rule));
        Ok(())
    }

    fn show_triggers(&mut self, selected: Option<&str>) -> Result<()> {
        let panes = self.rule_panes_mut()?;
        panes.reload_automation()?;
        let rules = panes.effective_triggers();
        let mut items: Items = rules
            .iter()
            .map(|(rule, origin)| {
                let (kind, pattern) = match &rule.pattern {
                    mushr::automation::TriggerPattern::Literal(p) => ("literal", p),
                    mushr::automation::TriggerPattern::Regex(p) => ("regex", p),
                };
                (
                    format!(
                        "{} [{} · {origin} · priority {}] {kind} {pattern} → {}",
                        rule.name,
                        if rule.enabled { "enabled" } else { "disabled" },
                        rule.priority,
                        form::trigger_actions(rule).join(" ")
                    ),
                    Choice::Trigger(rule.name.clone()),
                )
            })
            .collect();
        if items.is_empty() {
            items.push((
                "No triggers yet. Choose Add trigger to create one.".into(),
                Choice::Back,
            ));
        }
        let mut previous = 0;
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| o.title == "Triggers for this scope")
        {
            previous = self.overlay.as_ref().unwrap().index;
            let old = self.overlay.take().unwrap();
            self.overlay = old.back.map(|p| *p);
        }
        self.overlay("Triggers for this scope", items);
        let page = self.overlay.as_mut().unwrap();
        page.index = selected
            .and_then(|name| {
                page.items
                    .iter()
                    .position(|(_, c)| matches!(c, Choice::Trigger(n) if n == name))
            })
            .unwrap_or_else(|| previous.min(page.items.len() - 1));
        Ok(())
    }

    fn edit_trigger(&mut self, name: &str) -> Result<()> {
        self.require_trigger_scope(name)?;
        let rule = self
            .rule_panes_mut()?
            .edit_triggers()
            .iter()
            .find(|r| r.name == name)
            .cloned()
            .ok_or("Trigger unavailable")?;
        let template = "trigger add <name> literal|regex <pattern> <actions>";
        let fields = form::Form::for_trigger(template, &rule);
        self.overlay("Edit trigger", vec![]);
        self.overlay.as_mut().unwrap().fields = Some(fields);
        Ok(())
    }

    fn require_trigger_scope(&mut self, name: &str) -> Result<()> {
        let panes = self.rule_panes_mut()?;
        if let Some((_, origin)) = panes
            .effective_triggers()
            .iter()
            .find(|(r, _)| r.name == name)
            && *origin != panes.edit_scope()
        {
            return Err(format!("Choose the {origin} scope to edit this trigger"));
        }
        Ok(())
    }
    fn overlay(&mut self, title: &str, items: Items) {
        if let Some(form) = self.overlay.as_mut().and_then(|o| o.fields.as_mut()) {
            form.mask_password();
        }
        self.overlay = Some(Overlay {
            title: title.into(),
            menu_name: None,
            items,
            index: 0,
            edit: InputBuffer::new(),
            form: None,
            fields: None,
            history: false,
            command_split: false,
            dashboard: false,
            sidebar: false,
            shortcuts: None,
            backup_path: None,
            warning: None,
            rules: None,
            back: self.overlay.take().map(Box::new),
        })
    }
    pub(super) fn menu(&mut self, name: &'static str) {
        if name == "Menu" {
            self.menu("Worlds");
            let menu = self.overlay.as_mut().unwrap();
            menu.dashboard = true;
            menu.sidebar = true;
            return;
        }
        self.overlay(name, self.menu_items(name));
        let page = self.overlay.as_mut().unwrap();
        page.menu_name = Some(name);
        if name == "Keyboard shortcuts" {
            page.shortcuts = Some(shortcuts::Editor::default());
        }
    }

    fn menu_items(&self, name: &str) -> Items {
        use Choice::*;
        let mut items: Items = vec![];
        let action = |s: &str| Action(s.into());
        // Keep hidden actions available to slash commands and profile editors.
        let profile_items = profiles::MENU
            .iter()
            .filter(|(_, template)| !template.starts_with("character password "))
            .filter(|(label, _)| {
                !matches!(
                    *label,
                    "List worlds" | "List characters" | "Delete world" | "Delete character"
                )
            })
            .filter(|(label, _)| {
                name != "Worlds"
                    || !matches!(
                        *label,
                        "Edit world"
                            | "Edit character"
                            | "History settings"
                            | "Scrollback settings"
                    )
            })
            .filter(|(_, template)| name != "Settings" || template.starts_with("settings "))
            .map(|&(label, template)| (label.into(), Form(label, template)));
        match name {
            "Worlds" => {
                items.push(("Quick connect".into(), action("quick")));
                if let Ok(worlds) = self.store.load_worlds() {
                    for (label, world, character) in profiles::world_tree(&worlds) {
                        items.push((label, WorldEntry(world.into(), character.map(String::from))));
                    }
                }
                items.extend(profile_items);
            }
            "Connections" => {
                for (i, s) in self.sessions.iter().enumerate() {
                    items.push((s.label(), Switch(i)))
                }
                for a in ["Disconnect", "Reconnect", "Close"] {
                    items.push((a.into(), Confirm(Box::new(action(&a.to_lowercase())))))
                }
            }
            "Panes" | "Automation" => {
                if name == "Panes" {
                    items.extend([
                        ("Next pane".into(), action("nextpane")),
                        ("Live and history".into(), action("split")),
                        ("Input history".into(), action("history")),
                    ]);
                }
                for &(l, c) in panes::MENU {
                    // Keep slash-only commands registered for completion.
                    if c == "pane limit <lines>" || c.starts_with("scope ") {
                        continue;
                    }
                    if automation_command(c) == (name == "Automation") {
                        items.push((l.into(), Form(l, c)))
                    }
                }
            }
            "Settings" => {
                items.push(("Appearance".into(), Menu("Appearance")));
                items.push(("Keyboard shortcuts".into(), Menu("Keyboard shortcuts")));
                for &(l, c) in controls::MENU {
                    if matches!(c.split_whitespace().next(), Some("bind" | "unbind")) {
                        continue;
                    }
                    items.push((l.into(), Form(l, c)))
                }
                items.extend(profile_items);
                items.push((
                    "Export configuration backup".into(),
                    BackupPath(BackupAction::Export),
                ));
                items.push((
                    "Import configuration backup".into(),
                    BackupPath(BackupAction::Import),
                ));
                items.push(("Reset to factory settings".into(), FactoryReset));
            }
            "Appearance" => {
                for a in ["Cyan", "Green", "Magenta", "Blue"] {
                    items.push((a.into(), action(a)))
                }
                for (label, command, enabled) in [
                    ("Show status", "status", self.show_status),
                    ("Online", "online", self.show_online),
                    ("Idle", "idle", self.show_idle),
                    ("Typed", "typed", self.show_typed),
                ] {
                    let state = if enabled { "On" } else { "Off" };
                    items.push((format!("{label:<13} {state:<3}"), Visibility(command)));
                }
                for (label, template, value, unit) in [
                    (
                        "Input height",
                        "input height <rows>",
                        self.input_height,
                        if self.input_height == 1 {
                            "row"
                        } else {
                            "rows"
                        },
                    ),
                    (
                        "Input width",
                        "input width <columns>",
                        self.input_width,
                        "columns",
                    ),
                    (
                        "Output width",
                        "output width <columns>",
                        self.output_width,
                        "columns",
                    ),
                ] {
                    items.push((format!("{label:<13} {value} {unit}"), Form(label, template)));
                }
            }
            "Quit" => {
                items.push(("Quit mushr".into(), action("quit")));
            }
            "Help" => {
                items.push(("Command manual".into(), Manual));
                items.push((
                    format!("mushr {} • GPL-3.0-or-later", env!("CARGO_PKG_VERSION")),
                    Back,
                ));
                items.push(("Keyboard shortcuts".into(), Menu("Keyboard shortcuts")));
            }
            _ => {}
        }
        items
    }

    // A completed action can have several intermediate pickers and prompts.
    // Keep the originating menu and its parents, but discard that entire draft.
    fn finish_form(&mut self) {
        while let Some(mut page) = self.overlay.take() {
            if let Some(name) = page.menu_name {
                if name == "Worlds" {
                    // Saved connections precede the actions, so their indices
                    // shift whenever a world or character is added or deleted.
                    let items = self.menu_items(name);
                    if let Some((_, Choice::Form(_, template))) = page.items.get(page.index)
                        && let Some(index) = items.iter().position(
                            |(_, choice)| matches!(choice, Choice::Form(_, t) if t == template),
                        )
                    {
                        page.index = index;
                    }
                    page.index = page.index.min(items.len().saturating_sub(1));
                    page.items = items;
                } else if name == "Appearance" {
                    page.items = self.menu_items(name);
                }
                self.overlay = Some(page);
                break;
            }
            self.overlay = page.back.map(|parent| *parent);
        }
    }

    fn choose(&mut self, c: Choice) -> Result<()> {
        use Choice::*;
        if matches!(&c, Form(_, template) if automation_command(template))
            || matches!(&c, Run(template, _) if automation_command(template) && self.rule_panes().is_none())
        {
            return self.pick_rule_target(TargetAction::Open(c));
        }
        self.apply_choice(c)
    }

    // A choice from the scope tree already has its target.
    fn apply_choice(&mut self, c: Choice) -> Result<()> {
        use Choice::*;
        match c {
            RuleTarget(label, world, character, action) => {
                let next = match *action {
                    TargetAction::Open(next) => next,
                    TargetAction::Transfer { kind, name, moving } => {
                        let message = self.rule_panes_mut()?.transfer_rule(
                            kind.command(),
                            &name,
                            world.as_deref(),
                            character.as_deref(),
                            moving,
                        )?;
                        self.reload_other_automation();
                        self.choose(Back)?;
                        kind.refresh(self, &name)?;
                        self.notice = format!("{message} · {label}");
                        return Ok(());
                    }
                };
                let panes = Panes::new(&self.store, world.as_deref(), character.as_deref())?;
                self.overlay.as_mut().unwrap().rules =
                    Some(Box::new(rule_target::RuleTargetContext { panes, label }));
                if matches!(&next, Form(_, t) | Run(t, _) if t.starts_with("scope ")) {
                    self.menu("Automation");
                } else {
                    self.apply_choice(next)?;
                }
            }
            Macro(key) => self.edit_macro(&key)?,
            BackupPath(operation) => {
                self.overlay(
                    if operation == BackupAction::Import {
                        "Import backup file"
                    } else {
                        "Export JSON backup"
                    },
                    vec![],
                );
                self.overlay.as_mut().unwrap().backup_path = Some(operation);
            }
            ImportBackup(path) => {
                if !self.warning_fits(IMPORT_WARNING, 5) {
                    self.notice = "Resize the terminal to read the full warning".into();
                    return Ok(());
                }
                self.import_backup(&path)?;
                self.overlay = None;
            }
            FactoryReset => {
                self.overlay(
                    "Reset to factory settings?",
                    vec![
                        ("Cancel".into(), Back),
                        ("Confirm reset".into(), ConfirmReset),
                    ],
                );
                self.overlay.as_mut().unwrap().warning = Some(RESET_WARNING);
            }
            ClearSavedScrollback => {
                if !self.warning_fits(CLEAR_SCROLLBACK_WARNING, 5) {
                    self.notice = "Resize the terminal to read the full warning".into();
                    return Ok(());
                }
                // Stop outstanding writes before deleting any target's checkpoint.
                for session in &mut self.sessions {
                    session.panes.prepare_scrollback_clear();
                }
                let removed = Panes::clear_saved_scrollback(&self.store)
                    .map_err(|e| format!("Could not clear all saved scrollback: {e}"))?;
                for session in &mut self.sessions {
                    session.panes.scrollback_cleared();
                }
                self.choose(Back)?;
                self.notice = match removed {
                    0 => "No saved scrollback found".into(),
                    _ => "Saved scrollback cleared".into(),
                };
            }
            ConfirmReset => {
                if !self.warning_fits(RESET_WARNING, 5) {
                    self.notice = "Resize the terminal to read the full warning".into();
                    return Ok(());
                }
                self.factory_reset()?;
                self.overlay = None;
            }
            Trigger(name) => self.edit_trigger(&name)?,
            Alias(name) => self.edit_alias(&name)?,
            Back => self.overlay = self.overlay.take().and_then(|o| o.back.map(|b| *b)),
            Menu(n) => self.menu(n),
            Quit => self.quit = true,
            Confirm(c) => self.overlay(
                "Confirm action?",
                vec![("Cancel".into(), Back), ("Confirm".into(), *c)],
            ),
            WorldEntry(id, character_id) => {
                if let Some(index) = self.sessions.iter().position(|session| {
                    matches!(
                        &session.target,
                        SessionTarget::World { world_id, character_id: existing }
                            if *world_id == id && *existing == character_id
                    )
                }) {
                    self.overlay = None;
                    self.switch(index);
                    return Ok(());
                }
                let profile = self.saved_profile(&id, character_id.as_deref())?;
                self.open(profile)?;
            }
            Switch(i) => {
                self.overlay = None;
                self.switch(i)
            }
            Recall(text) => {
                self.editor().set_text(text);
                self.overlay = None
            }
            Manual => self.local("help")?,
            Visibility(command) => {
                self.local(command)?;
                let items = self.menu_items("Appearance");
                if let Some(page) = &mut self.overlay {
                    page.items = items;
                }
            }
            Action(a) => {
                self.overlay = None;
                self.action(&a)?
            }
            ProfileWorld(label, cmd, id) => {
                let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                let world = worlds
                    .iter()
                    .find(|w| w.id == id)
                    .ok_or("World unavailable")?;
                if matches!(label, "Edit character" | "Delete character") {
                    let mut items: Items = world
                        .characters
                        .iter()
                        .map(|c| {
                            let duplicate = world
                                .characters
                                .iter()
                                .filter(|other| other.name.eq_ignore_ascii_case(&c.name))
                                .count()
                                > 1;
                            let name = if duplicate {
                                format!("{} · {} · {}", c.name, c.username, c.id)
                            } else {
                                c.name.clone()
                            };
                            (name, ProfileCharacter(label, cmd, id.clone(), c.id.clone()))
                        })
                        .collect();
                    if items.is_empty() {
                        items.push(("No characters saved".into(), Back));
                    }
                    self.overlay(&format!("{label} • {}", world.name), items);
                } else if label == "Add character" {
                    self.overlay(&format!("{label} • {}", world.name), vec![]);
                    self.overlay.as_mut().unwrap().fields =
                        Some(form::Form::for_character_add(cmd, world));
                } else {
                    self.profile_form(label, cmd, world, None)?;
                }
            }
            ProfileCharacter(label, cmd, world_id, character_id) => {
                let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                let world = worlds
                    .iter()
                    .find(|w| w.id == world_id)
                    .ok_or("World unavailable")?;
                let character = world
                    .characters
                    .iter()
                    .find(|c| c.id == character_id)
                    .ok_or("Character unavailable")?;
                self.profile_form(label, cmd, world, Some(character))?;
            }
            Form(label, cmd) => {
                if automation_command(cmd) {
                    let panes = self.rule_panes_mut()?;
                    if form::requires_rule(cmd) {
                        panes.reload_automation()?;
                    }
                    if form::requires_rule(cmd) && form::rule_targets(cmd, panes).is_empty() {
                        let kind = if cmd.starts_with("alias ") {
                            "aliases"
                        } else if cmd.starts_with("macro ") {
                            "macros"
                        } else {
                            "triggers"
                        };
                        return Err(format!(
                            "No {kind} at {} scope. Choose another scope or add a rule.",
                            panes.edit_scope()
                        ));
                    }
                }
                if matches!(
                    label,
                    "Edit world"
                        | "Delete world"
                        | "Add character"
                        | "Edit character"
                        | "Delete character"
                ) {
                    let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                    let mut items: Items = worlds
                        .iter()
                        .map(|world| {
                            let duplicate = worlds
                                .iter()
                                .filter(|other| other.name.eq_ignore_ascii_case(&world.name))
                                .count()
                                > 1;
                            let name = if duplicate {
                                format!(
                                    "{} · {}:{} · {}",
                                    world.name, world.host, world.port, world.id
                                )
                            } else {
                                world.name.clone()
                            };
                            (name, ProfileWorld(label, cmd, world.id.clone()))
                        })
                        .collect();
                    if items.is_empty() {
                        items.push(("No worlds saved".into(), Back));
                    }
                    self.overlay("Select world", items);
                    return Ok(());
                }
                if matches!(cmd, "world list" | "character list [world]") {
                    let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                    let mut items = Vec::new();
                    if cmd == "world list" {
                        for (name, world, character) in profiles::world_tree(&worlds) {
                            items.push((
                                name,
                                WorldEntry(world.into(), character.map(String::from)),
                            ));
                        }
                    } else {
                        for (world, name) in worlds.iter().zip(profiles::world_names(&worlds)) {
                            for character in profiles::character_names(world) {
                                items.push((format!("{name} / {character}"), Back));
                            }
                        }
                    }
                    if items.is_empty() {
                        let empty = if worlds.is_empty() {
                            "No worlds saved"
                        } else {
                            "No characters saved"
                        };
                        items.push((empty.into(), Back));
                    }
                    self.overlay(label, items);
                    return Ok(());
                }
                if !cmd.contains('<') {
                    let run = Run(cmd, cmd.into());
                    return self.choose(if destructive(label) {
                        Confirm(Box::new(run))
                    } else {
                        run
                    });
                }
                let mut fields = form::Form::for_app(cmd, self);
                if cmd.starts_with("world add ") {
                    fields.set_protocol_defaults(network::features(&self.store, "*")?);
                } else if cmd.starts_with("settings history ")
                    || cmd.starts_with("settings scrollback ")
                {
                    fields.load_settings(&self.store)?;
                }
                self.overlay(label, vec![]);
                self.overlay.as_mut().unwrap().fields = Some(fields);
            }
            SaveCharacter(command) => self.save_character_form(&command)?,
            Run(group, cmd) => {
                if group == "macro list" {
                    return self.show_macros(None);
                }
                let editing_macro = self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| o.title == "Edit macro");
                if group == "alias list" {
                    return self.show_aliases(None);
                }
                if group == "trigger list" {
                    return self.show_triggers(None);
                }
                let editing_alias = self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| o.title == "Edit alias");
                let editing_trigger = self
                    .overlay
                    .as_ref()
                    .is_some_and(|o| o.title == "Edit trigger");
                let msg = if let Some(address) = cmd.strip_prefix("quick ") {
                    self.quick(address.trim())?;
                    String::new()
                } else if let Some(args) = cmd.strip_prefix("input height ") {
                    self.set_input_height(args)?
                } else if let Some(args) = cmd.strip_prefix("output width ") {
                    self.set_output_width(args)?
                } else if let Some(args) = cmd.strip_prefix("input width ") {
                    self.set_input_width(args)?
                } else if let Some(args) = cmd.strip_prefix("protocols ") {
                    network::configure(&self.store, args)?
                } else if controls::MENU.iter().any(|&(_, t)| group == t) {
                    self.controls.command(&cmd)?
                } else if profiles::MENU.iter().any(|&(_, t)| group == t) {
                    let message = profiles::manage(&self.store, &cmd)?;
                    self.refresh_idle_settings()?;
                    message
                } else {
                    let msg = if automation_command(group) {
                        self.rule_panes_mut()?.command(&cmd)?
                    } else {
                        self.current()?.panes.command(&cmd)?
                    };
                    self.reload_other_automation();
                    msg
                };
                if editing_macro {
                    if let Some(page) = self.overlay.take() {
                        self.overlay = page.back.map(|p| *p);
                    }
                    let selected =
                        mushr::automation::parse_command(&cmd).map_err(|e| e.to_string())?;
                    self.show_macros(selected.get(3).map(String::as_str))?;
                    self.notice = msg;
                    return Ok(());
                }
                if editing_alias {
                    if let Some(page) = self.overlay.take() {
                        self.overlay = page.back.map(|p| *p);
                    }
                    let selected =
                        mushr::automation::parse_command(&cmd).map_err(|e| e.to_string())?;
                    self.show_aliases(selected.get(3).map(String::as_str))?;
                    self.notice = msg;
                    return Ok(());
                }
                if editing_trigger {
                    if let Some(page) = self.overlay.take() {
                        self.overlay = page.back.map(|p| *p);
                    }
                    let selected =
                        mushr::automation::parse_command(&cmd).map_err(|e| e.to_string())?;
                    self.show_triggers(selected.get(2).map(String::as_str))?;
                    self.notice = msg;
                    return Ok(());
                }
                if group == slash::QUICK
                    || cmd.starts_with("scroll ")
                    || cmd.starts_with("pane move ")
                {
                    self.overlay = None;
                } else {
                    self.finish_form();
                }
                let list_title = match group {
                    _ if group.starts_with("alias preview ") => Some("Alias preview"),
                    _ if group.starts_with("trigger preview ") => Some("Trigger preview"),
                    "world list" => Some("List worlds"),
                    "character list [world]" => Some("List characters"),
                    _ => None,
                };
                let report = group.starts_with("settings show ");
                if self.overlay.is_none()
                    && (list_title.is_some()
                        || report
                        || msg.contains('\n')
                        || msg.width() > self.size.0 as usize)
                {
                    self.show_info(
                        list_title.unwrap_or(if report { "Settings" } else { "Details" }),
                        msg,
                    );
                } else if list_title.is_some()
                    || msg.contains('\n')
                    || (report && msg.width() > self.size.0 as usize)
                {
                    let width = (self.size.0 as usize).saturating_sub(5).max(1);
                    let mut lines = vec![];
                    for text in msg.lines() {
                        let mut row = String::new();
                        for g in text.graphemes(true) {
                            if row.width() + g.width() > width {
                                lines.push((row, Choice::Back));
                                row = String::new()
                            }
                            row.push_str(g)
                        }
                        lines.push((row, Choice::Back))
                    }
                    if lines.is_empty() {
                        lines.push(("Empty result".into(), Choice::Back));
                    }
                    self.overlay(list_title.unwrap_or("Details"), lines);
                } else {
                    self.notice = msg
                }
            }
        }
        Ok(())
    }
    fn confirm_clear_scrollback(&mut self) -> Result<()> {
        self.overlay(
            "Clear all saved scrollback?",
            vec![
                ("Cancel".into(), Choice::Back),
                (
                    "Clear saved scrollback".into(),
                    Choice::ClearSavedScrollback,
                ),
            ],
        );
        self.overlay.as_mut().unwrap().warning = Some(CLEAR_SCROLLBACK_WARNING);
        Ok(())
    }

    fn save_scrollback_settings(
        &mut self,
        persist: Option<String>,
        limit: Option<usize>,
    ) -> Result<()> {
        // Only write changed scopes. A global edit must not create local
        // pane metadata.
        if limit.is_some() {
            self.current()?;
        }
        if let Some(value) = &persist {
            profiles::manage(&self.store, &format!("settings scrollback persist={value}"))?;
        }
        if let Some(lines) = limit {
            self.current()?
                .panes
                .command(&format!("pane limit {lines}"))
                .map_err(|error| {
                    if persist.is_some() {
                        format!("Persistence saved, but could not save the line limit: {error}")
                    } else {
                        error
                    }
                })?;
        }
        self.finish_form();
        self.notice = match (persist, limit) {
            (None, None) => "No changes",
            (None, Some(_)) => "Scrollback limit updated",
            (Some(_), None) => "Scrollback persistence updated for newly opened tabs",
            (Some(_), Some(_)) => "Limit updated. Persistence applies to newly opened tabs.",
        }
        .into();
        Ok(())
    }

    fn saved_profile(&self, id: &str, character_id: Option<&str>) -> Result<Profile> {
        let world = self
            .store
            .load_worlds()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|w| w.id == id)
            .ok_or("World unavailable")?;
        let character = character_id
            .map(|id| {
                world
                    .characters
                    .iter()
                    .find(|c| c.id == id)
                    .cloned()
                    .ok_or("Character unavailable")
            })
            .transpose()?;
        Ok(Profile { world, character })
    }

    fn profile_form(
        &mut self,
        label: &'static str,
        cmd: &'static str,
        world: &WorldProfile,
        character: Option<&mushr::config::CharacterProfile>,
    ) -> Result<()> {
        let target = character.map_or_else(
            || world.name.clone(),
            |c| format!("{} / {}", world.name, c.name),
        );
        let title = format!("{label} • {target}");
        if label.starts_with("Delete") {
            let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
            let command = match character {
                Some(c) => format!("character delete {} {}", quote(&world.id), quote(&c.id)),
                None => format!("world delete {}", quote(&world.id)),
            };
            let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
            let display = match character {
                Some(c)
                    if world
                        .characters
                        .iter()
                        .filter(|other| other.name.eq_ignore_ascii_case(&c.name))
                        .count()
                        > 1 =>
                {
                    format!("{target} · {} · {}", c.username, c.id)
                }
                None if worlds
                    .iter()
                    .filter(|other| other.name.eq_ignore_ascii_case(&world.name))
                    .count()
                    > 1 =>
                {
                    format!("{target} · {}:{} · {}", world.host, world.port, world.id)
                }
                _ => target.clone(),
            };
            self.overlay(
                &format!("Delete {display}?"),
                vec![
                    ("Cancel".into(), Choice::Back),
                    ("Confirm delete".into(), Choice::Run(cmd, command)),
                ],
            );
        } else {
            let protocols = if character.is_none() {
                network::features(&self.store, &world.id)?
            } else {
                (true, true)
            };
            self.overlay(&title, vec![]);
            self.overlay.as_mut().unwrap().fields =
                Some(form::Form::for_profile(cmd, world, character, protocols));
        }
        Ok(())
    }

    fn reconnect(&mut self) -> Result<()> {
        let index = self.active;
        let session = self.current()?;
        let target = session.target.clone();
        let profile = match &target {
            SessionTarget::World {
                world_id,
                character_id,
            } => self.saved_profile(world_id, character_id.as_deref())?,
            SessionTarget::Quick { .. } => session.profile.clone(),
        };
        self.open_target(profile, target, OpenMode::Connect)?;
        let replacement = self.sessions.pop().unwrap();
        let old = std::mem::replace(&mut self.sessions[index], replacement);
        let _ = old.tx.try_send(Command::Close);
        self.active = index;
        self.save_open_sessions()
    }
    fn switch(&mut self, index: usize) {
        if let Some(s) = self.sessions.get_mut(index) {
            self.active = index;
            s.unread = false;
            if let Err(e) = self.save_open_sessions() {
                self.notice = e;
            }
        }
    }
    fn action(&mut self, a: &str) -> Result<()> {
        let n = self.sessions.len();
        match a {
            "menu" => self.menu("Menu"),
            "worlds" => self.menu("Worlds"),
            "help" => self.menu("Keyboard shortcuts"),
            "quick" => self.choose(Choice::Form("Connect", slash::QUICK))?,
            "quit" | "interrupt" => self.overlay(
                "Quit mushr?",
                vec![
                    ("Cancel".into(), Choice::Back),
                    ("Confirm".into(), Choice::Quit),
                ],
            ),
            "history" => {
                let items = self
                    .current()?
                    .editor
                    .history()
                    .iter()
                    .rev()
                    .map(|s| (s.into(), Choice::Recall(s.into())))
                    .collect();
                self.overlay("Command history", items);
                self.overlay.as_mut().unwrap().command_split = true;
                self.overlay.as_mut().unwrap().history = true
            }
            "prev" if n > 0 => self.switch((self.active + n - 1) % n),
            "next" if n > 0 => self.switch((self.active + 1) % n),
            "close" if n > 0 => {
                let session = self.sessions.remove(self.active);
                let _ = session.tx.try_send(Command::Close);
                self.active = self.active.min(n.saturating_sub(2));
                self.save_open_sessions()?;
            }
            "disconnect" => {
                let s = self.current()?;
                let _ = s.tx.try_send(Command::Close);
                s.disconnected = true;
                self.save_open_sessions()?;
            }
            "reconnect" => self.reconnect()?,
            "hide" => {
                let s = self.current()?;
                s.hidden = !s.hidden;
                self.notice = if s.hidden {
                    "Hidden input"
                } else {
                    "Normal input"
                }
                .into()
            }
            "nextpane" => self.current()?.panes.next(),
            "copy-mode" => {
                if self.current().is_ok_and(|s| s.panes.start_copy()) {
                    self.notice.clear();
                }
            }
            "split" => self.current()?.panes.split_history(),
            "pageup" | "pagedown" => self.current()?.panes.page(a == "pageup"),
            "live" => self.current()?.panes.scroll(0),
            "up" | "down" => {
                let width = self.size.0.min(self.input_width) as usize;
                let multiline = self.input_rows() > 1;
                let hidden = self
                    .sessions
                    .get(self.active)
                    .is_some_and(Session::sensitive);
                let editor = self.editor();
                if !multiline || !move_input_row(editor, hidden, width, a == "up") {
                    edit(editor, Key::Action(a.into()));
                }
            }
            "enter" => self.submit_line()?,
            "Green" | "Cyan" | "Magenta" | "Blue" | "Toggle status" => {
                match a {
                    "Green" => self.theme = 32,
                    "Magenta" => self.theme = 35,
                    "Blue" => self.theme = 34,
                    "Cyan" => self.theme = 36,
                    _ => self.show_status = !self.show_status,
                }
                self.save_appearance()?
            }
            _ if a.starts_with("select") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    self.switch(i.saturating_sub(1))
                }
            }
            _ => edit(self.editor(), Key::Action(a.into())),
        }
        Ok(())
    }
    pub(super) fn key(&mut self, key: Key) -> Result<()> {
        if self.overlay.as_ref().is_some_and(|o| o.shortcuts.is_some()) {
            return self.shortcut_key(key);
        }
        if self.overlay.is_none()
            && let Key::Shortcut(token) = &key
            && let Some(session) = self.sessions.get_mut(self.active)
            && session.connected
            && !session.sensitive()
            && !session.panes.copying()
            && let Some(command) = session.panes.macro_command_for_key(token)
        {
            let expanded = session.panes.expand(&command)?;
            return session.send(&expanded);
        }
        let key = match key {
            Key::Shortcut(token) => match self.controls.binding(&token) {
                Some(action) => Key::Action(action.into()),
                None => return Ok(()),
            },
            other => other,
        };
        // Selection owns keyboard input until it is copied or cancelled.
        // Mouse events continue through the normal pane hit testing below.
        if self.overlay.is_none()
            && self
                .sessions
                .get(self.active)
                .is_some_and(|s| s.panes.copying())
            && !matches!(key, Key::Mouse(..))
        {
            let motion = match &key {
                Key::Text(c) => c.to_string(),
                Key::Action(a) => a.clone(),
                _ => String::new(),
            };
            if matches!(motion.as_str(), "esc" | "q") {
                self.current()?.panes.cancel_copy();
                self.notice.clear();
            } else if matches!(motion.as_str(), "y" | "enter") {
                if !self.current()?.panes.selecting() {
                    self.notice = "Press v or V to select text first".into();
                    return Ok(());
                }
                let selected = self.current()?.panes.take_copy();
                use mushr::clipboard::CopyResult;
                if selected.trim().is_empty() {
                    self.notice = "No text selected".into();
                    return Ok(());
                }
                self.notice = match mushr::clipboard::copy(&selected) {
                    Ok(CopyResult::Copied) => "Copied to clipboard".into(),
                    Ok(CopyResult::SentToTerminal) => "Sent clipboard request to terminal".into(),
                    Err(error) => format!("Copy failed: {error}"),
                };
            } else {
                self.notice.clear();
                self.current()?.panes.copy_motion(&motion);
            }
            return Ok(());
        }
        if self.overlay.is_none() && self.info_pane.is_some() && self.info_key(&key) {
            return Ok(());
        }
        // Escape closes menus immediately. In the command editor, two quick
        // presses clear the current draft while a single press leaves it intact.
        if self.overlay.is_none() && matches!(&key, Key::Action(a) if a == "esc") {
            self.editor().escape_pressed(std::time::Instant::now());
            return Ok(());
        }
        self.editor().reset_escape();
        let h = self.size.1 as usize;
        let split = self.command_split();
        let compact = split.is_none() && self.overlay.as_ref().is_some_and(|o| o.command_split);
        let count = if compact {
            self.output_size().1.saturating_sub(1).max(1) as usize
        } else {
            split
                .as_ref()
                .map_or(h.saturating_sub(5).max(1), |r| r.height as usize - 1)
        };
        let first = if compact && self.output_size().1 == 1 {
            1
        } else {
            split.as_ref().map_or(2, |r| r.y as usize + 2)
        };
        if self.input_divider_drag.is_some() {
            match key {
                Key::Mouse(_, y, b, release) => {
                    if release || b == 32 {
                        self.resize_input_from_mouse(y);
                    }
                    if release {
                        self.finish_input_divider_drag()?;
                    }
                    return Ok(());
                }
                _ => self.finish_input_divider_drag()?,
            }
        }
        if self.overlay.is_none()
            && self
                .sessions
                .get(self.active)
                .is_some_and(|s| s.panes.copy_dragging())
            && let Key::Mouse(x, y, b, r) = &key
            && (*r || matches!(*b, 32 | 64 | 65))
        {
            self.current()?.panes.mouse(*x, y.saturating_sub(1), *b, *r);
            return Ok(());
        }
        if self.overlay.is_none()
            && self.size.0 >= 12
            && h >= 6
            && let Key::Mouse(x, y, 0, false) = &key
            && *x < self.size.0 as usize
            && *y == h - self.input_rows() as usize - 1
        {
            self.input_divider_drag = Some(self.input_height);
            return Ok(());
        }
        if let Key::Action(a) = &key {
            if a == "interrupt" {
                let confirming_quit = self.overlay.as_ref().is_some_and(|o| {
                    o.items
                        .iter()
                        .any(|(_, choice)| matches!(choice, Choice::Quit))
                });
                if confirming_quit {
                    return self.choose(Choice::Quit);
                }
                return self.action("quit");
            }
            if a == "esc" {
                if self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.as_ref())
                    .is_some_and(|f| f.picking_trigger_action())
                {
                    return self.form_key(key, h);
                }
                return self.choose(Choice::Back);
            }
            if a == "history" && self.overlay.as_ref().is_some_and(|o| o.history) {
                self.overlay = None;
                return Ok(());
            }
            if matches!(a.as_str(), "help" | "worlds" | "menu" | "quick" | "quit") {
                self.overlay = None;
                return self.action(a);
            }
        }
        // A slash at the startup picker starts the offline editor immediately.
        if self.sessions.is_empty()
            && self
                .overlay
                .as_ref()
                .is_some_and(|o| o.title == "Worlds" && o.back.is_none())
            && (matches!(key, Key::Text('/'))
                || matches!(&key, Key::Paste(s) if s.starts_with('/')))
        {
            self.overlay = None;
            self.offline.clear();
        }
        if self.startup_picker()
            && let Key::Mouse(_, y, b, false) = &key
            && *y >= 3
            && *y < h.saturating_sub(3)
        {
            let o = self.overlay.as_ref().unwrap();
            let lines = dashboard_lines(o);
            let capacity = h.saturating_sub(6).max(1);
            let start = dashboard_start(o, &lines, capacity);
            match b {
                0 => {
                    if let Some((Some(index), _)) = lines.get(start + y - 3) {
                        let choice = o.items[*index].1.clone();
                        self.overlay.as_mut().unwrap().index = *index;
                        self.choose(choice)?;
                    }
                }
                64 | 65 => {
                    let n = o.items.len();
                    if n > 0 {
                        let index = if *b == 64 {
                            o.index.saturating_sub(1)
                        } else {
                            (o.index + 1).min(n - 1)
                        };
                        self.overlay.as_mut().unwrap().index = index;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if self.overlay.as_ref().is_some_and(|o| o.dashboard) && self.dashboard_key(&key)? {
            return Ok(());
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| o.backup_path.is_some())
        {
            if matches!(&key, Key::Action(a) if a == "enter") {
                let page = self.overlay.as_ref().unwrap();
                let path = page.edit.text().trim().to_owned();
                if path.is_empty() {
                    self.notice = "Enter a backup file path".into();
                    return Ok(());
                }
                if page.backup_path == Some(BackupAction::Import) {
                    self.overlay(
                        "Import configuration?",
                        vec![
                            ("Cancel".into(), Choice::Back),
                            ("Confirm import".into(), Choice::ImportBackup(path)),
                        ],
                    );
                    self.overlay.as_mut().unwrap().warning = Some(IMPORT_WARNING);
                } else {
                    if !self.warning_fits(EXPORT_WARNING, 2) {
                        self.notice = "Resize the terminal to read the full warning".into();
                        return Ok(());
                    }
                    self.export_backup(&path)?;
                    self.finish_form();
                }
            } else {
                let editor = &mut self.overlay.as_mut().unwrap().edit;
                if matches!(&key, Key::Action(a) if a == "tab") && editor.text().is_empty() {
                    editor.set_text(format!("~/{BACKUP_FILENAME}"));
                } else {
                    edit(editor, key);
                }
            }
            return Ok(());
        }
        if self.overlay.as_ref().is_some_and(|o| o.fields.is_some()) {
            return self.form_key(key, h);
        }
        if self.rule_list_key(&key)? {
            return Ok(());
        }
        if (matches!(&key, Key::Text('e')) || matches!(&key, Key::Action(a) if a == "delete"))
            && let Some(o) = &self.overlay
            && (!o.dashboard || !o.sidebar)
            && let Some((_, Choice::WorldEntry(id, character))) = o.items.get(o.index)
        {
            let profile = self.saved_profile(id, character.as_deref())?;
            let delete = matches!(&key, Key::Action(a) if a == "delete");
            let label = match (delete, character.is_some()) {
                (true, true) => "Delete character",
                (true, false) => "Delete world",
                (false, true) => "Edit character",
                (false, false) => "Edit world",
            };
            let &(label, cmd) = profiles::MENU
                .iter()
                .find(|(name, _)| *name == label)
                .ok_or("Editor unavailable")?;
            return self.profile_form(label, cmd, &profile.world, profile.character.as_ref());
        }
        if let Some(o) = &mut self.overlay {
            let n = o.filtered().len();
            let mut select = false;
            match &key {
                Key::Action(a) if a == "enter" => select = true,
                Key::Action(a)
                    if matches!(a.as_str(), "down" | "tab" | "up" | "pageup" | "pagedown")
                        && n > 0 =>
                {
                    o.index = match a.as_str() {
                        "up" => (o.index + n - 1) % n,
                        "pageup" => o.index.saturating_sub(count),
                        "pagedown" => (o.index + count).min(n - 1),
                        _ => (o.index + 1) % n,
                    }
                }
                Key::Mouse(x, y, b, false)
                    if n > 0
                        && split.as_ref().is_none_or(|r| {
                            (*x >= r.x as usize && *x < (r.x + r.width) as usize)
                                && (first..first + count).contains(y)
                        }) =>
                {
                    match b {
                        64 => o.index = o.index.saturating_sub(1),
                        65 => o.index = (o.index + 1).min(n - 1),
                        0 if *y >= first && *y < count + first => {
                            let i = if o.grouped() && !o.dashboard {
                                let lines = dashboard_lines(o);
                                lines
                                    .get(dashboard_start(o, &lines, count) + y - first)
                                    .and_then(|(index, _)| *index)
                            } else {
                                Some(o.offset(count) + y - first)
                            };
                            if let Some(i) = i
                                && i < n
                            {
                                o.index = i;
                                select = true
                            }
                        }
                        _ => {}
                    }
                }
                _ if o.form.is_some() || o.history => {
                    edit(&mut o.edit, key);
                    o.index = 0
                }
                _ => {}
            }
            if select {
                if let Some(template) = o.form {
                    let args = o.edit.text().to_owned();
                    self.run_form(template, &args)?;
                } else if let Some((_, c)) = o.filtered().get(o.index) {
                    let choice = c.clone();
                    self.choose(choice)?
                }
            }
            return Ok(());
        }
        if matches!(&key, Key::Action(a) if a == "tab")
            && !self
                .sessions
                .get(self.active)
                .is_some_and(Session::sensitive)
        {
            let line = self.editor().text().to_owned();
            let result = match slash::completion(&line) {
                slash::Completion::None => slash::argument_completion(self, &line),
                other => other,
            };
            match result {
                slash::Completion::Insert(completed) => self.editor().set_text(completed),
                slash::Completion::Search(query) => self.local(&format!("commands /{query}"))?,
                slash::Completion::Arguments(items) => {
                    self.overlay("Choose argument", items);
                    self.overlay.as_mut().unwrap().history = true;
                }
                slash::Completion::None => {}
            }
            return Ok(());
        }
        match key {
            Key::Action(a) => self.action(&a)?,
            Key::Mouse(x, y, b, r) => {
                if y == 0 && b == 0 && !r {
                    let mut end = 0;
                    for (i, s) in self.sessions.iter().enumerate() {
                        end += s.tab(i).width();
                        if x < end {
                            self.switch(i);
                            return Ok(());
                        }
                    }
                    self.menu("Menu")
                } else if (y > 0 && y <= self.output_size().1 as usize || r)
                    && let Ok(s) = self.current()
                {
                    s.panes.mouse(x, y.saturating_sub(1), b, r);
                    if b == 0 && !r {
                        self.notice.clear();
                    }
                }
            }
            k => edit(self.editor(), k),
        }
        Ok(())
    }
}
const CATEGORIES: [&str; 7] = [
    "Worlds",
    "Connections",
    "Panes",
    "Automation",
    "Settings",
    "Help",
    "Quit",
];

fn dashboard_wide(width: usize) -> bool {
    width >= 64
}

fn dashboard_category(o: &Overlay) -> usize {
    CATEGORIES
        .iter()
        .position(|&name| name == o.title)
        .unwrap_or(0)
}

fn automation_command(template: &str) -> bool {
    matches!(
        template.split_whitespace().next(),
        Some("scope" | "alias" | "trigger" | "macro")
    )
}

fn dashboard_group(category: &str, label: &str, choice: &Choice) -> &'static str {
    match category {
        "Worlds" => match choice {
            Choice::WorldEntry(..) => "Saved worlds",
            Choice::Form(_, _) | Choice::ProfileWorld(..) | Choice::ProfileCharacter(..) => {
                "Manage profiles"
            }
            _ => "Connect",
        },
        "Connections" => match choice {
            Choice::Switch(_) => "Sessions",
            _ => "Session actions",
        },
        "Panes" => {
            if label == "Next pane" || label == "Live and history" || label == "Input history" {
                "Navigate"
            } else {
                "Manage panes"
            }
        }
        "Automation" => match choice {
            Choice::Form(_, cmd) if cmd.starts_with("alias ") => "Aliases · outgoing commands",
            Choice::Form(_, cmd) if cmd.starts_with("macro ") => "Macros · keyboard commands",
            Choice::Form(_, cmd) if cmd.starts_with("trigger ") => "Triggers · incoming text",
            _ => "Rules",
        },
        "Settings" => {
            if matches!(choice, Choice::BackupPath(_) | Choice::FactoryReset) {
                "Advanced"
            } else if matches!(choice, Choice::Menu(_)) {
                "Interface"
            } else {
                "Configuration"
            }
        }
        "Appearance" => match choice {
            Choice::Visibility(_) => "Status bar",
            Choice::Form(..) => "Dimensions",
            _ => "Accent color",
        },
        "Help" => "Reference",
        _ => "Application",
    }
}

// Each row retains its item index so mouse selection follows the rendered list.
fn dashboard_lines(o: &Overlay) -> Vec<(Option<usize>, String)> {
    let mut lines = Vec::new();
    let mut group = "";
    for (i, (label, choice)) in o.items.iter().enumerate() {
        let next = dashboard_group(&o.title, label, choice);
        if next != group {
            lines.push((None, next.to_owned()));
            group = next;
        }
        lines.push((Some(i), label.clone()));
    }
    lines
}

fn dashboard_start(o: &Overlay, lines: &[(Option<usize>, String)], capacity: usize) -> usize {
    let selected = lines
        .iter()
        .position(|(i, _)| *i == Some(o.index))
        .unwrap_or(0);
    selected.saturating_add(1).saturating_sub(capacity.max(1))
}

fn padded(text: &str, width: usize) -> String {
    let mut result = clip(text, width);
    result.push_str(&" ".repeat(width.saturating_sub(result.width())));
    result
}

impl App {
    fn startup_picker(&self) -> bool {
        self.sessions.is_empty()
            && self
                .overlay
                .as_ref()
                .is_some_and(|o| o.title == "Worlds" && o.back.is_none() && !o.dashboard)
    }

    fn draw_startup(&self, o: &Overlay, rows: &mut [String], accent: &str) {
        let width = self.size.0 as usize;
        let height = rows.len();
        rows[1] = format!("{accent}{}\x1b[0m", clip("  mushr  /  Worlds", width));
        rows[2] = format!("{accent}{}\x1b[0m", "─".repeat(width));
        let capacity = height.saturating_sub(6).max(1);
        let lines = dashboard_lines(o);
        let start = dashboard_start(o, &lines, capacity);
        for (row, (index, label)) in lines.iter().skip(start).take(capacity).enumerate() {
            rows[row + 3] = match index {
                None => format!("{accent}{}\x1b[0m", clip(&format!("  {label}"), width)),
                Some(index) => {
                    let selected = *index == o.index;
                    let text = padded(
                        &format!(" {} {label}", if selected { "›" } else { " " }),
                        width,
                    );
                    if selected {
                        format!("\x1b[7m{text}\x1b[0m")
                    } else {
                        text
                    }
                }
            };
        }
        rows[height - 1] = clip(
            "  ↑ ↓  Navigate    Enter  Connect    e  Edit    Del  Delete",
            width,
        );
    }

    fn dashboard_switch(&mut self, index: usize) {
        let current = self.overlay.take().unwrap();
        if dashboard_category(&current) == index {
            self.overlay = Some(current);
            return;
        }
        let back = current.back;
        self.menu(CATEGORIES[index]);
        let next = self.overlay.as_mut().unwrap();
        next.back = back;
        next.dashboard = true;
        next.sidebar = true;
    }

    fn dashboard_key(&mut self, key: &Key) -> Result<bool> {
        let o = self.overlay.as_ref().unwrap();
        let sidebar = o.sidebar;
        let category = dashboard_category(o);
        let width = self.size.0 as usize;
        let height = self.size.1 as usize;
        match key {
            Key::Action(a) if a == "tab" => {
                self.overlay.as_mut().unwrap().sidebar = !sidebar;
            }
            Key::Action(a) if a == "left" || a == "right" => {
                self.overlay.as_mut().unwrap().sidebar = a == "left";
            }
            Key::Action(a)
                if sidebar && matches!(a.as_str(), "up" | "down" | "pageup" | "pagedown") =>
            {
                let index = if a == "up" || a == "pageup" {
                    (category + CATEGORIES.len() - 1) % CATEGORIES.len()
                } else {
                    (category + 1) % CATEGORIES.len()
                };
                self.dashboard_switch(index);
            }
            Key::Action(a) if sidebar && a == "enter" => {
                self.overlay.as_mut().unwrap().sidebar = false;
            }
            Key::Mouse(x, y, b, false) if *y >= 3 && *y < height.saturating_sub(3) => {
                let capacity = height.saturating_sub(6).max(1);
                let side_click = if dashboard_wide(width) {
                    *x < 27
                } else {
                    sidebar
                };
                if side_click {
                    let start = category.saturating_add(1).saturating_sub(capacity);
                    match b {
                        0 => {
                            let index = start + y - 3;
                            if index < CATEGORIES.len() {
                                self.dashboard_switch(index);
                                self.overlay.as_mut().unwrap().sidebar = true;
                            }
                        }
                        64 | 65 => {
                            let index = if *b == 64 {
                                category.saturating_sub(1)
                            } else {
                                (category + 1).min(CATEGORIES.len() - 1)
                            };
                            self.dashboard_switch(index);
                        }
                        _ => {}
                    }
                } else {
                    let lines = dashboard_lines(o);
                    let start = dashboard_start(o, &lines, capacity);
                    match b {
                        0 => {
                            if let Some((Some(index), _)) = lines.get(start + y - 3) {
                                let choice = o.items[*index].1.clone();
                                self.overlay.as_mut().unwrap().sidebar = false;
                                self.overlay.as_mut().unwrap().index = *index;
                                self.choose(choice)?;
                            }
                        }
                        64 | 65 => {
                            let n = o.items.len();
                            if n > 0 {
                                let i = if *b == 64 {
                                    o.index.saturating_sub(1)
                                } else {
                                    (o.index + 1).min(n - 1)
                                };
                                let o = self.overlay.as_mut().unwrap();
                                o.index = i;
                                o.sidebar = false;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Key::Mouse(..) => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn draw_dashboard(&self, o: &Overlay, rows: &mut [String], accent: &str) {
        let width = self.size.0 as usize;
        let height = rows.len();
        let wide = dashboard_wide(width);
        let category = dashboard_category(o);
        rows[1] = format!(
            "{accent}{}\x1b[0m",
            padded("  mushr  /  Control center", width)
        );
        rows[2] = format!("{accent}{}\x1b[0m", "─".repeat(width));
        let capacity = height.saturating_sub(6).max(1);
        let side_width = if wide { 27 } else { width };
        if wide || o.sidebar {
            let start = category.saturating_add(1).saturating_sub(capacity);
            for row in 0..capacity {
                let y = row + 3;
                let index = start + row;
                let text = if let Some(name) = CATEGORIES.get(index) {
                    let mark = if index == category { "›" } else { " " };
                    let unread = if *name == "Connections" && self.sessions.iter().any(|s| s.unread)
                    {
                        " ●"
                    } else {
                        ""
                    };
                    padded(&format!(" {mark} {name}{unread}"), side_width)
                } else {
                    " ".repeat(side_width)
                };
                let text = if index == category {
                    if o.sidebar {
                        format!("\x1b[7m{text}\x1b[0m")
                    } else {
                        format!("{accent}{text}\x1b[0m")
                    }
                } else {
                    text
                };
                rows[y] = text;
            }
        }
        if wide || !o.sidebar {
            let action_width = if wide { width - side_width - 1 } else { width };
            let lines = dashboard_lines(o);
            let start = dashboard_start(o, &lines, capacity);
            for row in 0..capacity {
                let y = row + 3;
                let content = match lines.get(start + row) {
                    Some((None, label)) => format!(
                        "{accent}{}\x1b[0m",
                        padded(&format!("  {label}"), action_width)
                    ),
                    Some((Some(index), label)) => {
                        let selected = *index == o.index;
                        let text = padded(
                            &format!(" {} {label}", if selected { "›" } else { " " }),
                            action_width,
                        );
                        if selected && !o.sidebar {
                            format!("\x1b[7m{text}\x1b[0m")
                        } else {
                            text
                        }
                    }
                    None => " ".repeat(action_width),
                };
                if wide {
                    rows[y].push_str(&format!("{accent}│\x1b[0m{content}"));
                } else {
                    rows[y] = content;
                }
            }
        }
        rows[height - 1] = clip(
            if o.sidebar {
                "  ↑ ↓  Category    Tab / →  Actions    Esc  Back"
            } else if matches!(o.items.get(o.index), Some((_, Choice::WorldEntry(..)))) {
                "  Enter  Connect / Switch    e  Edit    Del  Delete    Esc  Back"
            } else {
                "  ↑ ↓  Navigate    Enter  Select    Tab / ←  Categories    Esc  Back"
            },
            width,
        );
    }
}
fn destructive(s: &str) -> bool {
    ["delete", "remove", "reset", "clear"]
        .iter()
        .any(|a| s.to_lowercase().contains(a))
}
impl Session {
    fn typed_words(&self) -> usize {
        let draft = self.editor.text();
        if self.sensitive()
            || (draft.starts_with('/') && !draft.starts_with("//"))
            || self.player.redact(draft) != draft
        {
            return 0;
        }
        draft.split_whitespace().count()
    }

    fn label(&self) -> String {
        let mut s = self.profile.world.name.clone();
        if let Some(c) = &self.profile.character {
            s = format!("{}@{s}", c.name)
        }
        clean(&s)
    }
    fn tab(&self, i: usize) -> String {
        format!(
            " {} {}{} ",
            i + 1,
            self.label(),
            if self.unread { " ●" } else { "" }
        )
    }
}

impl App {
    fn command_split(&self) -> Option<mushr::layout::Rect> {
        if !self.overlay.as_ref()?.command_split {
            return None;
        }
        self.sessions
            .get(self.active)?
            .panes
            .command_history_rect(self.size.0 as usize, self.output_size().1 as usize)
    }

    pub(super) fn counter_times(&self) -> Option<(u64, u64)> {
        let s = self.sessions.get(self.active)?;
        if !self.show_status || !s.connected || self.overlay.is_some() || s.panes.copying() {
            return None;
        }
        let now = Instant::now();
        Some((
            if self.show_online {
                now.duration_since(s.connected_at).as_secs()
            } else {
                0
            },
            if self.show_idle {
                now.duration_since(s.last_submit).as_secs()
            } else {
                0
            },
        ))
    }

    fn status_separator(&self, status: &str, width: usize) -> String {
        let Some((online, idle)) = self.counter_times() else {
            return input_separator(status, width);
        };
        let mut counters = Vec::new();
        if self.show_online {
            counters.push(format!("Online {}", elapsed_label(online)));
        }
        if self.show_idle {
            counters.push(format!("Idle {}", elapsed_label(idle)));
        }
        if self.show_typed {
            counters.push(format!(
                "Typed {}",
                self.sessions[self.active].typed_words()
            ));
        }
        // Keep notices readable and omit whole counters on narrow screens.
        let left = if self.notice.is_empty() {
            status.trim().width().min(28)
        } else {
            status.trim().width()
        };
        while !counters.is_empty() {
            let right = format!(" {} ─", counters.join(" │ "));
            if left + 4 + right.width() <= width {
                return input_separator(status, width - right.width()) + &right;
            }
            counters.pop();
        }
        input_separator(status, width)
    }

    pub(super) fn frame(&self) -> (Vec<String>, Option<(usize, usize)>) {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        if w < 12 || h < 6 {
            return (vec![clip("Resize terminal", w); h], None);
        }
        let mut rows = vec![String::new(); h];
        let mut cursor = None;
        let accent = format!("\x1b[1;{}m", self.theme);
        let mut left = w;
        for (i, s) in self.sessions.iter().enumerate() {
            let t = clip(&s.tab(i), left);
            left -= t.width();
            if i == self.active {
                rows[0].push_str(&format!("{accent}\x1b[7m{t}\x1b[0m"))
            } else {
                rows[0].push_str(&t)
            }
        }
        let shortcut = |action: &str| {
            self.controls
                .key_for_action(action)
                .map(shortcuts::display_key)
                .unwrap_or_else(|| format!("/{action}"))
        };
        let menu_key = shortcut("menu");
        let hints = || {
            let help = self.controls.key_for_action("help").map_or_else(
                || "/help  Manual".to_owned(),
                |key| format!("{}  Shortcuts", shortcuts::display_key(key)),
            );
            format!("{help}     {menu_key}  Menu")
        };
        rows[0].push_str(&format!(
            "{}{}\x1b[0m",
            accent,
            clip(&format!(" mushr  •  {menu_key} Menu "), left)
        ));
        let draw_output = |rows: &mut [String],
                           s: &Session,
                           output_rows: usize,
                           commands: Option<(&str, &[&str], usize)>| {
            let partial = s.parser.partial();
            let raw = plain(partial);
            let visible = if s.redact(&raw) == raw { partial } else { &[] };

            for (i, line) in s
                .panes
                .render_with_commands(
                    w,
                    output_rows,
                    visible,
                    self.output_width as usize,
                    commands,
                )
                .into_iter()
                .take(output_rows)
                .enumerate()
            {
                rows[i + 1] = line
            }
        };
        let draw_input = |rows: &mut [String], s: &Session| {
            let (lines, col, row) = input_rows(
                &s.editor,
                if s.sensitive() { "Hidden › " } else { "› " },
                s.sensitive() || slash::password(s.editor.text()),
                w.min(self.input_width as usize),
                self.input_rows() as usize,
            );
            let start = h - self.input_rows() as usize;
            for (i, line) in lines.into_iter().enumerate() {
                rows[start + i] = line;
            }
            (col, start + row)
        };
        let mut status = String::new();
        let history = self
            .overlay
            .as_ref()
            .filter(|o| o.command_split && self.sessions.get(self.active).is_some());
        let fullscreen = self.overlay.is_some() && history.is_none();
        if let Some(o) = self.overlay.as_ref().filter(|_| fullscreen) {
            if let Some(mode) = &o.shortcuts {
                status = self.draw_shortcuts(o, mode, &mut rows, &accent);
            } else if self.startup_picker() {
                self.draw_startup(o, &mut rows, &accent);
                status = format!("/commands  Search commands     {}", hints());
            } else if let Some(operation) = o.backup_path {
                // The prompt owns its feedback row, separate from the path editor.
                let cursor = draw_backup_prompt(&mut rows, w, o, operation, &accent, &self.notice);
                return (rows, Some(cursor));
            } else if let Some(form) = &o.fields {
                let title = match o.rule_target() {
                    Some(target) => format!("  {} · {}", o.title, target.label),
                    None => format!("  {}", o.title),
                };
                rows[1] = format!("{accent}{}\x1b[0m", clip(&title, w));
                cursor = form.draw(&mut rows, w, &accent);
                status = form.hint(&self.controls);
            } else if o.dashboard {
                self.draw_dashboard(o, &mut rows, &accent);
                status = if o.title == "Automation" {
                    " Choose an action, then select a world, character or global rules".into()
                } else {
                    format!(" {}  ·  {} actions", o.title, o.items.len())
                };
            } else {
                rows[1] = format!("{accent}{}\x1b[0m", clip(&format!("  {}", o.title), w));
                let n = h - 5;
                if o.grouped() {
                    let lines = dashboard_lines(o);
                    let start = dashboard_start(o, &lines, n);
                    for (row, (index, label)) in lines.iter().skip(start).take(n).enumerate() {
                        let text = match index {
                            None => format!("{accent}{}\x1b[0m", clip(&format!("  {label}"), w)),
                            Some(i) if *i == o.index => {
                                format!("\x1b[7m{}\x1b[0m", clip(&format!(" › {label}"), w))
                            }
                            Some(_) => clip(&format!("   {label}"), w),
                        };
                        rows[row + 2] = text;
                    }
                } else {
                    let start = o.offset(n);
                    for (i, (label, _)) in o.filtered().iter().enumerate().skip(start).take(n) {
                        let selected = i == o.index;
                        let text = clip(
                            &format!(" {} {}", if selected { "›" } else { " " }, label),
                            w,
                        );
                        rows[i - start + 2] = if selected {
                            format!("\x1b[7m{text}\x1b[0m")
                        } else {
                            text
                        };
                    }
                }
                if let Some(cmd) = o.form {
                    let mut y = 2;
                    for word in cmd[cmd.find('<').unwrap_or(0)..].split_whitespace() {
                        if rows[y].width() + word.width() + 1 > w {
                            y += 1;
                            if y >= h - 3 {
                                break;
                            }
                        }
                        rows[y].push(' ');
                        rows[y].push_str(&clip(word, w - 1))
                    }
                    let hint = match cmd.split_once('<').unwrap().0.trim() {
                        "world add" => "\"My World\" example.org 4201 tls",
                        "world edit" => {
                            "home login=prompts username-prompt=Name password-prompt=Password"
                        }
                        "character add" => "home Alice Alice auto=true",
                        "quick" => "example.org:4201",
                        "trigger add" => "pages regex \"pages you:\" move:Pages bell",
                        "alias add" => "at attack $*",
                        "pane split" => "v Pages",
                        "bind" => "f12 history",
                        "protocols" => "* on on",
                        _ => "",
                    };
                    if !hint.is_empty() && y + 2 < h - 2 {
                        rows[y + 2] = clip(&format!(" Example   {hint}"), w)
                    }
                    status = if o.mask() {
                        "Password stored as plaintext • Enter to save".into()
                    } else {
                        "Quote values containing spaces • Enter to apply".into()
                    };
                } else {
                    status = if o.title == "Worlds" && self.sessions.is_empty() && o.back.is_none()
                    {
                        format!("/commands  Search commands     {}", hints())
                    } else if let Some((_, Choice::RuleTarget(label, _, _, action))) =
                        o.items.get(o.index)
                    {
                        match action.as_ref() {
                            TargetAction::Transfer { moving, .. } => format!(" {} to {label}", if *moving { "Move" } else { "Copy" }),
                            TargetAction::Open(Choice::Form(title, _)) => format!(" Enter · {title} · {label}"),
                            TargetAction::Open(_) => "Choose a world for all its characters, or a character for individual rules".into(),
                        }
                    } else if matches!(o.items.get(o.index), Some((_, Choice::WorldEntry(..)))) {
                        "Enter Connect / Switch · e Edit · Del Delete".into()
                    } else if o.menu_name == Some("Appearance")
                        && matches!(o.items.get(o.index), Some((_, Choice::Form(..))))
                    {
                        "Enter Edit value".into()
                    } else if o.history {
                        "Type to filter • Enter restores a command".into()
                    } else {
                        format!("{}  Next item     {}", shortcut("tab"), hints())
                    }
                }
                if o.history || o.form.is_some() {
                    let (line, col) = input_row(
                        &o.edit,
                        if o.history { "Find  " } else { "› " },
                        o.mask(),
                        w,
                    );
                    rows[h - 1] = line;
                    cursor = Some((col, h - 1))
                } else {
                    if let Some(warning) = o.warning {
                        draw_warning(&mut rows, w, o.items.len() + 3, warning);
                    }
                    let hint = if matches!(
                        o.items.get(o.index),
                        Some((_, Choice::Alias(_) | Choice::Macro(_)))
                    ) {
                        " Enter Edit · c Copy · m Move · Del Delete · d Disable · e Enable"
                    } else if matches!(o.items.get(o.index), Some((_, Choice::Trigger(_)))) {
                        " Enter Edit · c Copy · m Move · Del Delete · d/e Off/On · Shift ↑↓ Priority"
                    } else if matches!(o.items.get(o.index), Some((_, Choice::RuleTarget(_, _, _, action))) if matches!(action.as_ref(), TargetAction::Transfer { .. }))
                    {
                        " ↑ ↓ Navigate · Enter Confirm destination · Esc Cancel"
                    } else if matches!(o.items.get(o.index), Some((_, Choice::WorldEntry(..)))) {
                        "  Enter  Connect / Switch    e  Edit    Del  Delete    Esc  Back"
                    } else {
                        "  ↑ ↓  Navigate     Enter  Select     Esc  Back"
                    };
                    rows[h - 1] = clip(hint, w)
                }
            }
        } else if let Some(s) = self.sessions.get(self.active) {
            let input_cursor = draw_input(&mut rows, s);
            if let Some(o) = history {
                let height = self.output_size().1 as usize;
                let split = self.command_split();
                let n = split
                    .as_ref()
                    .map_or(height, |r| r.height as usize)
                    .saturating_sub(1)
                    .max(1);
                let start = o.offset(n);
                let items: Vec<_> = o
                    .filtered()
                    .into_iter()
                    .skip(start)
                    .take(n)
                    .map(|(label, _)| label.as_str())
                    .collect();
                let (x, y, width) = split.as_ref().map_or((0, usize::from(height > 1), w), |r| {
                    (r.x as usize, r.y as usize + 1, r.width as usize)
                });
                let prefix = if width >= 32 {
                    " Command history  ·  Find  "
                } else if width >= 14 {
                    " History  › "
                } else if width >= 6 {
                    "Find "
                } else {
                    ""
                };
                let (title, col) = input_row(&o.edit, prefix, false, width);
                cursor = Some((x + col, y));
                if split.is_some() {
                    draw_output(
                        &mut rows,
                        s,
                        height,
                        Some((&title, &items, o.index - start)),
                    );
                } else {
                    // On short terminals use only the output area for history.
                    rows[y] = format!("{accent}{title}\x1b[0m");
                    let first = if height == 1 { 1 } else { 2 };
                    for (i, item) in items.iter().enumerate() {
                        let mark = if i + start == o.index { "›" } else { " " };
                        rows[first + i] = clip(&format!(" {mark} {item}"), w);
                    }
                }
            } else {
                draw_output(&mut rows, s, self.output_size().1 as usize, None);
                cursor = Some(input_cursor);
            }
            if self.show_status {
                status = format!(
                    " {}  │  {}  │  {}  {}  {}",
                    s.info,
                    s.label(),
                    if s.connected && s.player.has_logger() {
                        "Log on"
                    } else {
                        "Log off"
                    },
                    s.vitals,
                    s.room
                );
                if let Some(error) = s.player.last_error() {
                    status = format!("Log error • {error}")
                }
            }
        } else {
            let start = h - self.input_rows() as usize;
            rows[1] = clip(
                " Type /commands for local commands or press F3 to connect.",
                w,
            );
            let (lines, col, row) = input_rows(
                &self.offline,
                "› ",
                slash::password(self.offline.text()),
                w.min(self.input_width as usize),
                self.input_rows() as usize,
            );
            for (i, line) in lines.into_iter().enumerate() {
                rows[start + i] = line;
            }
            cursor = Some((col, start + row))
        }
        if !fullscreen && let Some(info) = &self.info_pane {
            let start = 1 + self.output_size().1 as usize;
            info.draw(
                &mut rows[start..start + self.info_height() as usize],
                w,
                &accent,
            );
        }
        if let Some(o) = self.overlay.as_ref()
            && o.rules.is_none()
            && o.fields.is_none()
            && let Some(target) = o.rule_target()
        {
            status = if o.title == "Automation" {
                format!(" Editing rules for {}", target.label)
            } else {
                format!(" {} · {}", target.label, status.trim())
            };
        }
        if !self.notice.is_empty() {
            status = self.notice.clone()
        }
        if self.overlay.is_none()
            && self
                .sessions
                .get(self.active)
                .is_some_and(|s| s.panes.copying())
        {
            cursor = None;
            status = if !self.notice.is_empty() {
                format!(" COPY  {} • Esc cancel ", self.notice)
            } else if self.sessions[self.active].panes.selecting() {
                " COPY  hjkl move • PgUp/PgDn scroll • y/Enter copy • Esc cancel ".into()
            } else {
                " COPY  hjkl move • PgUp/PgDn scroll • v/V select • Esc cancel ".into()
            };
        }
        let status_row = if fullscreen {
            h - 2
        } else {
            h - self.input_rows() as usize - 1
        };
        rows[status_row] = if fullscreen {
            format!("{accent}{}\x1b[0m", clip(&status, w))
        } else {
            format!("{accent}{}\x1b[0m", self.status_separator(&status, w))
        };
        (rows, cursor)
    }
}

fn elapsed_label(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 {
        format!("{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
    }
}

/// Use the status row as the divider so notices remain visible above the input.
fn input_separator(status: &str, width: usize) -> String {
    let status = status.trim();
    if status.is_empty() || width < 5 {
        return "─".repeat(width);
    }
    let label = clip(status, width - 4);
    let remaining = width - 3 - label.width();
    format!("─ {label} {}", "─".repeat(remaining))
}
impl App {
    fn resize_input_from_mouse(&mut self, y: usize) {
        let max_height = self.size.1.saturating_sub(3).clamp(1, 20);
        let height = (self.size.1 as usize)
            .saturating_sub(y.saturating_add(1))
            .clamp(1, max_height as usize) as u16;
        if height != self.input_rows() {
            self.input_height = height;
            self.resize_sessions();
        }
    }

    fn finish_input_divider_drag(&mut self) -> Result<()> {
        if let Some(original) = self.input_divider_drag.take()
            && original != self.input_height
        {
            self.save_appearance()?;
        }
        Ok(())
    }

    fn parse_width(value: &str) -> Result<u16> {
        value
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|n| *n >= 2)
            .ok_or_else(|| "Width must be between 2 and 65535 columns".into())
    }

    fn set_input_width(&mut self, value: &str) -> Result<String> {
        self.input_width = Self::parse_width(value)?;
        self.save_appearance()?;
        Ok(format!("Input width set to {} columns", self.input_width))
    }

    fn set_output_width(&mut self, value: &str) -> Result<String> {
        let width = Self::parse_width(value)?;
        self.output_width = width;
        self.save_appearance()?;
        Ok(format!("Main output width set to {width} columns"))
    }

    fn set_input_height(&mut self, value: &str) -> Result<String> {
        let height = value
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|n| (1..=20).contains(n))
            .ok_or("Input height must be between 1 and 20 rows")?;
        self.input_height = height;
        self.resize_sessions();
        self.save_appearance()?;
        Ok(format!("Input height set to {height} rows"))
    }
}

// Use the full layout so scrolling the viewport never triggers history.
fn move_input_row(editor: &mut InputBuffer, hidden: bool, width: usize, up: bool) -> bool {
    let prefix = input_prefix(if hidden { "Hidden › " } else { "› " }, width);
    let mask = hidden || slash::password(editor.text());
    let (lines, col, row) = input_rows(editor, prefix, mask, width, usize::MAX);
    let Some(target) = row
        .checked_add_signed(if up { -1 } else { 1 })
        .filter(|&i| i < lines.len())
    else {
        return false;
    };
    let mut index = 0;
    for (i, line) in lines.iter().enumerate() {
        let (text, mut x) = if i == 0 {
            (&line[prefix.len()..], prefix.width())
        } else {
            (line.as_str(), 0)
        };
        if i == target {
            // The boundary after a wrapped row belongs to the next row.
            let mut cells = text.graphemes(true).peekable();
            while let Some(cell) = cells.next() {
                x += cell.width();
                if x > col || (cells.peek().is_none() && i + 1 < lines.len()) {
                    break;
                }
                index += 1;
            }
            editor.set_cursor_grapheme(index);
            return true;
        }
        index += text.graphemes(true).count();
    }
    false
}

fn input_prefix(prefix: &str, w: usize) -> &str {
    if prefix.width() < w {
        prefix
    } else if w > 2 {
        "› "
    } else {
        ""
    }
}

/// Wrap input by terminal columns and keep the cursor within the visible rows.
fn input_rows(
    editor: &InputBuffer,
    prefix: &str,
    mask: bool,
    w: usize,
    height: usize,
) -> (Vec<String>, usize, usize) {
    // Leave space for the cursor even when the hidden-input label is too wide.
    let prefix = input_prefix(prefix, w);
    if height <= 1 {
        let (line, col) = input_row(editor, prefix, mask, w);
        return (vec![line], col, 0);
    }
    let mut lines = vec![prefix.to_owned()];
    let mut col = prefix.width();
    let mut cursor = (col, 0);
    let mut word_start = true;
    for (index, grapheme) in editor.text().grapheme_indices(true) {
        let g = if mask { "*" } else { grapheme };
        let width = g.width();
        // Masked input must not reveal word boundaries.
        let space = g.chars().all(char::is_whitespace);
        let move_word = !mask
            && word_start
            && !space
            && col > 0
            && editor.text()[index..]
                .split_whitespace()
                .next()
                .is_some_and(|word| {
                    let len = word.width();
                    len <= w && len > w - col
                });
        word_start = space;
        if move_word || col + width > w || col == w {
            lines.push(String::new());
            col = 0;
        }
        if index == editor.cursor_byte() {
            cursor = (col, lines.len() - 1);
        }
        lines.last_mut().unwrap().push_str(g);
        col += width;
    }
    if editor.cursor_byte() == editor.text().len() {
        if col >= w {
            lines.push(String::new());
            col = 0;
        }
        cursor = (col, lines.len() - 1);
    }
    // A cursor at the right edge belongs on the following row.
    let start = cursor.1.saturating_add(1).saturating_sub(height);
    let visible = lines.into_iter().skip(start).take(height).collect();
    (visible, cursor.0.min(w.saturating_sub(1)), cursor.1 - start)
}
fn draw_backup_prompt(
    rows: &mut [String],
    width: usize,
    page: &Overlay,
    operation: BackupAction,
    accent: &str,
    notice: &str,
) -> (usize, usize) {
    let w = width.saturating_sub(2).min(60);
    let x = (width - w) / 2;
    let indent = " ".repeat(x);
    let warning = match operation {
        BackupAction::Import => "Only import backups from a trusted source.",
        BackupAction::Export => EXPORT_WARNING,
    };
    let mut warnings = wrapped_notice(warning, w);
    // Keep the header, title, editor and feedback visible even at minimum size.
    let available = rows.len() - 1;
    if warnings.len() + 3 > available {
        warnings = vec![clip("Resize to read warning", w)];
    }
    let expanded = warnings.len() + 7 <= available;
    let show_hint = expanded && warnings.len() + 8 <= available;
    let height = warnings.len() + if expanded { 7 } else { 3 } + usize::from(show_hint);
    let mut y = 1 + (available - height) / 2;
    rows[y] = format!("{indent}{accent}{}\x1b[0m", clip(&page.title, w));
    y += 1;
    if expanded {
        rows[y] = format!("{indent}{accent}{}\x1b[0m", "─".repeat(w));
        y += 2;
    }
    for line in warnings {
        rows[y] = format!("{indent}{line}");
        y += 1;
    }
    if show_hint {
        let hint = match operation {
            BackupAction::Export => "Enter a folder or file. We add .json if no extension is set.",
            BackupAction::Import => "Enter the file path, including any extension.",
        };
        rows[y] = format!("{indent}{}", clip(hint, w));
        y += 1;
    }
    y += usize::from(expanded);
    let (line, col) = input_row(&page.edit, "Path › ", false, w);
    rows[y] = format!("{indent}{line}");
    if expanded {
        let path = page.edit.text().trim();
        if path.is_empty() {
            rows[y + 1] = format!(
                "{indent}{}",
                clip(&format!("Tab to use ~/{BACKUP_FILENAME}"), w)
            );
        } else if operation == BackupAction::Export
            && let Ok(dest) = export_path(path)
        {
            // Keep the filename and extension visible even for deep directories.
            let name = clean(&dest.to_string_lossy());
            let prefix = "Save as  ";
            let limit = w - prefix.width();
            let preview = if name.width() > limit {
                let mut used = 1;
                let tail: Vec<_> = name
                    .graphemes(true)
                    .rev()
                    .take_while(|g| {
                        used += g.width();
                        used <= limit
                    })
                    .collect();
                format!("…{}", tail.into_iter().rev().collect::<String>())
            } else {
                name
            };
            rows[y + 1] = format!("{indent}{prefix}{preview}");
        }
    }
    let feedback = if notice.is_empty() {
        match operation {
            BackupAction::Export => "Enter to export · Esc to cancel",
            BackupAction::Import => "Enter to continue · Esc to cancel",
        }
    } else {
        notice
    };
    rows[y + 1 + usize::from(expanded)] = format!("{indent}{accent}{}\x1b[0m", clip(feedback, w));
    (x + col, y)
}

fn input_row(editor: &InputBuffer, prefix: &str, mask: bool, w: usize) -> (String, usize) {
    let mut before = Vec::new();
    let mut used = prefix.width();
    let left = &editor.text()[..editor.cursor_byte()];
    for g in left.graphemes(true).rev() {
        let g = if mask { "*" } else { g };
        if used + g.width() >= w {
            break;
        }
        used += g.width();
        before.push(g)
    }
    let tail = &editor.text()[editor.cursor_byte()..];
    let suffix = if mask {
        "*".repeat(tail.graphemes(true).take(w - used).count())
    } else {
        clip(tail, w - used)
    };
    before.reverse();
    let before = before.concat();
    (format!("{prefix}{before}{suffix}"), used)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::config::ConfigPaths;
    pub(super) fn action(a: &str) -> Key {
        Key::Action(a.to_owned())
    }
    pub(super) fn test_app() -> (App, Receiver<Event>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "mushr-app-{}-{:?}-{}",
            std::process::id(),
            std::thread::current().id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        store.ensure_directories().unwrap();
        let (tx, rx) = mpsc::sync_channel(128);
        let app = App {
            offline: InputBuffer::new(),
            recent: mushr::input::CommandHistory::new(100),
            controls: Controls::new(&store).unwrap(),
            store,
            sessions: vec![],
            active: 0,
            terminal_focused: true,
            unread_deadline: None,
            next_id: 0,
            tx,
            overlay: None,
            info_pane: None,
            notice: String::new(),
            quit: false,
            size: (90, 25),
            theme: 36,
            show_status: true,
            show_online: true,
            show_idle: true,
            show_typed: true,
            input_height: 1,
            output_width: 80,
            input_width: 80,
            input_divider_drag: None,
        };
        (app, rx, root)
    }
    fn submit(app: &mut App, line: &str) -> Result<()> {
        app.editor().set_text(line);
        app.key(action("enter"))
    }

    #[test]
    fn terminal_focus_cycles_preserve_the_reading_point_until_caught_up() {
        let (mut app, _events, root) = test_app();
        app.quick("127.0.0.1:1").unwrap();
        let id = app.sessions[0].id;
        for _ in 0..3 {
            app.event(Event::Data(id, b"read\r\n".to_vec()));
            assert_eq!(app.sessions[0].panes.unread("main"), 0);
            app.event(Event::Input(b"\x1b[".to_vec()));
            app.event(Event::Input(b"O".to_vec()));
            app.event(Event::Data(id, b"away\r\n".to_vec()));
            app.event(Event::Input(b"\x1b[I".to_vec()));
            assert_eq!(app.sessions[0].panes.unread("main"), 1);
            app.event(Event::Data(id, b"back\r\n".to_vec()));
            assert_eq!(app.sessions[0].panes.unread("main"), 1);
            app.event(Event::Input(b"\x1b[O".to_vec()));
            app.event(Event::Data(id, b"away again\r\n".to_vec()));
            app.event(Event::Input(b"\x1b[I".to_vec()));
            assert_eq!(app.sessions[0].panes.unread("main"), 2);
            let panes = &mut app.sessions[0].panes;
            let rows = panes.render(80, 14, &[]);
            let i = rows.iter().position(|row| row.contains("Unread")).unwrap();
            assert!(rows[i - 1].contains("read") && rows[i + 1].contains("away"));
            panes.scroll(-3);
            assert_eq!(panes.unread("main"), 0);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn focus_timeout_clears_all_panes_only_in_the_visible_session() {
        let (mut app, _events, root) = test_app();
        app.quick("127.0.0.1:1").unwrap();
        app.quick("127.0.0.1:2").unwrap();
        app.event(Event::Input(b"\x1b[O".to_vec()));
        for index in 0..2 {
            let session = &mut app.sessions[index];
            session
                .panes
                .command("trigger add chat literal chat copy:Chat")
                .unwrap();
            let id = session.id;
            app.event(Event::Data(id, b"chat away\r\n".to_vec()));
        }
        app.event(Event::Input(b"\x1b[I".to_vec()));
        assert!(!app.tick_unread(Instant::now()));
        let (_, deadline) = app.unread_deadline.unwrap();
        assert!(!app.tick_unread(deadline - Duration::from_secs(1)));
        app.event(Event::Input(b"\x1b[O".to_vec()));
        assert!(!app.tick_unread(deadline));
        app.event(Event::Input(b"\x1b[I".to_vec()));
        assert!(!app.tick_unread(Instant::now()));
        let (_, deadline) = app.unread_deadline.unwrap();
        app.switch(0);
        assert!(!app.tick_unread(deadline));
        for session in &app.sessions {
            assert_eq!(session.panes.unread("main"), 1);
            assert_eq!(session.panes.unread("Chat"), 1);
        }
        assert!(app.tick_unread(deadline + Duration::from_secs(60)));
        for pane in ["main", "Chat"] {
            assert_eq!(app.sessions[0].panes.unread(pane), 0);
            assert_eq!(app.sessions[1].panes.unread(pane), 1);
        }
        assert!(!app.tick_unread(deadline + Duration::from_secs(120)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn visible_unreads_expire_without_terminal_focus_events() {
        let (mut app, _events, root) = test_app();
        app.quick("127.0.0.1:1").unwrap();
        let id = app.sessions[0].id;
        app.quick("127.0.0.1:2").unwrap();
        app.event(Event::Data(id, b"away\r\n".to_vec()));
        let start = Instant::now();
        assert!(!app.tick_unread(start));
        app.switch(0);
        assert!(!app.tick_unread(start));
        app.event(Event::Data(id, b"live\r\n".to_vec()));
        assert!(!app.tick_unread(start + Duration::from_secs(59)));
        assert_eq!(app.sessions[0].panes.unread("main"), 1);
        assert!(app.tick_unread(start + Duration::from_secs(60)));
        let panes = &mut app.sessions[0].panes;
        assert_eq!(panes.unread("main"), 0);
        assert!(!panes.render(80, 14, &[]).join("").contains("Unread"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reconnect_uses_saved_character_rotation() {
        let (mut app, _events, root) = test_app();
        submit(&mut app, "/world add Example 127.0.0.1 1").unwrap();
        submit(
            &mut app,
            "/character add Example Hero Alice logging=on filename=example.log rotation=connection",
        )
        .unwrap();
        let profile = app.saved_profile("example", Some("hero")).unwrap();
        app.open(profile).unwrap();
        let logs = app.store.paths.logs_directory();
        assert!(!logs.join("example.log").exists());
        submit(&mut app, "/character edit Example Hero rotation=continuous").unwrap();
        app.reconnect().unwrap();
        assert!(logs.join("example.log").is_file());
        app.reconnect().unwrap();
        assert_eq!(std::fs::read_dir(logs).unwrap().count(), 2);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn separator_tracks_the_connection_and_live_logger() {
        let (mut app, _events, root) = test_app();
        app.quick("127.0.0.1:1").unwrap();
        let mut profile = app.sessions[0].profile.clone();
        profile.world.inherit_logging = false;
        profile.world.logging.enabled = true;
        let id = app.sessions[0].id;
        app.sessions[0].player = Player::offline(&app.store, &profile).unwrap();
        app.event(Event::Connected(id));
        assert!(app.frame().0.join("").contains("Log off"));
        app.sessions[0].player = Player::new(&app.store, &profile).unwrap();
        assert!(app.frame().0.join("").contains("Log on"));
        app.event(Event::Closed(id, "Closed".into()));
        assert!(app.frame().0.join("").contains("Log off"));
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn counters_track_manual_world_input_and_fit_the_separator() {
        let (mut app, _events, root) = test_app();
        app.quick("127.0.0.1:1").unwrap();
        let id = app.sessions[0].id;
        let (tx, _commands) = mpsc::sync_channel(10);
        app.sessions[0].tx = tx;
        app.event(Event::Connected(id));
        let s = &mut app.sessions[0];
        s.connected_at -= Duration::from_secs(3661);
        s.last_submit -= Duration::from_secs(65);
        let before = s.last_submit;
        s.send("automatic keepalive").unwrap();
        assert_eq!(s.last_submit, before);
        assert_eq!(s.typed_words(), 0);
        s.editor.set_text("/world list");
        assert_eq!(s.typed_words(), 0);
        s.editor.set_text("say   hello 世界");
        assert_eq!(s.typed_words(), 3);
        s.submit().unwrap();
        assert!(s.last_submit > before);
        s.hidden = true;
        s.editor.set_text("private text");
        assert_eq!(s.typed_words(), 0);
        s.submit().unwrap();
        assert_eq!(s.typed_words(), 0);
        assert_eq!(elapsed_label(3661), "1:01:01");
        assert_eq!(elapsed_label(65), "01:05");
        let row = app.status_separator("Connected  │  界  │  Log on", 80);
        assert_eq!(row.width(), 80);
        assert!(row.contains("Log on"));
        assert!(row.contains("Online ") && row.contains("Idle "));
        assert!(row.ends_with("Typed 0 ─"));
        app.local("idle off").unwrap();
        let rows = app.frame().0;
        let divider = &rows[rows.len() - 2];
        assert!(divider.contains("Online ") && divider.contains("Typed 0"));
        assert!(!divider.contains("Idle "));
        for ch in "hi  w".chars() {
            app.key(Key::Text(ch)).unwrap();
        }
        assert!(app.frame().0[rows.len() - 2].contains("Typed 2"));
        app.key(action("backspace")).unwrap();
        assert!(app.frame().0[rows.len() - 2].contains("Typed 1"));
        app.key(action("enter")).unwrap();
        assert!(app.frame().0[rows.len() - 2].contains("Typed 0"));
        app.editor().set_text("another draft");
        assert!(app.frame().0[rows.len() - 2].contains("Typed 2"));
        app.editor().clear();
        assert!(app.frame().0[rows.len() - 2].contains("Typed 0"));
        for width in 0..100 {
            assert_eq!(app.status_separator("界界界", width).width(), width);
        }
        app.event(Event::Closed(id, "Closed".into()));
        assert!(app.counter_times().is_none());
        app.event(Event::Connected(id));
        assert_eq!(app.sessions[0].typed_words(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_keys_leave_the_command_draft_alone() {
        let (mut app, _rx, root) = test_app();
        let profile = Profile {
            world: WorldProfile::new("local", "Local", "localhost", 1234),
            character: None,
        };
        let (tx, _) = mpsc::sync_channel(1);
        app.sessions.push(Session {
            last_send: Instant::now(),
            connected_at: Instant::now(),
            last_submit: Instant::now(),
            id: 1,
            target: SessionTarget::World {
                world_id: "local".into(),
                character_id: None,
            },
            disconnected: false,
            player: Player::new(&app.store, &profile).unwrap(),
            profile,
            panes: Panes::new(&app.store, None, None).unwrap(),
            editor: InputBuffer::default(),
            parser: Parser::default(),
            prompt_seen: String::new(),
            tx,
            connected: false,
            echo: false,
            hidden: false,
            secret: String::new(),
            unread: false,
            info: String::new(),
            room: String::new(),
            vitals: String::new(),
        });
        app.editor().set_text("unfinished");
        app.sessions[0].parser.feed(b"hello world");
        app.frame();
        app.key(action("copy-mode")).unwrap();
        assert!(app.sessions[0].panes.copying());
        assert!(!app.sessions[0].panes.selecting());
        app.key(Key::Text('y')).unwrap();
        assert!(app.sessions[0].panes.copying());
        assert!(app.notice.contains("select"));
        app.key(action("enter")).unwrap();
        assert!(app.sessions[0].panes.copying());
        app.key(action("pageup")).unwrap();
        assert_eq!(app.editor().text(), "unfinished");
        app.key(action("esc")).unwrap();
        app.event(Event::Input(b"\x07wv$".to_vec()));
        let (rows, cursor) = app.frame();
        assert!(rows.iter().any(|r| r.contains("COPY")));
        assert!(cursor.is_none());
        assert_eq!(app.sessions[0].panes.take_copy(), "world");
        app.event(Event::Input(b"\x07Vq".to_vec()));
        assert!(!app.sessions[0].panes.copying());
        let (rows, _) = app.frame();
        let y = rows
            .iter()
            .position(|row| row.contains("hello world"))
            .unwrap();
        app.key(Key::Mouse(1, y, 0, false)).unwrap();
        assert!(app.sessions[0].panes.copy_dragging());
        // A release over the input area still finishes the pane selection.
        app.key(Key::Mouse(5, app.size.1 as usize - 1, 0, true))
            .unwrap();
        assert!(!app.sessions[0].panes.copy_dragging());
        assert!(app.sessions[0].panes.selecting());
        app.key(action("esc")).unwrap();
        assert_eq!(app.editor().text(), "unfinished");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copy_mode_without_a_session_preserves_the_editor() {
        let (mut app, _rx, root) = test_app();
        app.editor().set_text("draft");
        app.key(action("copy-mode")).unwrap();
        assert_eq!(app.editor().text(), "draft");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn automation_groups_are_contiguous_and_offline_forms_offer_targets() {
        let (mut app, _rx, root) = test_app();
        app.menu("Automation");
        let page = app.overlay.as_ref().unwrap();
        let groups: Vec<_> = dashboard_lines(page)
            .into_iter()
            .filter_map(|(index, label)| index.is_none().then_some(label))
            .collect();
        assert_eq!(
            groups,
            [
                "Aliases · outgoing commands",
                "Triggers · incoming text",
                "Macros · keyboard commands"
            ]
        );
        let add = page
            .items
            .iter()
            .find(|(label, _)| label == "Add alias")
            .unwrap()
            .1
            .clone();
        app.choose(add).unwrap();
        assert!(matches!(
            app.overlay.as_ref().unwrap().items[0].1,
            Choice::RuleTarget(_, None, None, _)
        ));
        app.choose(Choice::Back).unwrap();
        assert_eq!(app.overlay.unwrap().title, "Automation");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn f11_previews_saved_password_without_submitting_it() {
        let (mut app, _rx, root) = test_app();
        for cmd in [
            "world add Home localhost 4201",
            "character add Home Hero Hero",
            "character password Home Hero saved_secret",
        ] {
            profiles::manage(&app.store, cmd).unwrap();
        }
        submit(&mut app, "/character edit Home Hero").unwrap();
        let press = |app: &mut App, bytes: &[u8]| {
            let keys = app.controls.feed(bytes, false);
            app.keys(keys);
        };
        press(&mut app, b"\t\t");
        let screen = app.frame().0.join("\n");
        assert!(screen.contains("F11  Show password") && !screen.contains("saved_secret"));
        press(&mut app, b"\x1b[23~");
        assert!(app.frame().0.join("\n").contains("saved_secret"));
        press(&mut app, b"\x03\r");
        assert!(!app.frame().0.join("\n").contains("saved_secret"));
        press(&mut app, b"\x1b[23~\x1b[A\x1b[A\x1b[A\r");
        assert_eq!(app.notice, "No changes");
        assert_eq!(
            app.store.load_credentials().unwrap().credentials["home/hero"].password,
            "saved_secret"
        );
        submit(&mut app, "/character password").unwrap();
        press(&mut app, b"\t\tnew_secret");
        assert!(!app.frame().0.join("\n").contains("new_secret"));
        press(&mut app, b"\x1b[23~");
        assert!(app.frame().0.join("\n").contains("new_secret"));
        press(&mut app, b"\x1b[23~");
        assert!(!app.frame().0.join("\n").contains("new_secret"));
        press(&mut app, b"\x1b[23~\t\x1b[A");
        assert!(!app.frame().0.join("\n").contains("new_secret"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn character_form_password_is_masked_and_saved_only_on_confirmation() {
        let (mut app, _rx, root) = test_app();
        profiles::manage(&app.store, "world add Home localhost 4201").unwrap();
        submit(&mut app, "/character add").unwrap();
        app.key(action("enter")).unwrap();
        app.key(Key::Paste("Hero".into())).unwrap();
        let secret = r#"secret "quoted" \ value"#;
        for password in [secret, "replacement"] {
            for _ in 0..2 {
                app.key(action("tab")).unwrap();
            }
            app.key(Key::Paste(password.into())).unwrap();
            let screen = app.frame().0.join("\n");
            assert!(screen.contains("Password") && !screen.contains(password));
            app.key(action("tab")).unwrap(); // Login method
            for _ in 0..4 {
                app.key(action("up")).unwrap();
            } // Confirm
            app.key(action("enter")).unwrap();
            assert_eq!(
                app.overlay.as_ref().unwrap().title,
                "Save plaintext password on disk?"
            );
            if password == secret {
                app.key(action("enter")).unwrap();
                assert!(app.store.load_worlds().unwrap()[0].characters.is_empty());
                assert!(app.store.load_credentials().unwrap().credentials.is_empty());
                app.key(action("enter")).unwrap();
            }
            for key in ["down", "enter"] {
                app.key(action(key)).unwrap();
            }
            assert_eq!(
                app.store.load_credentials().unwrap().credentials["home/hero"].password,
                password
            );
            assert!(
                !std::fs::read_to_string(app.store.paths.worlds())
                    .unwrap()
                    .contains(password)
            );
            submit(&mut app, "/character edit Home Hero").unwrap();
            assert!(!app.frame().0.join("\n").contains(password));
        }
        app.key(Key::Paste(" II".into())).unwrap();
        app.key(action("up")).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(
            app.store.load_credentials().unwrap().credentials["home/hero"].password,
            "replacement"
        );
        assert_eq!(
            app.store.load_worlds().unwrap()[0].characters[0].name,
            "Hero II"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn list_worlds_escape_restores_previous_menu() {
        let (mut app, _rx, root) = test_app();
        for saved in [false, true] {
            if saved {
                profiles::manage(&app.store, "world add home Home example.org 4201 plain").unwrap();
            }
            app.menu("Menu");
            app.choose(Choice::Form("List worlds", "world list"))
                .unwrap();
            assert_eq!(app.overlay.as_ref().unwrap().title, "List worlds");
            app.key(action("esc")).unwrap();
            assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");
            app.key(action("esc")).unwrap();
            assert!(app.overlay.is_none());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn output_width_persists_and_rejects_invalid_values() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/output width 100").unwrap();
        assert_eq!(app.output_width, 100);
        assert!(submit(&mut app, "/output width 0").is_err());
        assert_eq!(app.output_width, 100);
        let saved = std::fs::read(root.join("appearance.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<(u8, bool, u16, u16, u16, bool, bool, bool)>(&saved).unwrap(),
            (36, true, 1, 100, 80, true, true, true)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn input_width_wraps_words_and_tracks_cursor() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/input width 10").unwrap();
        submit(&mut app, "/input height 3").unwrap();
        assert_eq!(app.output_width, 80);
        assert!(app.set_input_width("0").is_err());
        let saved = std::fs::read(root.join("appearance.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<(u8, bool, u16, u16, u16, bool, bool, bool)>(&saved).unwrap(),
            (36, true, 3, 80, 10, true, true, true)
        );
        app.offline.set_text("hello 界界");
        let (rows, cursor) = app.frame();
        let start = rows.len() - 3;
        assert_eq!(rows[start], "› hello ");
        assert_eq!(rows[start + 1], "界界");
        assert_eq!(cursor, Some((4, start + 1)));
        app.offline.left();
        app.offline.left();
        assert_eq!(app.frame().1, Some((0, start + 1)));
        app.offline.home();
        let (lines, col, _) = input_rows(&app.offline, "Hidden › ", true, 4, 1);
        assert_eq!(lines, ["› **"]);
        assert_eq!(col, 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn input_height_wraps_and_persists() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/input height 3").unwrap();
        assert_eq!(app.input_rows(), 3);
        assert_eq!(app.output_size(), (90, 20));
        let saved = std::fs::read(root.join("appearance.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<(u8, bool, u16, u16, u16, bool, bool, bool)>(&saved).unwrap(),
            (36, true, 3, 80, 80, true, true, true)
        );
        assert!(submit(&mut app, "/input height 0").is_err());
        assert_eq!(app.input_height, 3);
        let mut editor = InputBuffer::new();
        editor.set_text("abcdefghijklmnop");
        let (lines, col, row) = input_rows(&editor, "› ", false, 8, 2);
        assert_eq!(lines, vec!["ghijklmn", "op"]);
        assert_eq!((col, row), (2, 1));
        let (lines, _, _) = input_rows(&editor, "› ", true, 8, 3);
        assert!(!lines.join("").contains('a'));
        app.size = (12, 6);
        assert_eq!(app.input_rows(), 3);
        assert_eq!(app.output_size(), (12, 1));
        assert_eq!(app.frame().0.len(), 6);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wrapped_arrows_restore_draft_and_cursor() {
        let (mut app, _rx, root) = test_app();
        app.size = (12, 8);
        app.input_height = 2;
        app.offline.set_text("previous");
        app.offline.submit();
        app.offline.set_text("abcdefghij界abc");
        app.key(Key::Shortcut("up".into())).unwrap();
        assert_eq!(app.offline.cursor_byte(), 3);
        app.key(Key::Shortcut("up".into())).unwrap();
        assert_eq!(app.offline.text(), "previous");
        app.key(Key::Shortcut("left".into())).unwrap();
        app.key(Key::Shortcut("down".into())).unwrap();
        assert_eq!(app.offline.text(), "abcdefghij界abc");
        assert_eq!(app.offline.cursor_byte(), 3);
        app.key(Key::Shortcut("down".into())).unwrap();
        assert_eq!(app.offline.cursor_byte(), app.offline.text().len());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wrapped_input_keeps_status_above_editor() {
        let (mut app, _rx, root) = test_app();
        app.size = (12, 8);
        app.set_input_height("3").unwrap();
        app.offline.set_text("abcdefghijklmnopqr");
        app.notice = "status".into();
        let (rows, cursor) = app.frame();
        assert!(rows[4].contains("status"));
        assert!(rows[5].contains("› abcdefghij"));
        assert_eq!(rows[6], "klmnopqr");
        assert_eq!(cursor, Some((8, 6)));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn separator_stays_above_input_at_each_height() {
        let (mut app, _rx, root) = test_app();
        app.size = (30, 12);
        for height in [1, 3, 8, 20] {
            app.input_height = height;
            let input_start = 12 - app.input_rows() as usize;
            let (rows, cursor) = app.frame();
            assert!(rows[input_start - 1].contains(&"─".repeat(30)));
            assert_eq!(cursor.unwrap().1, input_start);

            app.notice = "Saved successfully".into();
            let (rows, _) = app.frame();
            let separator = &rows[input_start - 1];
            assert!(separator.contains("─ Saved successfully ─"));
            app.notice.clear();
        }
        assert_eq!(input_separator("界界界界界", 10).width(), 10);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dragging_input_separator_resizes_and_saves_on_release() {
        let (mut app, _rx, root) = test_app();
        let appearance = root.join("appearance.json");
        // The separator is above the last row when the input is one row high.
        app.key(Key::Mouse(5, 23, 0, false)).unwrap();
        assert_eq!(app.input_divider_drag, Some(1));
        app.key(Key::Mouse(5, 20, 32, false)).unwrap();
        assert_eq!(app.input_rows(), 4);
        assert_eq!(app.output_size(), (90, 19));
        assert!(!appearance.exists());
        app.key(Key::Mouse(5, 19, 0, true)).unwrap();
        assert_eq!(app.input_rows(), 5);
        assert_eq!(app.input_divider_drag, None);
        let saved = std::fs::read(&appearance).unwrap();
        assert_eq!(
            serde_json::from_slice::<(u8, bool, u16, u16, u16, bool, bool, bool)>(&saved).unwrap(),
            (36, true, 5, 80, 80, true, true, true)
        );

        // Release at the top of the screen and motion beyond the bottom clamp safely.
        app.key(Key::Mouse(0, 19, 0, false)).unwrap();
        app.key(Key::Mouse(0, 0, 32, false)).unwrap();
        assert_eq!(app.input_rows(), 20);
        app.key(Key::Mouse(0, 99, 32, false)).unwrap();
        assert_eq!(app.input_rows(), 1);
        app.key(Key::Mouse(0, 0, 0, true)).unwrap();
        assert_eq!(app.input_rows(), 20);
        assert_eq!(app.input_divider_drag, None);
        app.key(Key::Mouse(0, 0, 0, true)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn input_separator_drag_respects_screen_and_overlay() {
        let (mut app, _rx, root) = test_app();
        app.size = (30, 8);
        app.key(Key::Mouse(0, 6, 1, false)).unwrap();
        assert_eq!(app.input_divider_drag, None);
        app.key(Key::Mouse(0, 6, 0, false)).unwrap();
        app.key(Key::Mouse(0, 0, 32, false)).unwrap();
        assert_eq!(app.input_rows(), 5);
        assert_eq!(app.output_size().1, 1);
        // A keyboard action also ends the drag and saves its changes.
        app.key(Key::Text('a')).unwrap();
        assert_eq!(app.input_divider_drag, None);
        assert!(root.join("appearance.json").exists());
        app.menu("Worlds");
        app.key(Key::Mouse(0, 2, 0, false)).unwrap();
        assert_eq!(app.input_divider_drag, None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn slash_profiles_use_names_and_keep_generated_keys() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, r#"/world add "My World" localhost 4201 tls"#).unwrap();
        submit(&mut app, r#"/world add "My-World" localhost 4202"#).unwrap();
        submit(
            &mut app,
            r#"/character add "My World" "Red Fox" Red auto=true"#,
        )
        .unwrap();
        submit(&mut app, r#"/character add "My World" "Red-Fox" Fox"#).unwrap();
        submit(
            &mut app,
            r#"/character edit "My World" "Red Fox" name=Ruby"#,
        )
        .unwrap();
        submit(&mut app, r#"/world edit "My World" name=Town"#).unwrap();
        let mut worlds = app.store.load_worlds().unwrap();
        worlds.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(worlds[0].id, "my-world");
        assert_eq!(worlds[1].id, "my-world-2");
        assert_eq!(worlds[0].characters[0].id, "red-fox");
        assert_eq!(worlds[0].characters[1].id, "red-fox-2");
        assert_eq!(worlds[0].characters[0].name, "Ruby");
        assert!(worlds[0].characters[0].auto_login);
        app.editor().set_text("/connect To");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect Town ");
        app.editor().insert_str("Ru");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect Town Ruby ");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn prefilled_edits_keep_unmodified_profile_values() {
        let (mut app, _rx, root) = test_app();
        for cmd in [
            r#"/world add "The City" mud.example 4201 tls"#,
            r#"/world edit "The City" login=prompts username-prompt="Name please" password-prompt=Secret"#,
            r#"/character add "The City" Alice Al auto=true credential=private"#,
            "/world edit",
        ] {
            submit(&mut app, cmd).unwrap();
        }
        let original = app.store.load_worlds().unwrap().remove(0);
        app.key(action("enter")).unwrap();
        let screen = app.frame().0.join("\n");
        for value in [
            "The City",
            "mud.example",
            "4201",
            "‹ tls ›",
            "‹ prompts ›",
            "Name please",
            "Secret",
        ] {
            assert!(screen.contains(value), "{screen}");
        }
        app.key(Key::Paste(" II".into())).unwrap();
        app.key(action("up")).unwrap();
        app.key(action("enter")).unwrap();
        let mut expected = original.clone();
        expected.name = "The City II".into();
        assert_eq!(app.store.load_worlds().unwrap(), [expected.clone()]);
        submit(&mut app, r#"/character edit "The City II" Alice"#).unwrap();
        let screen = app.frame().0.join("\n");
        assert!(screen.contains("Al") && screen.contains("inherit (prompts)"));
        assert!(!screen.contains("Credential key") && !screen.contains("Auto login"));
        for key in [
            "down", "down", "down", "left", "up", "up", "up", "up", "enter",
        ] {
            app.key(action(key)).unwrap();
        }
        expected.characters[0].auto_login = false;
        expected.characters[0].login.mode = Some(mushr::config::LoginMode::Manual);
        assert_eq!(app.store.load_worlds().unwrap(), [expected.clone()]);
        submit(&mut app, r#"/world edit "The City II""#).unwrap();
        app.key(Key::Paste(" unsaved".into())).unwrap();
        app.key(action("esc")).unwrap();
        assert_eq!(app.store.load_worlds().unwrap(), [expected]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scrollback_settings_edit_global_values() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/settings scrollback persist=on").unwrap();
        assert!(app.store.load_settings().unwrap().persist_scrollback);
        submit(&mut app, "/settings scrollback").unwrap();
        assert!(app.frame().0.join("").contains("on"));
        app.key(action("esc")).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn history_settings_edit_global_values() {
        let (mut app, _rx, root) = test_app();
        for cmd in [
            "/world add Town localhost 4201",
            "/settings history limit=123",
            "/settings history",
        ] {
            submit(&mut app, cmd).unwrap();
        }
        assert!(app.frame().0.join("").contains("123"));
        app.key(action("end")).unwrap();
        app.key(Key::Text('7')).unwrap();
        for _ in 0..3 {
            app.key(action("enter")).unwrap();
        }
        assert_eq!(app.store.load_settings().unwrap().history.limit, 1237);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn factory_reset_requires_confirmation() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/world add Town localhost 4201").unwrap();
        app.menu("Settings");
        app.choose(Choice::FactoryReset).unwrap();
        let screen = app.frame().0.join(" ");
        assert!(
            screen.contains("worlds")
                && screen.contains("characters")
                && screen.contains("triggers")
        );
        app.key(action("enter")).unwrap(); // Cancel is selected initially.
        assert_eq!(app.store.load_worlds().unwrap().len(), 1);
        app.choose(Choice::FactoryReset).unwrap();
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert!(app.store.load_worlds().unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn backup_path_accepts_spaces_and_import_requires_confirmation() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/world add Town localhost 4201").unwrap();
        let path = root.join("my backup.json");
        app.menu("Settings");
        app.choose(Choice::BackupPath(BackupAction::Export))
            .unwrap();
        app.key(Key::Paste(path.to_string_lossy().into_owned()))
            .unwrap();
        app.key(action("enter")).unwrap();
        assert!(path.exists());
        app.store.save_worlds(&[]).unwrap();
        app.choose(Choice::BackupPath(BackupAction::Import))
            .unwrap();
        app.key(Key::Paste(path.to_string_lossy().into_owned()))
            .unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Import configuration?");
        assert!(app.store.load_worlds().unwrap().is_empty());
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.store.load_worlds().unwrap().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_selection_and_delete_confirmation() {
        let (mut app, _rx, root) = test_app();
        for cmd in [
            "/world add One localhost 4201",
            "/world add Two localhost 4202",
            "/character add One Alice Alice",
            "/character add Two Bob Bob",
        ] {
            submit(&mut app, cmd).unwrap();
        }
        let &(label, cmd) = profiles::MENU
            .iter()
            .find(|(l, _)| *l == "Edit character")
            .unwrap();
        app.menu("Worlds");
        app.choose(Choice::Form(label, cmd)).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Select world");
        app.key(action("enter")).unwrap();
        assert!(app.overlay.as_ref().unwrap().title.contains("One"));
        app.key(action("enter")).unwrap();
        assert!(app.overlay.as_ref().unwrap().title.contains("Alice"));
        app.key(action("esc")).unwrap();
        assert!(app.overlay.as_ref().unwrap().title.contains("One"));
        app.key(action("esc")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Select world");
        app.key(action("esc")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");
        let &(label, cmd) = profiles::MENU
            .iter()
            .find(|(l, _)| *l == "Delete world")
            .unwrap();
        app.choose(Choice::Form(label, cmd)).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Delete One?");
        app.key(action("esc")).unwrap();
        assert_eq!(app.store.load_worlds().unwrap().len(), 2);
        app.key(action("enter")).unwrap();
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.store.load_worlds().unwrap().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn settings_mouse_skips_advanced_heading_and_opens_export() {
        let (mut app, _rx, root) = test_app();
        app.menu("Settings");
        let rows = app.frame().0;
        let heading = rows
            .iter()
            .position(|row| row.contains("Advanced"))
            .unwrap();
        app.key(Key::Mouse(5, heading, 0, false)).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Settings");
        app.key(Key::Mouse(5, heading + 1, 0, false)).unwrap();
        assert!(matches!(
            app.overlay.as_ref().unwrap().backup_path,
            Some(BackupAction::Export)
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn world_fields_require_confirmation_and_preserve_spaces() {
        let (mut app, _rx, root) = test_app();
        network::configure(&app.store, "* off on").unwrap();
        app.menu("Worlds");
        let (label, cmd) = profiles::MENU[1];
        app.choose(Choice::Form(label, cmd)).unwrap();
        for value in ["My World", "localhost", "4201"] {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("enter")).unwrap();
        }
        for (key, value) in [("right", "tls"), ("right", "plain"), ("left", "tls")] {
            app.key(action(key)).unwrap();
            assert!(app.frame().0.join("").contains(&format!("‹ {value} ›")));
        }
        app.key(action("enter")).unwrap();
        for _ in 0..5 {
            app.key(action("up")).unwrap();
        }
        assert!(profiles::list(&app.store).is_empty());
        let (rows, cursor) = app.frame();
        assert!(cursor.is_none());
        let y = rows
            .iter()
            .position(|row| row.contains("[ Confirm ]"))
            .unwrap();
        app.key(Key::Mouse(5, y, 0, false)).unwrap();
        assert_eq!(app.store.load_worlds().unwrap()[0].security, Security::Tls);
        assert_eq!(
            app.store.load_worlds().unwrap()[0].login_mode,
            mushr::config::LoginMode::Manual
        );
        assert_eq!(profiles::list(&app.store)[0].0, "My World");
        assert_eq!(
            network::features(&app.store, "my-world").unwrap(),
            (false, true)
        );
        network::configure(&app.store, "* on on").unwrap();
        assert_eq!(
            network::features(&app.store, "my-world").unwrap(),
            (true, true)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn add_world_saves_optional_login_fields() {
        let (mut app, _rx, root) = test_app();
        app.choose(Choice::Form("Add world", profiles::MENU[1].1))
            .unwrap();
        for value in ["My World", "localhost", "4201"] {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("enter")).unwrap();
        }
        app.key(action("right")).unwrap();
        app.key(action("enter")).unwrap();
        app.key(action("enter")).unwrap(); // Auto connect remains off.
        app.key(action("right")).unwrap(); // Manual.
        let screen = app.frame().0.join("");
        assert!(!screen.contains("Template?"));
        assert!(!screen.contains("Username prompt?"));
        assert!(!screen.contains("Password prompt?"));
        app.key(action("right")).unwrap(); // Template.
        let screen = app.frame().0.join("");
        assert!(screen.contains("Template?"));
        assert!(!screen.contains("Username prompt?"));
        assert!(!screen.contains("Password prompt?"));
        app.key(action("enter")).unwrap();
        app.key(Key::Paste("connect $username".into())).unwrap();
        app.key(action("up")).unwrap();
        app.key(action("right")).unwrap(); // Prompts.
        let screen = app.frame().0.join("");
        assert!(!screen.contains("Template?"));
        assert!(screen.contains("Username prompt?"));
        assert!(screen.contains("Password prompt?"));
        app.key(action("left")).unwrap(); // Return to the template draft.
        assert!(app.frame().0.join("").contains("connect $username"));
        app.key(action("right")).unwrap();
        app.key(action("enter")).unwrap();
        for value in ["Name please", "Secret"] {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("enter")).unwrap();
        }
        assert!(app.frame().0.join("").contains("Connection protocols"));
        app.key(action("right")).unwrap(); // Disable GMCP.
        app.key(action("enter")).unwrap();
        app.key(action("enter")).unwrap();
        for _ in 0..3 {
            app.key(action("enter")).unwrap();
        }
        assert!(profiles::list(&app.store).is_empty());
        app.key(action("enter")).unwrap();
        let world = app.store.load_worlds().unwrap().remove(0);
        assert_eq!(world.security, Security::Tls);
        assert_eq!(world.login_mode, mushr::config::LoginMode::Prompts);
        assert_eq!(world.connect_template.as_deref(), None);
        assert_eq!(world.username_prompt, "Name please");
        assert_eq!(world.password_prompt, "Secret");
        assert_eq!(
            network::features(&app.store, &world.id).unwrap(),
            (false, true)
        );
        submit(&mut app, r#"/world edit "My World""#).unwrap();
        let screen = app.frame().0;
        assert!(
            screen
                .iter()
                .any(|row| row.contains("GMCP") && row.contains("‹ off ›"))
        );
        for _ in 0..10 {
            app.key(action("down")).unwrap();
        }
        for key in ["right", "down", "down", "down", "down", "down", "enter"] {
            app.key(action(key)).unwrap();
        }
        assert_eq!(
            network::features(&app.store, &world.id).unwrap(),
            (false, false)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn command_manual_works_offline() {
        let (mut app, _rx, root) = test_app();
        app.size = (40, 10);
        submit(&mut app, "/help").unwrap();
        assert!(app.frame().0.join(" ").contains("Getting started"));
        assert!(app.overlay.is_none());
        assert!(app.frame().1.is_some());
        app.key(action("pagedown")).unwrap();
        assert!(!app.frame().0.join(" ").contains("Getting started"));
        for c in "/help /PaNe   split".chars() {
            app.key(Key::Text(c)).unwrap();
        }
        app.key(action("enter")).unwrap();
        let frame = app.frame().0.join(" ");
        assert!(frame.contains("/pane split"));
        assert!(!frame.contains("/pane swap"));
        submit(&mut app, "/world list").unwrap();
        assert!(app.frame().0.join(" ").contains("List worlds"));
        app.key(Key::Paste("quick draft".into())).unwrap();
        app.key(action("esc")).unwrap();
        assert!(app.info_pane.is_none());
        assert_eq!(app.editor().text(), "quick draft");
        assert!(submit(&mut app, "/help unknown").is_err());
        assert_eq!(app.editor().text(), "/help unknown");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn offline_slash_commands() {
        let (mut app, _rx, root) = test_app();
        assert!(app.frame().1.is_some());
        app.menu("Worlds");
        app.key(Key::Text('/')).unwrap();
        assert_eq!(app.editor().text(), "/");
        assert!(app.overlay.is_none());
        app.editor().set_text("/pane sp");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/pane split ");
        app.editor().set_text("/pane s");
        app.key(action("tab")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Search commands");
        assert_eq!(app.overlay.as_ref().unwrap().edit.text(), "/pane s");
        assert_eq!(app.overlay.as_ref().unwrap().filtered().len(), 2);
        app.key(action("esc")).unwrap();
        app.editor().set_text("/settings sh");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/settings show ");
        app.editor().set_text("/world add home");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/world add home");
        assert!(
            submit(&mut app, "/unknown")
                .unwrap_err()
                .contains("/commands")
        );
        assert!(
            submit(&mut app, "/pane next")
                .unwrap_err()
                .contains("Connect")
        );
        submit(&mut app, "/commands pane").unwrap();
        app.key(Key::Paste(" split".into())).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.editor().text(), "/pane split ");
        submit(&mut app, "/commands").unwrap();
        app.key(action("esc")).unwrap();
        assert!(app.overlay.is_none());
        submit(&mut app, "/WORLD ADD home").unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().edit.text(), "home ");
        app.key(Key::Paste(r#""My World" localhost 1234"#.into()))
            .unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(profiles::list(&app.store)[0].0, "My World");
        submit(&mut app, "/recent").unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.editor().text(), "/WORLD ADD home");
        submit(&mut app, "/WoRlD DeLeTe").unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Delete My World?");
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert!(app.overlay.is_none());
        assert!(profiles::list(&app.store).is_empty());
        submit(&mut app, "/world add home Home localhost 1234").unwrap();
        submit(&mut app, "/WoRlD DeLeTe home").unwrap();
        assert!(app.overlay.is_none());
        assert!(profiles::list(&app.store).is_empty());
        app.editor()
            .set_text("/CHARACTER password home id dont_save");
        assert!(!app.frame().0.join("").contains("dont_save"));
        app.key(action("enter")).unwrap();
        assert!(app.overlay.as_ref().unwrap().fields.is_some());
        for key in ["tab", "tab", "hide"] {
            app.key(action(key)).unwrap();
        }
        assert!(!app.frame().0.join("").contains("dont_save"));
        assert!(!app.recent.iter().any(|s| s.contains("dont_save")));
        app.key(action("esc")).unwrap();
        app.key(action("quit")).unwrap();
        assert!(!app.quit);
        app.key(action("esc")).unwrap();
        submit(&mut app, "/quit").unwrap();
        assert!(app.quit);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn double_ctrl_c_confirms_quit() {
        let (mut app, _rx, root) = test_app();
        let keys = app.controls.feed(&[3, 3], false);
        app.keys(keys);
        assert!(app.quit);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ctrl_c_confirms_quit_and_cancel_restores_form() {
        let (mut app, _rx, root) = test_app();
        submit(&mut app, "/world add").unwrap();
        app.key(Key::Paste("Draft world".into())).unwrap();
        let before = app.frame();
        let keys = app.controls.feed(&[3], false);
        app.keys(keys);
        assert!(!app.quit);
        assert_eq!(app.overlay.as_ref().unwrap().title, "Quit mushr?");
        app.key(action("esc")).unwrap();
        assert!(!app.quit);
        assert_eq!(app.frame(), before);
        app.key(action("interrupt")).unwrap();
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert!(app.quit);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn slash_argument_completion_uses_saved_profiles() {
        let (mut app, _rx, root) = test_app();
        profiles::manage(&app.store, "world add home Home example.org 4201 plain").unwrap();
        profiles::manage(&app.store, "character add home hero Hero Hero auto=false").unwrap();
        app.editor().set_text("/connect ho");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect home ");
        app.editor().insert_str("he");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect home hero ");
        profiles::manage(&app.store, "world add host Host example.org 4201 plain").unwrap();
        app.editor().set_text("/connect h");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect ho");
        app.key(action("tab")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().filtered().len(), 2);
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert_eq!(app.editor().text(), "/connect host ");
        assert!(app.sessions.is_empty());
        app.editor().set_text("/connect host he");
        app.key(action("tab")).unwrap();
        assert_eq!(app.editor().text(), "/connect host he");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires loopback access"]
    fn saved_character_session() {
        let (mut app, rx, root) = test_app();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        app.menu("Worlds");
        app.choose(Choice::Form(
            "Add world",
            "world add <name> <host> <port> [plain|tls]",
        ))
        .unwrap();
        for value in ["Local", "127.0.0.1", &port.to_string(), "plain"] {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("tab")).unwrap();
        }
        app.key(action("tab")).unwrap(); // Leave Auto connect off.
        for _ in 0..3 {
            app.key(action("right")).unwrap();
        }
        // Prompt login hides the template field. Tab from Login to Save.
        for _ in 0..8 {
            app.key(action("tab")).unwrap();
        }
        app.key(action("enter")).unwrap();
        for c in [
            "world edit local logging=true commands=true",
            "settings history persist=on",
            "character add local Alice Alice auto=true",
            "character password local alice mock_secret",
        ] {
            profiles::manage(&app.store, c).unwrap();
        }
        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            for (prompt, expected) in [
                ("Name: ", "Alice"),
                ("Password: ", "mock_secret"),
                ("Welcome\r\n", "attack goblin"),
            ] {
                for chunk in prompt.as_bytes().chunks(2) {
                    sock.write_all(chunk).unwrap();
                }
                let mut line = vec![];
                while !line.ends_with(b"\r\n") {
                    let mut b = [0];
                    sock.read_exact(&mut b).unwrap();
                    line.push(b[0])
                }
                assert_eq!(String::from_utf8(line).unwrap(), format!("{expected}\r\n"));
            }
            sock.write_all(b"mock_secret\r\nDone\r\n").unwrap();
        });
        assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");
        app.key(action("esc")).unwrap();
        submit(&mut app, "/connect local alice").unwrap();
        assert_eq!(app.sessions.len(), 1);
        assert!(app.overlay.is_none());
        app.menu("Menu");
        let mut sent = false;
        loop {
            let event = rx.recv_timeout(Duration::from_secs(7)).unwrap();
            let closed = matches!(event, Event::Closed(..));
            app.event(event);
            if !sent
                && app
                    .current()
                    .unwrap()
                    .panes
                    .render(90, 20, &[])
                    .join("")
                    .contains("Welcome")
            {
                assert!(app.overlay.is_some());
                app.key(action("esc")).unwrap();
                submit(&mut app, "/help").unwrap();
                app.key(Key::Paste("/help alias".into())).unwrap();
                app.key(action("enter")).unwrap();
                let (rows, cursor) = app.frame();
                let split = 1 + app.output_size().1 as usize;
                assert!(rows[..split].join("").contains("Welcome"));
                assert!(rows[split..].join("").contains("/alias add"));
                assert!(cursor.unwrap().1 > split);
                submit(&mut app, "/alias add at attack $*").unwrap();
                assert!(app.current().unwrap().editor.history().is_empty());
                app.key(Key::Paste("at goblin".into())).unwrap();
                app.key(action("enter")).unwrap();
                sent = true;
            }
            if closed {
                break;
            }
        }
        server.join().unwrap();
        assert!(sent);
        assert!(app.info_pane.is_some());
        app.key(action("esc")).unwrap();
        app.size = (40, 24);
        app.input_height = 3;
        app.key(Key::Paste(
            "unfinished draft with enough words to wrap onto another input row".into(),
        ))
        .unwrap();
        let (before, _) = app.frame();
        let input_start = app.size.1 as usize - app.input_rows() as usize;
        let input_and_separator = before[input_start - 1..].to_vec();
        assert!(
            input_and_separator[1..]
                .iter()
                .filter(|row| !row.trim().is_empty())
                .count()
                >= 2
        );
        app.key(action("history")).unwrap();
        let (rows, _) = app.frame();
        assert_eq!(&rows[input_start - 1..], input_and_separator.as_slice());
        app.key(Key::Text('g')).unwrap();
        let (rows, _) = app.frame();
        assert_eq!(&rows[input_start - 1..], input_and_separator.as_slice());
        assert!(rows.join("").contains("at goblin"));
        app.key(action("enter")).unwrap();
        assert_eq!(app.current().unwrap().editor.text(), "at goblin");
        for size in [(80, 24), (12, 6), (120, 45)] {
            app.size = size;
            let (rows, _) = app.frame();
            assert_eq!(rows.len(), size.1 as usize);
            assert!(!rows.join("").contains("mock_secret"))
        }
        drop(app);
        for dir in ["logs", "history"] {
            let mut all = String::new();
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                all.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap())
            }
            assert!(!all.contains("mock_secret"));
            assert!(!all.contains("/alias"));
            assert!(all.contains("goblin"), "{dir} missing command");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
