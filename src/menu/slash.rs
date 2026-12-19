mod manual;
use super::*;
use mushr::automation::parse_command;

pub(super) const PROTOCOLS: &str = "protocols <world or *> <GMCP on|off> <MCCP2 on|off>";
pub(super) const QUICK: &str = "quick <host:port or tls://host:port>";
type Entry = (&'static str, &'static str);

/// The result of completing the local command currently in the editor.
pub(super) enum Completion {
    /// Replace the command prefix with this canonical spelling.
    Insert(String),
    /// There is no unique completion. Open the command search filtered by this prefix.
    Search(String),
    Arguments(Items),
    /// The line is already complete or contains arguments, so leave it alone.
    None,
}

const EXTRA: &[Entry] = &[
    ("Search commands", "commands [filter]"),
    ("Local command history", "recent"),
    ("Open menu", "menu"),
    ("Saved worlds", "worlds"),
    ("Connections", "connections"),
    ("Panes", "panes"),
    ("Automation", "automation"),
    ("Remove macro", "macro remove <key>"),
    ("Enable macro", "macro enable <key>"),
    ("Disable macro", "macro disable <key>"),
    ("Remove alias", "alias remove <name>"),
    ("Enable trigger", "trigger enable <name>"),
    ("Disable trigger", "trigger disable <name>"),
    ("Trigger priority", "trigger priority <name> <integer>"),
    ("Remove trigger", "trigger remove <name>"),
    ("Settings", "settings"),
    ("Appearance", "appearance"),
    ("Command manual", "help [command]"),
    ("Quick connect", QUICK),
    ("Connection protocols", PROTOCOLS),
    ("Open saved world", "connect <world> [character]"),
    ("Switch connection", "switch <number>"),
    ("Previous connection", "prev"),
    ("Next connection", "next"),
    ("Disconnect", "disconnect"),
    ("Reconnect", "reconnect"),
    ("Close connection", "close"),
    ("Input history", "history"),
    ("Hide next input", "hide"),
    ("Color", "theme <cyan|green|magenta|blue>"),
    ("Input height", "input height <rows>"),
    ("Input width", "input width <columns>"),
    ("Output width", "output width <columns>"),
    ("Toggle status", "status"),
    ("Show or hide Online", "online [on|off]"),
    ("Show or hide Idle", "idle [on|off]"),
    ("Show or hide Typed", "typed [on|off]"),
    ("Quit", "quit"),
];

fn registry() -> impl Iterator<Item = Entry> {
    EXTRA
        .iter()
        .chain(profiles::MENU)
        .chain(controls::MENU)
        .chain(panes::MENU)
        .copied()
}
fn name(template: &str) -> &str {
    template.split(['<', '[']).next().unwrap().trim_end()
}

fn insertion(template: &str) -> String {
    let command = name(template);
    let takes_args = template.contains(['<', '[']) && command != "character password";
    format!("/{command}{}", if takes_args { " " } else { "" })
}

/// Match only command names, so arguments and escaped slashes never complete.
pub(super) fn completion(line: &str) -> Completion {
    let Some(body) = line.strip_prefix('/') else {
        return Completion::None;
    };
    let query = body.to_ascii_lowercase();
    let mut matches = registry()
        .map(|(_, t)| t)
        .filter(|t| name(t).starts_with(&query));
    let Some(first) = matches.next() else {
        return Completion::None;
    };
    let mut prefix = name(first);
    let mut unique = true;
    for candidate in matches {
        unique = false;
        while !name(candidate).starts_with(prefix) {
            prefix = &prefix[..prefix.char_indices().next_back().unwrap().0];
        }
    }
    if unique {
        Completion::Insert(insertion(first))
    } else if prefix.len() > query.len() {
        Completion::Insert(format!("/{prefix}"))
    } else {
        Completion::Search(body.to_owned())
    }
}

