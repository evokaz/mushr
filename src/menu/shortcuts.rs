use super::*;
use controls::ACTIONS;

#[derive(Default)]
pub(super) struct Editor {
    slot: usize,
    mode: Mode,
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Capture,
    Confirm {
        key: String,
        owner: String,
    },
}

fn label(action: &str) -> &str {
    match action {
        "help" => "Keyboard shortcuts",
        "menu" => "Main menu",
        "worlds" => "Saved worlds",
        "history" => "Command history",
        "split" => "Split pane",
        "nextpane" => "Next pane",
        "prev" => "Previous connection",
        "next" => "Next connection",
        "quit" => "Quit",
        "quick" => "Quick connect",
        "hide" => "Hide input",
        "up" => "Up / older command",
        "down" => "Down / newer command",
        "left" => "Move left",
        "right" => "Move right",
        "home" => "Start of line",
        "end" => "End of line",
        "wordleft" => "Previous word",
        "wordright" => "Next word",
        "delete" => "Delete",
        "backspace" => "Backspace",
        "enter" => "Submit / select",
        "esc" => "Cancel / back",
        "tab" => "Tab / complete",
        "pageup" => "Scroll up",
        "pagedown" => "Scroll down",
        "live" => "Return to live output",
        "interrupt" => "Interrupt / quit",
        "copy-mode" => "Copy pane text",
        _ => action,
    }
}

fn display_action(action: &str) -> String {
    match action.strip_prefix("select") {
        Some(n) => format!("Connection {n}"),
        None => label(action).into(),
    }
}

pub(super) fn display_key(key: &str) -> String {
    if key == "live" {
        return "Ctrl+End".into();
    }
    key.split('-')
        .map(|part| {
            let mut name = part.to_owned();
            name[..1].make_ascii_uppercase();
            name
        })
        .collect::<Vec<_>>()
        .join("+")
}

// Keep drawing and mouse hit testing on the same cell boundaries.
struct Columns {
    primary: usize,
    secondary: usize,
    width: usize,
}

impl Columns {
    fn new(width: usize) -> Self {
        let action = (width * 9 / 20).min(30);
        Self {
            primary: action + 1,
            secondary: (width + action) / 2 + 1,
            width,
        }
    }

    fn row(&self, action: &str, primary: &str, secondary: &str, active: Option<usize>) -> String {
        let cell = |text: &str, width: usize, slot| {
            let text = padded(&format!(" {text}"), width);
            if active == Some(slot) {
                format!("\x1b[7m{text}\x1b[0m")
            } else {
                text
            }
        };
        format!(
            "{}│{}│{}",
            padded(action, self.primary - 1),
            cell(primary, self.secondary - self.primary - 1, 0),
            cell(secondary, self.width - self.secondary, 1)
        )
    }
}

