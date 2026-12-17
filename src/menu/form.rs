use super::*;

pub(super) struct Form {
    template: &'static str,
    fields: Vec<(&'static str, InputBuffer)>,
    focus: usize,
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
        }
    }

    fn start(&self, height: usize) -> usize {
        (self.focus + 1).saturating_sub(height - 4)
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
                    padded(label, label_width)
                );
                let mask =
                    self.template.starts_with("character password ") && i + 1 == self.fields.len();
                let (line, col) = input_row(editor, &prefix, mask, width);
                if selected {
                    cursor = Some((col, y));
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
        let o = self.overlay.as_mut().unwrap();
        let form = o.fields.as_mut().unwrap();
        if !form.key(key, height) {
            return Ok(());
        }
        let values = form
            .fields
            .iter()
            .map(|(_, editor)| editor.text())
            .collect::<Vec<_>>();
        let template = form.template;
        let command = fields::command(template, &values)?;
        let run = Choice::Run(template, command);
        if destructive(&o.title) || template.starts_with("character password ") {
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