// Keep the original command and preceding arguments verbatim. Unlike
// parse_command, this accepts an unfinished quote in the token being typed.
fn argument_span(line: &str) -> (&str, String, bool) {
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut token = String::new();
    for (index, ch) in line.char_indices() {
        if escaped {
            token.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if quote.is_none() && ch.is_whitespace() {
            start = index + ch.len_utf8();
            token.clear();
        } else {
            token.push(ch);
        }
    }
    (
        &line[..start],
        token,
        line[start..].starts_with(['"', '\'']),
    )
}

fn quote_argument(value: &str, force: bool) -> String {
    let safe = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':' | '/'));
    if safe && !force {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn shared_argument_prefix(values: &[String]) -> String {
    let Some(first) = values.first() else {
        return String::new();
    };
    let mut prefix = first.clone();
    for value in values.iter().skip(1) {
        let length = prefix
            .chars()
            .zip(value.chars())
            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
            .map(|(ch, _)| ch.len_utf8())
            .sum();
        prefix.truncate(length);
    }
    prefix
}

fn world_completions(app: &App) -> Vec<String> {
    let worlds = app.store.load_worlds().unwrap_or_default();
    let mut names = profiles::world_names(&worlds);
    for (name, world) in names.iter_mut().zip(worlds) {
        if name.eq_ignore_ascii_case(&world.id) {
            *name = world.id;
        }
    }
    names
}

fn character_completions(app: &App, value: &str) -> Option<Vec<String>> {
    let worlds = app.store.load_worlds().ok()?;
    let id = profiles::world_id(&worlds, value).ok()?;
    let world = worlds.iter().find(|w| w.id == id)?;
    let mut names = profiles::character_names(world);
    for (name, c) in names.iter_mut().zip(&world.characters) {
        if name.eq_ignore_ascii_case(&c.id) {
            *name = c.id.clone();
        }
    }
    Some(names)
}

fn argument_values(app: &App, words: &[String]) -> Option<Vec<String>> {
    match words {
        [cmd]
            if ["online", "idle", "typed"]
                .iter()
                .any(|name| cmd.eq_ignore_ascii_case(name)) =>
        {
            Some(["on", "off"].map(str::to_owned).to_vec())
        }
        [cmd] if cmd.eq_ignore_ascii_case("connect") || cmd.eq_ignore_ascii_case("protocols") => {
            Some(world_completions(app))
        }
        [cmd, action]
            if cmd.eq_ignore_ascii_case("character")
                || (cmd.eq_ignore_ascii_case("world")
                    && matches!(action.to_ascii_lowercase().as_str(), "edit" | "delete")) =>
        {
            Some(world_completions(app))
        }
        [cmd, world] if cmd.eq_ignore_ascii_case("connect") => character_completions(app, world),
        [cmd, action, world]
            if cmd.eq_ignore_ascii_case("character")
                && matches!(action.to_ascii_lowercase().as_str(), "edit" | "delete") =>
        {
            character_completions(app, world)
        }
        [cmd, action] if cmd.eq_ignore_ascii_case("pane") => {
            let panes = &app.sessions.get(app.active)?.panes;
            let action = action.to_ascii_lowercase();
            Some(
                panes
                    .layout()
                    .pane_ids()
                    .filter(|&id| match action.as_str() {
                        "reopen" => panes.hidden(id),
                        "hide" => id != "main" && !panes.hidden(id),
                        "remove" | "dock" => id != "main",
                        "move" | "swap" => !panes.hidden(id),
                        "title" => true,
                        _ => false,
                    })
                    .map(str::to_owned)
                    .collect(),
            )
        }
        [cmd, action, _]
            if cmd.eq_ignore_ascii_case("pane") && action.eq_ignore_ascii_case("dock") =>
        {
            Some(
                ["left", "right", "above", "below"]
                    .map(str::to_owned)
                    .to_vec(),
            )
        }
        _ => None,
    }
}

pub(super) fn argument_completion(app: &App, line: &str) -> Completion {
    let Some(body) = line.strip_prefix('/') else {
        return Completion::None;
    };
    if body.starts_with('/') {
        return Completion::None;
    }
    let (head, typed, quoted) = argument_span(body);
    let Ok(words) = parse_command(head) else {
        return Completion::None;
    };
    let Some(mut values) = argument_values(app, &words) else {
        return Completion::None;
    };
    let query = typed.to_ascii_lowercase();
    values.retain(|v| v.to_ascii_lowercase().starts_with(&query));
    values.sort();
    values.dedup();
    let insert = |value: &str| format!("/{head}{} ", quote_argument(value, quoted));
    match values.as_slice() {
        [] => Completion::None,
        [value] => Completion::Insert(insert(value)),
        _ => {
            let prefix = shared_argument_prefix(&values);
            if prefix.len() > typed.len() {
                let mut partial = quote_argument(&prefix, quoted);
                if partial.starts_with('"') {
                    partial.pop();
                }
                Completion::Insert(format!("/{head}{partial}"))
            } else {
                Completion::Arguments(
                    values
                        .into_iter()
                        .map(|value| {
                            let choice = Choice::Recall(insert(&value));
                            (value, choice)
                        })
                        .collect(),
                )
            }
        }
    }
}

fn arguments<'a>(mut line: &'a str, command: &str) -> Option<&'a str> {
    for word in command.split_whitespace() {
        let (head, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if !head.eq_ignore_ascii_case(word) {
            return None;
        }
        line = rest.trim_start();
    }
    Some(line)
}
pub(super) fn password(line: &str) -> bool {
    line.strip_prefix('/')
        .is_some_and(|s| arguments(s, "character password").is_some())
}

