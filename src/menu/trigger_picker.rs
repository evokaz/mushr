use super::*;

const KINDS: &[(&str, &str)] = &[
    (
        "Move to pane",
        "Hide in the main output and send the line to a pane",
    ),
    (
        "Copy to pane",
        "Keep the line in the main output and copy it to a pane",
    ),
    ("Highlight match", "Change the color of the matched text"),
    ("Bell", "Ring the terminal bell"),
    ("Activity", "Mark the session as having activity"),
    ("Hide", "Hide the line from the main output"),
    ("Align text", "Align the triggered line in its pane"),
    ("Border", "Draw a border around the triggered block"),
    ("Padding", "Set space around the triggered text"),
];
const SIDES: [&str; 4] = ["Top", "Right", "Bottom", "Left"];
const COLORS: &[&str] = &[
    "default",
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightblack",
    "brightred",
    "brightgreen",
    "brightyellow",
    "brightblue",
    "brightmagenta",
    "brightcyan",
    "brightwhite",
];

pub(super) struct TriggerPicker {
    pub(super) destinations: Vec<String>,
    entries: Vec<String>,
    settings: Vec<String>,
    selected: usize,
    step: Step,
}
enum Step {
    Actions,
    Pane {
        moving: bool,
        input: InputBuffer,
    },
    Foreground,
    Background {
        foreground: String,
    },
    Alignment,
    Padding {
        values: [u16; 4],
    },
    PaddingValue {
        values: [u16; 4],
        side: usize,
        input: InputBuffer,
    },
}
impl TriggerPicker {
    pub(super) fn new(source: &str) -> Result<Self> {
        let words = mushr::automation::parse_command(source).map_err(|e| e.to_string())?;
        let (settings, entries): (Vec<_>, Vec<_>) = words.into_iter().partition(|word| {
            matches!(
                word.split_once('=').map(|p| p.0),
                Some("case" | "priority" | "enabled" | "suppress")
            )
        });
        let selected = entries.len();
        Ok(Self {
            destinations: Vec::new(),
            entries,
            settings,
            selected,
            step: Step::Actions,
        })
    }
    fn count(&self) -> usize {
        match self.step {
            Step::Actions => self.entries.len() + KINDS.len() + 1,
            Step::Pane { .. } => 1,
            Step::Foreground | Step::Background { .. } => COLORS.len(),
            Step::Alignment => 3,
            Step::Padding { .. } => 5,
            Step::PaddingValue { .. } => 1,
        }
    }
    fn reset(&mut self, step: Step) {
        self.step = step;
        self.selected = if matches!(self.step, Step::Actions) {
            self.entries.len()
        } else {
            0
        };
    }
    pub(super) fn key(&mut self, key: Key) -> Option<bool> {
        if let Step::Pane { input, .. } = &mut self.step
            && let Key::Action(a) = &key
            && matches!(a.as_str(), "up" | "down")
            && !self.destinations.is_empty()
        {
            let count = self.destinations.len();
            let current = self
                .destinations
                .iter()
                .position(|name| name == input.text());
            let next = if a == "down" {
                current.map_or(0, |i| (i + 1) % count)
            } else {
                (current.unwrap_or(0) + count - 1) % count
            };
            input.set_text(&self.destinations[next]);
            return None;
        }
        match key {
            Key::Action(a) if a == "esc" => {
                if matches!(self.step, Step::Actions) {
                    return Some(false);
                }
                if let Step::PaddingValue { values, side, .. } = &self.step {
                    let (values, side) = (*values, *side);
                    self.reset(Step::Padding { values });
                    self.selected = side;
                } else {
                    self.reset(Step::Actions);
                }
            }
            Key::Action(a)
                if matches!(a.as_str(), "up" | "left")
                    && !matches!(self.step, Step::Pane { .. } | Step::PaddingValue { .. }) =>
            {
                self.selected = (self.selected + self.count() - 1) % self.count();
            }
            Key::Action(a)
                if matches!(a.as_str(), "down" | "right" | "tab")
                    && !matches!(self.step, Step::Pane { .. } | Step::PaddingValue { .. }) =>
            {
                self.selected = (self.selected + 1) % self.count();
            }
            Key::Action(a)
                if matches!(a.as_str(), "delete" | "backspace")
                    && matches!(self.step, Step::Actions) =>
            {
                if self.selected < self.entries.len() {
                    self.entries.remove(self.selected);
                    self.selected = self.selected.min(self.count() - 1);
                }
            }
            Key::Action(a) if a == "enter" => {
                match &self.step {
                    Step::Actions => {
                        let n = self.entries.len();
                        if self.selected < n {
                            return None;
                        }
                        let kind = self.selected - n;
                        if kind == KINDS.len() {
                            return Some(true);
                        }
                        match kind {
                            0 | 1 => self.reset(Step::Pane {
                                moving: kind == 0,
                                input: InputBuffer::new(),
                            }),
                            2 => self.reset(Step::Foreground),
                            6 => self.reset(Step::Alignment),
                            8 => {
                                let values = self
                                    .entries
                                    .iter()
                                    .find_map(|entry| {
                                        let raw = entry
                                            .strip_prefix("padding:")
                                            .or_else(|| entry.strip_prefix("padding="))?;
                                        let p =
                                            raw.parse::<mushr::automation::TextPadding>().ok()?;
                                        Some([p.top, p.right, p.bottom, p.left])
                                    })
                                    .unwrap_or([0; 4]);
                                self.reset(Step::Padding { values });
                            }
                            3 | 4 | 5 | 7 => {
                                let token = match kind {
                                    3 => "bell",
                                    4 => "activity",
                                    5 => "hide",
                                    _ => "border",
                                }
                                .to_owned();
                                if !self.entries.contains(&token) {
                                    self.entries.push(token);
                                }
                            }
                            _ => {}
                        }
                    }
                    Step::Pane { moving, input } => {
                        let name = input.text().trim();
                        if name.is_empty() || name == "main" {
                            return None;
                        }
                        self.entries
                            .push(format!("{}:{name}", if *moving { "move" } else { "copy" }));
                        self.reset(Step::Actions);
                        return None;
                    }
                    Step::Foreground => {
                        self.reset(Step::Background {
                            foreground: COLORS[self.selected].into(),
                        });
                        return None;
                    }
                    Step::Background { foreground } => {
                        let bg = COLORS[self.selected];
                        let value = if bg == "default" {
                            format!("highlight:{foreground}")
                        } else {
                            format!("highlight:{foreground},{bg}")
                        };
                        self.entries.retain(|entry| {
                            !entry.starts_with("highlight:") && !entry.starts_with("highlight=")
                        });
                        self.entries.push(value);
                        self.reset(Step::Actions);
                        return None;
                    }
                    Step::Alignment => {
                        self.entries.retain(|entry| {
                            !entry.starts_with("align:") && !entry.starts_with("align=")
                        });
                        self.entries.push(format!(
                            "align:{}",
                            ["left", "center", "right"][self.selected]
                        ));
                        self.reset(Step::Actions);
                        return None;
                    }
                    Step::Padding { values } => {
                        let values = *values;
                        if self.selected == 4 {
                            self.entries.retain(|entry| {
                                !entry.starts_with("padding:") && !entry.starts_with("padding=")
                            });
                            self.entries.push(format!(
                                "padding:{},{},{},{}",
                                values[0], values[1], values[2], values[3]
                            ));
                            self.reset(Step::Actions);
                        } else {
                            let side = self.selected;
                            let mut input = InputBuffer::new();
                            input.set_text(&values[side].to_string());
                            self.reset(Step::PaddingValue {
                                values,
                                side,
                                input,
                            });
                        }
                        return None;
                    }
                    Step::PaddingValue {
                        values,
                        side,
                        input,
                    } => {
                        let Ok(value) = input.text().trim().parse::<u16>() else {
                            return None;
                        };
                        let (mut values, side) = (*values, *side);
                        values[side] = value;
                        self.reset(Step::Padding { values });
                        self.selected = side;
                        return None;
                    }
                }
                if matches!(self.step, Step::Actions) {
                    self.selected = self.entries.len();
                }
            }
            other => {
                if let Step::Pane { input, .. } | Step::PaddingValue { input, .. } = &mut self.step
                {
                    edit(input, other);
                }
            }
        }
        None
    }
    pub(super) fn value(&self) -> String {
        self.entries
            .iter()
            .chain(self.settings.iter())
            .map(|s| {
                if s.chars().any(char::is_whitespace)
                    || s.contains('"')
                    || s.contains('\\')
                    || s.contains('\'')
                {
                    quoted(s)
                } else {
                    s.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub(super) fn hint(&self) -> String {
        match &self.step {
            Step::Actions if self.selected < self.entries.len() => {
                " Delete removes this action".into()
            }
            Step::Actions => format!(
                " {}",
                KINDS
                    .get(self.selected - self.entries.len())
                    .map_or("Return to the trigger form", |(_, desc)| *desc)
            ),
            Step::Pane { input, .. } if input.text().trim() == "main" => {
                " Choose a destination other than main".into()
            }
            Step::Pane { .. } if !self.destinations.is_empty() => {
                " Type a new pane name or use ↑ ↓ to choose an existing pane".into()
            }
            Step::Pane { .. } => " Type a name. The pane opens on the first match.".into(),
            Step::Foreground => " Choose a color for the matched text".into(),
            Step::Background { foreground } => {
                format!(" Text color is {foreground}. Choose a background or keep default.")
            }
            Step::Alignment => " Position the entire message within the pane".into(),
            Step::Padding { .. } => " Choose a side to edit or apply the padding".into(),
            Step::PaddingValue { .. } => " Enter a whole number from 0 to 65535".into(),
        }
    }
    pub(super) fn draw(
        &self,
        rows: &mut [String],
        width: usize,
        accent: &str,
    ) -> Option<(usize, usize)> {
        let last = rows.len() - 1;
        rows[last] = clip(
            match self.step {
                Step::Actions => " ↑ ↓ Select   Enter Add or finish   Delete Remove   Esc Cancel",
                Step::Pane { .. } => " Enter Use pane   Esc Back",
                Step::PaddingValue { .. } => " Enter Save value   Esc Back",
                _ => " ↑ ↓ Select   Enter Choose   Esc Back",
            },
            width,
        );
        if let Step::Pane { input, moving } = &self.step {
            let title = if *moving {
                "  Move to pane"
            } else {
                "  Copy to pane"
            };
            rows[1] = format!("{accent}{}\x1b[0m", clip(title, width));
            let prefix = clip("  Pane name   ", width.saturating_sub(1));
            let (line, col) = input_row(input, &prefix, false, width);
            rows[2] = format!("\x1b[7m{}\x1b[0m", padded(&line, width));
            return Some((col, 2));
        }
        if let Step::PaddingValue { side, input, .. } = &self.step {
            rows[1] = format!(
                "{accent}{}\x1b[0m",
                clip(&format!("  {} padding", SIDES[*side]), width)
            );
            let prefix = clip("  Amount   ", width.saturating_sub(1));
            let (line, col) = input_row(input, &prefix, false, width);
            rows[2] = format!("\x1b[7m{}\x1b[0m", padded(&line, width));
            return Some((col, 2));
        }
        let items: Vec<String> = match &self.step {
            Step::Actions => self
                .entries
                .iter()
                .map(|s| format!("Current   {s}"))
                .chain(KINDS.iter().map(|(name, _)| format!("Add   {name}")))
                .chain(std::iter::once("Done".into()))
                .collect(),
            Step::Pane { .. } => unreachable!(),
            Step::Foreground | Step::Background { .. } => {
                COLORS.iter().map(|s| s.to_string()).collect()
            }
            Step::Alignment => ["Left", "Center", "Right"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            Step::Padding { values } => SIDES
                .iter()
                .zip(values)
                .map(|(side, value)| format!("{side}   {value}"))
                .chain(std::iter::once("Apply".into()))
                .collect(),
            Step::PaddingValue { .. } => unreachable!(),
        };
        let title = match self.step {
            Step::Actions => "Trigger actions",
            Step::Pane { .. } => "Choose a destination",
            Step::Foreground => "Match foreground color",
            Step::Background { .. } => "Match background color",
            Step::Alignment => "Text alignment",
            Step::Padding { .. } => "Text padding",
            Step::PaddingValue { .. } => unreachable!(),
        };
        rows[1] = format!("{accent}{}\x1b[0m", clip(&format!("  {title}"), width));
        let capacity = rows.len().saturating_sub(5).max(1);
        let start = (self.selected + 1).saturating_sub(capacity);
        for (y, item) in items.iter().enumerate().skip(start).take(capacity) {
            let color = matches!(self.step, Step::Foreground | Step::Background { .. });
            let marker = if y == self.selected { "›" } else { " " };
            let swatch = if color { "■ " } else { "" };
            let mut line = clip(&format!("  {marker} {swatch}{item}"), width);
            if y == self.selected {
                line = padded(&line, width);
            }
            if color {
                let code = match y {
                    0 => 39,
                    1..=8 => 29 + y,
                    _ => 81 + y,
                };
                line = line.replacen(
                    '■',
                    &format!(
                        "\x1b[27;{code}m■\x1b[39m{}",
                        if y == self.selected { "\x1b[7m" } else { "" }
                    ),
                    1,
                );
            }
            rows[y - start + 2] = if y == self.selected {
                format!("\x1b[7m{line}\x1b[0m")
            } else {
                line
            };
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(name: &str) -> Key {
        Key::Action(name.into())
    }

    #[test]
    fn preserves_settings_and_quoted_destinations() {
        let picker =
            TriggerPicker::new("\"move:Chat Room\" bell case=insensitive priority=4 suppress=on")
                .unwrap();
        let words = mushr::automation::parse_command(&picker.value()).unwrap();
        assert_eq!(
            words,
            [
                "move:Chat Room",
                "bell",
                "case=insensitive",
                "priority=4",
                "suppress=on"
            ]
        );
        assert!(TriggerPicker::new("\"unfinished").is_err());
    }

    #[test]
    fn cycles_existing_panes_and_can_cancel_a_choice() {
        let mut picker = TriggerPicker::new("").unwrap();
        picker.destinations = vec!["Alerts".into(), "Chat Room".into()];
        picker.key(action("enter"));
        picker.key(action("down"));
        picker.key(action("esc"));
        assert!(picker.value().is_empty());
        picker.key(action("down"));
        picker.key(action("enter"));
        picker.key(action("up"));
        picker.key(action("enter"));
        assert_eq!(
            mushr::automation::parse_command(&picker.value()).unwrap(),
            ["copy:Chat Room"]
        );
    }

    #[test]
    fn chooses_pane_and_alignment_and_removes_action() {
        let mut picker = TriggerPicker::new("bell").unwrap();
        picker.key(action("up"));
        picker.key(action("delete")); // remove bell
        picker.key(action("enter")); // move
        picker.key(Key::Paste("Chat Room".into()));
        picker.key(action("enter"));
        assert_eq!(
            mushr::automation::parse_command(&picker.value()).unwrap(),
            ["move:Chat Room"]
        );
        for _ in 0..6 {
            picker.key(action("down"));
        }
        picker.key(action("enter")); // alignment
        picker.key(action("down"));
        picker.key(action("enter"));
        assert_eq!(
            mushr::automation::parse_command(&picker.value()).unwrap(),
            ["move:Chat Room", "align:center"]
        );
    }

    #[test]
    fn edits_individual_padding_sides_and_preserves_existing_values() {
        let mut picker = TriggerPicker::new("padding:1,2,3,4").unwrap();
        for _ in 0..8 {
            picker.key(action("down"));
        }
        picker.key(action("enter")); // padding
        picker.key(action("down"));
        picker.key(action("enter")); // right
        picker.key(action("backspace"));
        picker.key(Key::Paste("12".into()));
        picker.key(action("enter"));
        picker.key(action("esc")); // discard changes to action
        assert_eq!(picker.value(), "padding:1,2,3,4");
        for _ in 0..8 {
            picker.key(action("down"));
        }
        picker.key(action("enter"));
        picker.key(action("down"));
        picker.key(action("enter"));
        picker.key(action("backspace"));
        picker.key(Key::Paste("12".into()));
        picker.key(action("enter"));
        for _ in 0..3 {
            picker.key(action("down"));
        }
        picker.key(action("enter")); // apply
        assert_eq!(picker.value(), "padding:1,12,3,4");
    }
}
