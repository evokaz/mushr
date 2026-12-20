//! Selection of the visible text in a pane, using terminal cell coordinates.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug)]
struct Glyph {
    text: String,
    style: String,
    start: usize,
    width: usize,
}

#[derive(Clone, Debug)]
struct Row {
    raw: String,
    glyphs: std::cell::OnceCell<Vec<Glyph>>,
}

impl Row {
    fn glyphs(&self) -> &[Glyph] {
        self.glyphs.get_or_init(|| {
            let mut parser = crate::ansi::Parser::default();
            parser.feed(self.raw.as_bytes());
            let cells = parser.partial();
            let plain: String = cells.iter().map(|c| c.ch).collect();
            let mut index = 0;
            let mut column = 0;
            plain
                .graphemes(true)
                .filter_map(|g| {
                    let style = cells[index].style.to_string();
                    index += g.chars().count();
                    let width = g.width();
                    if width == 0 {
                        return None;
                    }
                    let glyph = Glyph {
                        text: g.into(),
                        style,
                        start: column,
                        width,
                    };
                    column += width;
                    Some(glyph)
                })
                .collect()
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Selection {
    rows: Vec<Row>,
    pub(super) separator_row: Option<usize>,
    anchor: (usize, usize),
    cursor: (usize, usize),
    linewise: bool,
    selecting: bool,
}

impl Selection {
    pub(super) fn new(rows: Vec<String>, x: usize, y: usize) -> Self {
        let rows = rows
            .into_iter()
            .map(|raw| Row {
                raw,
                glyphs: Default::default(),
            })
            .collect();
        let mut selection = Self {
            rows,
            separator_row: None,
            anchor: (0, 0),
            cursor: (0, 0),
            linewise: false,
            selecting: false,
        };
        selection.cursor = selection.clamp(x, y);
        selection.anchor = selection.cursor;
        selection
    }

    fn clamp(&self, x: usize, y: usize) -> (usize, usize) {
        let y = y.min(self.rows.len().saturating_sub(1));
        let x = self
            .rows
            .get(y)
            .and_then(|row| {
                row.glyphs()
                    .iter()
                    .find(|g| x < g.start + g.width)
                    .or_else(|| row.glyphs().last())
            })
            .map_or(0, |g| g.start);
        (x, y)
    }

    pub(super) fn point(&mut self, x: usize, y: usize) {
        self.selecting = true;
        self.cursor = self.clamp(x, y);
    }

    pub(super) fn reset(&mut self, x: usize, y: usize) {
        self.cursor = self.clamp(x, y);
        self.anchor = self.cursor;
        self.selecting = false;
        self.linewise = false;
    }

    pub(super) fn cursor_row(&self) -> usize {
        self.cursor.1
    }

    pub(super) fn selecting(&self) -> bool {
        self.selecting
    }

    fn bounds(&self) -> ((usize, usize), (usize, usize)) {
        let a = (self.anchor.1, self.anchor.0);
        let b = (self.cursor.1, self.cursor.0);
        if a <= b { (a, b) } else { (b, a) }
    }

    fn selected(&self, row: usize, glyph: &Glyph) -> bool {
        if !self.selecting {
            return false;
        }
        let (start, end) = self.bounds();
        if self.linewise {
            return row >= start.0 && row <= end.0;
        }
        (row, glyph.start) >= start && (row, glyph.start) <= end
    }

    pub(super) fn text(&self) -> String {
        if !self.selecting {
            return String::new();
        }
        let (start, end) = self.bounds();
        self.rows
            .iter()
            .enumerate()
            .filter(|(i, _)| *i >= start.0 && *i <= end.0 && Some(*i) != self.separator_row)
            .map(|(i, row)| {
                let row = row.glyphs();
                let content_end = row
                    .iter()
                    .rposition(|g| !g.text.chars().all(char::is_whitespace));
                row.iter()
                    .enumerate()
                    .filter(|(index, g)| {
                        content_end.is_some_and(|end| *index <= end) && self.selected(i, g)
                    })
                    .map(|(_, g)| g.text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn render(&self, start: usize, height: usize) -> Vec<String> {
        self.rows
            .iter()
            .enumerate()
            .skip(start)
            .take(height)
            .map(|(i, row)| {
                let mut out = String::new();
                let mut previous: Option<(&str, bool, bool)> = None;
                for glyph in row.glyphs() {
                    let state = (
                        glyph.style.as_str(),
                        self.selected(i, glyph),
                        i == self.cursor.1 && glyph.start == self.cursor.0,
                    );
                    if previous != Some(state) {
                        out.push_str("\x1b[0m");
                        out.push_str(state.0);
                        if state.2 {
                            out.push_str("\x1b[4;1m");
                        }
                        if state.1 || state.2 {
                            out.push_str("\x1b[7m");
                        }
                        previous = Some(state);
                    }
                    out.push_str(&glyph.text);
                }
                if previous.is_some() {
                    out.push_str("\x1b[0m");
                }
                out
            })
            .collect()
    }

    fn move_to(&mut self, x: usize, y: usize) {
        self.cursor = self.clamp(x, y);
    }

    pub(super) fn motion(&mut self, key: &str, height: usize) {
        if self.rows.is_empty() {
            return;
        }
        let (x, y) = self.cursor;
        let last = self.rows.len().saturating_sub(1);
        let row = self.rows.get(y);
        let prev = || {
            row.and_then(|r| r.glyphs().iter().rev().find(|g| g.start < x))
                .map_or(0, |g| g.start)
        };
        let next = || {
            row.and_then(|r| r.glyphs().iter().find(|g| g.start > x))
                .map_or(x, |g| g.start)
        };
        let target = match key {
            "h" | "left" => (prev(), y),
            "l" | "right" => (next(), y),
            "j" | "down" => (x, y.saturating_add(1).min(last)),
            "k" | "up" => (x, y.saturating_sub(1)),
            "home" | "0" => (0, y),
            "end" | "$" => (
                row.and_then(|r| {
                    r.glyphs()
                        .iter()
                        .rev()
                        .find(|g| !g.text.chars().all(char::is_whitespace))
                })
                .map_or(0, |g| g.start),
                y,
            ),
            "g" => (x, 0),
            "G" => (x, last),
            "pageup" => (x, y.saturating_sub(height.max(1))),
            "pagedown" => (x, y.saturating_add(height.max(1)).min(last)),
            "V" => {
                if !self.selecting {
                    self.anchor = self.cursor;
                    self.selecting = true;
                    self.linewise = true;
                } else {
                    self.linewise = !self.linewise;
                }
                return;
            }
            "v" => {
                self.selecting = true;
                self.linewise = false;
                self.anchor = self.cursor;
                return;
            }
            "w" | "b" => {
                let mut row_index = y;
                let mut col = x;
                let is_space = |g: &Glyph| g.text.chars().all(char::is_whitespace);
                if key == "w" {
                    let mut skipping_word = true;
                    loop {
                        let glyphs = self.rows[row_index].glyphs();
                        for g in glyphs.iter().filter(|g| g.start >= col) {
                            if skipping_word && is_space(g) {
                                skipping_word = false;
                            }
                            if !skipping_word && !is_space(g) {
                                return self.move_to(g.start, row_index);
                            }
                        }
                        if row_index == last {
                            break;
                        }
                        row_index += 1;
                        col = 0;
                        if skipping_word {
                            skipping_word = false;
                        }
                    }
                    (usize::MAX, last)
                } else {
                    let mut found = None;
                    loop {
                        let glyphs = self.rows[row_index].glyphs();
                        for g in glyphs.iter().rev().filter(|g| g.start < col) {
                            if is_space(g) {
                                if let Some(start) = found {
                                    return self.move_to(start, row_index);
                                }
                            } else {
                                found = Some(g.start);
                            }
                        }
                        if let Some(start) = found {
                            return self.move_to(start, row_index);
                        }
                        if row_index == 0 {
                            break;
                        }
                        row_index -= 1;
                        col = usize::MAX;
                    }
                    (0, 0)
                }
            }
            _ => return,
        };
        self.cursor = self.clamp(target.0, target.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_moves_before_selection_and_scrolls_by_pages() {
        let mut s = Selection::new(
            vec![
                "first".into(),
                "second".into(),
                "third".into(),
                "fourth".into(),
            ],
            0,
            3,
        );
        assert!(!s.selecting());
        assert_eq!(s.text(), "");
        assert!(s.render(3, 1)[0].contains("\x1b[4;1m"));
        s.motion("pageup", 2);
        assert_eq!(s.cursor_row(), 1);
        assert!(!s.selecting());
        s.motion("v", 2);
        s.motion("pagedown", 2);
        assert_eq!(s.text(), "second\nthird\nf");
        s.reset(1, 0);
        assert!(!s.selecting());
        assert_eq!(s.text(), "");
    }

    #[test]
    fn word_motion_crosses_rows_without_selecting() {
        let mut s = Selection::new(vec!["one two  ".into(), "three  ".into()], 0, 0);
        s.motion("w", 2);
        s.motion("w", 2);
        assert_eq!(s.cursor_row(), 1);
        assert!(!s.selecting());
        s.motion("b", 2);
        assert_eq!(s.cursor_row(), 0);
        s.motion("v", 2);
        assert_eq!(s.text(), "t");
    }

    #[test]
    fn selects_in_both_directions_with_wide_glyphs() {
        let mut s = Selection::new(vec!["\x1b[31ma界b  \x1b[0m".into(), "next  ".into()], 2, 0);
        s.point(0, 1);
        assert_eq!(s.text(), "界b\nn");
        assert!(s.render(0, 1)[0].contains("\x1b[7m界"));
        s.point(0, 0);
        assert_eq!(s.text(), "a界");
    }
    #[test]
    fn keyboard_line_and_word_motion() {
        let mut s = Selection::new(vec!["one two  ".into(), "three    ".into()], 0, 0);
        s.motion("v", 2);
        s.motion("w", 2);
        assert_eq!(s.text(), "one t");
        s.motion("V", 2);
        s.motion("j", 2);
        assert_eq!(s.text(), "one two\nthree");
        s.motion("v", 2);
        assert_eq!(s.text(), "e");
    }
}