fn required(template: &str) -> usize {
    match name(template) {
        "trigger add" => 4,
        "settings history" => 1,
        _ => template.split('[').next().unwrap().matches('<').count(),
    }
}

impl App {
    pub(super) fn editor(&mut self) -> &mut InputBuffer {
        self.sessions
            .get_mut(self.active)
            .map(|s| &mut s.editor)
            .unwrap_or(&mut self.offline)
    }

    pub(super) fn submit_line(&mut self) -> Result<()> {
        let hidden = self
            .sessions
            .get(self.active)
            .is_some_and(Session::sensitive);
        let raw = self.editor().text();
        if hidden || !raw.starts_with('/') || raw.starts_with("//") {
            return self.current()?.submit();
        }
        let line = self.editor().take_without_history().unwrap();
        let private =
            password(&line) || self.sessions.iter().any(|s| s.player.redact(&line) != line);
        let result = self.local(&line[1..]);
        if !private {
            if result.is_err() {
                self.editor().set_text(line);
            } else if !line.eq_ignore_ascii_case("/recent") {
                self.recent.push(line);
            }
        }
        result
    }

    pub(super) fn local(&mut self, line: &str) -> Result<()> {
        let (label, template, args) = registry()
            .find_map(|(label, t)| {
                let args = arguments(line, name(t))?;
                (args.is_empty() || t.contains(['<', '['])).then_some((label, t, args))
            })
            .ok_or("Unknown local command. Try /commands")?;
        let command = name(template);
        match command {
            "commands" | "recent" => {
                let items = if command == "commands" {
                    registry()
                        .map(|(label, t)| {
                            let syntax = if name(t) == "character password" {
                                "character password (masked form)"
                            } else {
                                t
                            };
                            (
                                format!("/{syntax}  —  {label}"),
                                Choice::Recall(insertion(t)),
                            )
                        })
                        .collect()
                } else {
                    self.recent
                        .iter()
                        .rev()
                        .map(|s| (s.into(), Choice::Recall(s.into())))
                        .collect()
                };
                self.overlay(label, items);
                let o = self.overlay.as_mut().unwrap();
                o.history = true;
                o.edit.set_text(args);
                return Ok(());
            }
            "connections" | "panes" | "automation" | "settings" | "appearance" => self.menu(label),
            "quit" => self.quit = true,
            "help" => self.open_manual(args)?,
            "menu" | "worlds" => self.action(command)?,
            "history" | "hide" | "prev" | "next" | "disconnect" | "close" => {
                self.current()?;
                self.action(command)?
            }
            "reconnect" => self.reconnect()?,
            "status" => self.action("Toggle status")?,
            "online" | "idle" | "typed" => {
                let current = match command {
                    "online" => self.show_online,
                    "idle" => self.show_idle,
                    _ => self.show_typed,
                };
                let visible = match args.trim().to_ascii_lowercase().as_str() {
                    "" => !current,
                    "on" => true,
                    "off" => false,
                    _ => return Err(format!("Use /{command} [on|off]")),
                };
                match command {
                    "online" => self.show_online = visible,
                    "idle" => self.show_idle = visible,
                    _ => self.show_typed = visible,
                }
                self.save_appearance()?;
            }
            "input height" | "input width" | "output width" => {
                if args.is_empty() {
                    self.choose(Choice::Form(label, template))?;
                } else {
                    self.notice = if command == "output width" {
                        self.set_output_width(args)?
                    } else if command == "input width" {
                        self.set_input_width(args)?
                    } else {
                        self.set_input_height(args)?
                    };
                }
            }
            "theme" => {
                if args.is_empty() {
                    self.menu("Appearance")
                } else {
                    let color = ["Cyan", "Green", "Magenta", "Blue"]
                        .into_iter()
                        .find(|c| c.eq_ignore_ascii_case(args.trim_end()))
                        .ok_or("Use /theme cyan|green|magenta|blue")?;
                    self.action(color)?
                }
            }
            "connect" => {
                if args.is_empty() {
                    self.menu("Worlds");
                    return Ok(());
                }
                let mut ids = parse_command(args).map_err(|e| e.to_string())?;
                let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                if let Some(value) = ids.first_mut() {
                    *value = profiles::world_id(&worlds, value)?;
                }
                if let [id, character] = ids.as_mut_slice()
                    && let Some(world) = worlds.iter().find(|w| w.id == *id)
                {
                    *character = profiles::character_id(world, character)?;
                }
                let profile = profiles::list(&self.store)
                    .into_iter()
                    .map(|(_, p)| p)
                    .find(|p| {
                        (1..=2).contains(&ids.len())
                            && p.world.id == ids[0]
                            && p.character.as_ref().map(|c| &c.id) == ids.get(1)
                    })
                    .ok_or("Unknown world or character. Use /connect <world> [character]")?;
                self.open(profile)?
            }
            "switch" => {
                self.current()?;
                if args.is_empty() {
                    self.menu("Connections");
                    return Ok(());
                }
                let index = args
                    .trim_end()
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .filter(|&i| i < self.sessions.len())
                    .ok_or("Invalid connection number")?;
                self.switch(index)
            }
            "world edit" | "world delete" | "character edit" | "character delete" => {
                let targets = parse_command(args).map_err(|e| e.to_string())?;
                if targets.len() >= required(template) {
                    self.run_form(template, args)?;
                } else if let Some(name) = targets.first() {
                    let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
                    let id = profiles::world_id(&worlds, name)?;
                    if let Some(character) = targets.get(1) {
                        let world = worlds.iter().find(|w| w.id == id).ok_or("Unknown world")?;
                        let character = profiles::character_id(world, character)?;
                        self.choose(Choice::ProfileCharacter(label, template, id, character))?;
                    } else {
                        self.choose(Choice::ProfileWorld(label, template, id))?;
                    }
                } else {
                    self.choose(Choice::Form(label, template))?;
                }
            }
            "settings history" | "settings scrollback" => {
                if args.is_empty() {
                    self.choose(Choice::Form(label, template))?;
                } else {
                    self.run_form(template, args)?;
                }
            }
            "protocols" => {
                let parts = parse_command(args).map_err(|e| e.to_string())?;
                if parts.len() <= 1 {
                    let mut form = form::Form::for_app(template, self);
                    if let Some(scope) = parts.first() {
                        form.set_scope(self, scope)?;
                    }
                    self.overlay(label, vec![]);
                    self.overlay.as_mut().unwrap().fields = Some(form);
                } else if parts.len() < required(template) {
                    self.slash_form(label, template);
                    self.overlay
                        .as_mut()
                        .unwrap()
                        .edit
                        .set_text(format!("{args} "));
                } else {
                    self.run_form(template, args)?;
                }
            }
            "character list" => self.run_form(template, args)?,
            "world add" | "character add" if args.is_empty() => {
                self.choose(Choice::Form(label, template))?;
            }
            "character password" => {
                self.choose(Choice::Form(label, template))?;
                if !args.is_empty() {
                    self.notice =
                        "Inline arguments discarded. Enter details in the masked form.".into()
                }
            }
            _ => {
                if args.is_empty()
                    && (command == "scope"
                        || (automation_command(template) && self.rule_panes().is_none()))
                {
                    return self.choose(Choice::Form(label, template));
                }
                if panes::MENU.contains(&(label, template)) && !automation_command(template) {
                    self.current()?;
                }
                if !template.contains('<') {
                    return self.choose(Choice::Run(template, template.into()));
                }
                if parse_command(args).map_err(|e| e.to_string())?.len() < required(template) {
                    self.slash_form(label, template);
                    if !args.is_empty() {
                        self.overlay
                            .as_mut()
                            .unwrap()
                            .edit
                            .set_text(format!("{args} "));
                    }
                } else {
                    self.run_form(template, args)?
                }
            }
        }
        Ok(())
    }

