use super::*;
use mushr::automation::parse_command;

pub(super) const PROTOCOLS: &str = "protocols <world-id or *> <GMCP on|off> <MCCP2 on|off>";
pub(super) const QUICK: &str = "quick <host:port or tls://host:port>";
type Entry = (&'static str, &'static str);

/// The result of completing the local command currently in the editor.
pub(super) enum Completion {
    /// Replace the command prefix with this canonical spelling.
    Insert(String),
    /// There is no unique completion. Open the command search filtered by this prefix.
    Search(String),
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
    ("Settings", "settings"),
    ("Appearance", "appearance"),
    ("Keyboard shortcuts", "help"),
    ("Quick connect", QUICK),
    ("Connection protocols", PROTOCOLS),
    ("Open saved world", "connect <world-id> [character-id]"),
    ("Switch connection", "switch <number>"),
    ("Previous connection", "prev"),
    ("Next connection", "next"),
    ("Disconnect", "disconnect"),
    ("Reconnect", "reconnect"),
    ("Close connection", "close"),
    ("Input history", "history"),
    ("Hide next input", "hide"),
    ("Color", "theme <cyan|green|magenta|blue>"),
    ("Toggle status", "status"),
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
        "settings logging" | "settings history" => 2,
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
            "menu" | "worlds" | "help" | "quit" => self.action(command)?,
            "history" | "hide" | "prev" | "next" => {
                self.current()?;
                self.action(command)?
            }
            "disconnect" | "reconnect" | "close" => {
                self.current()?;
                self.choose(Choice::Confirm(Box::new(Choice::Action(command.into()))))?
            }
            "status" => self.action("Toggle status")?,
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
                let ids = parse_command(args).map_err(|e| e.to_string())?;
                let profile = profiles::list(&self.store)
                    .into_iter()
                    .map(|(_, p)| p)
                    .find(|p| {
                        (1..=2).contains(&ids.len())
                            && p.world.id == ids[0]
                            && p.character.as_ref().map(|c| &c.id) == ids.get(1)
                    })
                    .ok_or("Unknown world or character. Use /connect <world-id> [character-id]")?;
                self.request_open(profile)?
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
            "character password" => {
                self.choose(Choice::Form(label, template))?;
                if !args.is_empty() {
                    self.notice =
                        "Inline arguments discarded. Enter details in the masked form.".into()
                }
            }
            _ => {
                if panes::MENU.contains(&(label, template)) {
                    self.current()?;
                }
                if !template.contains('<') {
                    return self.choose(Choice::Form(label, template));
                }
                if parse_command(args).map_err(|e| e.to_string())?.len() < required(template) {
                    self.choose(Choice::Form(label, template))?;
                    if !args.is_empty() {
                        self.overlay
                            .as_mut()
                            .unwrap()
                            .edit
                            .set_text(format!("{args} "));
                    }
                } else {
                    self.run_form(label, template, args)?
                }
            }
        }
        Ok(())
    }

    pub(super) fn run_form(
        &mut self,
        label: &str,
        template: &'static str,
        args: &str,
    ) -> Result<()> {
        let run = Choice::Run(template, format!("{} {args}", name(template)));
        if destructive(label) || name(template) == "character password" {
            let title = if name(template) == "character password" {
                "Save plaintext password on disk?"
            } else {
                "Confirm change?"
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