impl App {
    // Use physical navigation keys here so the editor remains usable while
    // changing the keys that normally control menus.
    pub(super) fn shortcut_key(&mut self, input: Key) -> Result<()> {
        let height = self.size.1 as usize;
        let capacity = height.saturating_sub(5).max(1);
        let page = self.overlay.as_mut().unwrap();
        let start = page.offset(capacity);
        let editor = page.shortcuts.as_mut().unwrap();
        let action = ACTIONS[page.index];
        let keys = self.controls.keys_for_action(action);
        let old = keys.get(editor.slot).map(String::as_str);
        let assign_escape = matches!(input, Key::Text('e'));
        let token = match input {
            Key::Shortcut(k) | Key::Action(k) => k,
            Key::Text('e') if matches!(editor.mode, Mode::Capture) => "esc".into(),
            Key::Text('+') if matches!(editor.mode, Mode::Browse) => "+".into(),
            Key::Mouse(x, y, button, false) if matches!(editor.mode, Mode::Browse) => {
                match button {
                    64 => "up".into(),
                    65 => "down".into(),
                    0 if (3..3 + capacity).contains(&y) && start + y - 3 < ACTIONS.len() => {
                        page.index = start + y - 3;
                        let columns = Columns::new(self.size.0 as usize);
                        let count = self.controls.keys_for_action(ACTIONS[page.index]).len();
                        editor.slot = if x >= columns.secondary && count > 0 {
                            if ACTIONS[page.index] == action {
                                editor.slot.max(1).min(count.max(2) - 1)
                            } else {
                                1
                            }
                        } else {
                            0
                        };
                        if x >= columns.primary {
                            editor.mode = Mode::Capture;
                        }
                        return Ok(());
                    }
                    _ => return Ok(()),
                }
            }
            Key::Text(_) | Key::Paste(_) if matches!(editor.mode, Mode::Capture) => {
                return Err("Use a function key, navigation key, Ctrl or Alt combination".into());
            }
            _ => return Ok(()),
        };
        if token == "esc" && !assign_escape {
            if matches!(editor.mode, Mode::Browse) {
                return self.choose(Choice::Back);
            }
            editor.slot = editor.slot.min(keys.len().max(2) - 1);
            editor.mode = Mode::Browse;
            return Ok(());
        }
        let new = match &editor.mode {
            Mode::Browse => {
                let last = ACTIONS.len() - 1;
                match token.as_str() {
                    "up" => page.index = (page.index + last) % ACTIONS.len(),
                    "down" => page.index = (page.index + 1) % ACTIONS.len(),
                    "pageup" => page.index = page.index.saturating_sub(capacity),
                    "pagedown" => page.index = (page.index + capacity).min(last),
                    "home" => page.index = 0,
                    "end" => page.index = last,
                    "left" | "right" if !keys.is_empty() => {
                        let slots = keys.len().max(2);
                        let step = if token == "left" { slots - 1 } else { 1 };
                        editor.slot = (editor.slot + step) % slots;
                        return Ok(());
                    }
                    "enter" | "+" => {
                        if token == "+" {
                            editor.slot = keys.len();
                        }
                        editor.mode = Mode::Capture;
                        return Ok(());
                    }
                    "delete" | "backspace" if old.is_some() => {
                        self.controls.remap(action, old, None)?;
                        self.notice = format!("Cleared {}", display_key(old.unwrap()));
                        editor.slot = 0;
                    }
                    _ => return Ok(()),
                }
                let count = self.controls.keys_for_action(ACTIONS[page.index]).len();
                editor.slot = editor.slot.min(usize::from(count > 0));
                return Ok(());
            }
            Mode::Capture => {
                if let Some(owner) = self.controls.binding(&token) {
                    if owner == action {
                        editor.slot = keys.iter().position(|k| k == &token).unwrap_or(0);
                        editor.mode = Mode::Browse;
                        return Err("Already assigned to this action".into());
                    }
                    editor.mode = Mode::Confirm {
                        key: token,
                        owner: display_action(owner),
                    };
                    return Ok(());
                }
                token
            }
            Mode::Confirm { key, .. } if token == "enter" => key.clone(),
            Mode::Confirm { .. } => return Ok(()),
        };
        editor.mode = Mode::Browse;
        editor.slot = editor.slot.min(keys.len().max(2) - 1);
        self.controls.remap(action, old, Some(&new))?;
        editor.slot = self
            .controls
            .keys_for_action(action)
            .iter()
            .position(|k| k == &new)
            .unwrap_or(0);
        self.notice = format!(
            "{} assigned to {}",
            display_key(&new),
            display_action(action)
        );
        Ok(())
    }

    pub(super) fn draw_shortcuts(
        &self,
        page: &Overlay,
        editor: &Editor,
        rows: &mut [String],
        accent: &str,
    ) -> String {
        let w = self.size.0 as usize;
        let h = rows.len();
        let capacity = h - 5;
        let start = page.offset(capacity);
        let columns = Columns::new(w);
        let title = format!(
            "  Keyboard shortcuts    {} / {}",
            page.index + 1,
            ACTIONS.len()
        );
        rows[1] = format!("{accent}{}\x1b[0m", clip(&title, w));
        let headings = if w >= 38 {
            ("Primary", "Secondary")
        } else {
            ("1st", "2nd")
        };
        let header = columns.row("   Action", headings.0, headings.1, None);
        rows[2] = format!("{accent}{header}\x1b[0m");
        for (i, action) in ACTIONS.iter().enumerate().skip(start).take(capacity) {
            let selected = i == page.index;
            let keys = self.controls.keys_for_action(action);
            let slot = if selected { editor.slot } else { 0 };
            let name = format!(
                " {} {}",
                if selected { "›" } else { " " },
                display_action(action)
            );
            let key_at = |index: usize| {
                if selected && slot == index && !matches!(editor.mode, Mode::Browse) {
                    return match &editor.mode {
                        Mode::Confirm { key, .. } => display_key(key),
                        _ => "Press key…".into(),
                    };
                }
                keys.get(index)
                    .map(|key| display_key(key))
                    .unwrap_or_else(|| "—".into())
            };
            let primary = key_at(0);
            let mut secondary = key_at(slot.max(1));
            if keys.len() > 2 && slot < keys.len() {
                secondary.push_str(&format!("  {}/{}", slot.max(1), keys.len() - 1));
            }
            rows[3 + i - start] =
                columns.row(&name, &primary, &secondary, selected.then_some(slot.min(1)));
        }
        let action = display_action(ACTIONS[page.index]);
        let (status, hint) = match &editor.mode {
            Mode::Browse => (
                "  ↑ ↓  Select action    ← →  Select key".to_owned(),
                "  Enter  Change    +  Add    Del  Clear    Esc  Back",
            ),
            Mode::Capture => (
                format!(
                    "  Press a key for {action} ({})",
                    if editor.slot == 0 {
                        "primary"
                    } else {
                        "secondary"
                    }
                ),
                "  Esc  Cancel    e  Assign Esc    F1–F12, navigation, Ctrl or Alt",
            ),
            Mode::Confirm { key, owner, .. } => (
                format!("  Move {} from {owner} to {action}?", display_key(key)),
                "  Enter  Move key    Esc  Cancel",
            ),
        };
        rows[h - 1] = clip(hint, w);
        status
    }
}