    fn slash_form(&mut self, label: &'static str, template: &'static str) {
        self.overlay(label, vec![]);
        self.overlay.as_mut().unwrap().form = Some(template);
    }

    pub(super) fn run_form(&mut self, template: &'static str, args: &str) -> Result<()> {
        self.choose(Choice::Run(template, format!("{} {args}", name(template))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_handles_unique_ambiguous_and_argument_prefixes() {
        assert!(matches!(completion("look"), Completion::None));
        assert!(matches!(completion("//w"), Completion::None));
        assert!(matches!(completion("/p"), Completion::Search(query) if query == "p"));
        assert!(matches!(completion("/pa"), Completion::Insert(value) if value == "/pane"));
        assert!(matches!(completion("/pane s"), Completion::Search(query) if query == "pane s"));
        assert!(
            matches!(completion("/PaNe Sp"), Completion::Insert(value) if value == "/pane split ")
        );
        assert!(
            matches!(completion("/world a"), Completion::Insert(value) if value == "/world add ")
        );
        assert!(matches!(completion("/world add home"), Completion::None));
        assert!(
            matches!(completion("/settings sh"), Completion::Insert(value) if value == "/settings show ")
        );
        assert!(matches!(completion("/é"), Completion::None));
        assert!(matches!(completion("/quit"), Completion::Insert(value) if value == "/quit"));
    }

    #[test]
    fn registry_covers_menu_forms_and_actions() {
        let names: std::collections::HashSet<_> = registry().map(|(_, t)| name(t)).collect();
        assert_eq!(names.len(), registry().count());
        for command in [
            "connect",
            "switch",
            "quick",
            "disconnect",
            "reconnect",
            "close",
            "pane next",
            "pane history",
            "history",
            "protocols",
            "theme",
            "status",
            "help",
            "quit",
        ] {
            assert!(names.contains(command), "{command}");
        }
        for &(_, t) in profiles::MENU
            .iter()
            .chain(controls::MENU)
            .chain(panes::MENU)
        {
            assert!(names.contains(name(t)));
            assert_eq!(required(t) > 0, t.contains('<'), "{t}");
        }
    }
}
