use super::*;
use crate::layout::{LayoutNode, PaneRect, SplitSide};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) struct Drag {
    path: Vec<SplitSide>,
    rect: Rect,
    vertical: bool,
}
impl Panes {
    fn geometry(&self) -> (Vec<PaneRect>, Vec<Drag>) {
        self.geometry_for(self.last_width.get(), self.last_height.get())
    }
    fn geometry_for(&self, width: usize, height: usize) -> (Vec<PaneRect>, Vec<Drag>) {
        let area = Rect {
            x: 0,
            y: 0,
            width: width as u16,
            height: height as u16,
        };
        let mut panes = vec![];
        let mut bars = vec![];
        if let Some(root) = self.layout.root() {
            self.place(root, area, vec![], &mut panes, &mut bars)
        }
        (panes, bars)
    }
    fn place(
        &self,
        node: &LayoutNode,
        rect: Rect,
        path: Vec<SplitSide>,
        panes: &mut Vec<PaneRect>,
        bars: &mut Vec<Drag>,
    ) {
        match node {
            LayoutNode::Pane(id) => {
                if !self.hidden(id) {
                    panes.push(PaneRect {
                        pane: id.clone(),
                        rect,
                    })
                }
            }
            LayoutNode::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let vertical = *direction == SplitDirection::Vertical;
                let (length, min) = if vertical {
                    (rect.width, 10)
                } else {
                    (rect.height, 3)
                };
                let mut a = rect;
                let mut b = rect;
                let mut left = path.clone();
                left.push(SplitSide::First);
                let mut right = path.clone();
                right.push(SplitSide::Second);
                if first.pane_ids().all(|p| self.hidden(p))
                    || (length < min * 2 && second.contains(&self.active))
                {
                    return self.place(second, rect, right, panes, bars);
                }
                if second.pane_ids().all(|p| self.hidden(p)) || length < min * 2 {
                    return self.place(first, rect, left, panes, bars);
                }
                let pos = ((length as f32 * ratio).round() as u16).clamp(min, length - min);
                if vertical {
                    a.width = pos;
                    b.x += pos;
                    b.width -= pos
                } else {
                    a.height = pos;
                    b.y += pos;
                    b.height -= pos
                }
                bars.push(Drag {
                    path,
                    rect,
                    vertical,
                });
                self.place(first, a, left, panes, bars);
                self.place(second, b, right, panes, bars);
            }
        }
    }
    pub fn render(&self, width: usize, height: usize, partial: &[Cell]) -> Vec<String> {
        self.render_with_width(width, height, partial, 80)
    }
    pub fn render_with_width(
        &self,
        width: usize,
        height: usize,
        partial: &[Cell],
        output_width: usize,
    ) -> Vec<String> {
        self.render_with_commands(width, height, partial, output_width, None)
    }

    pub fn command_history_rect(&self, width: usize, height: usize) -> Option<Rect> {
        let mut r = self
            .geometry_for(width, height)
            .0
            .into_iter()
            .find(|p| p.pane == "main")?
            .rect;
        if r.height < 4 {
            return None;
        }
        let live = r.height / 2;
        r.y += live;
        r.height -= live;
        if r.x > 0 {
            r.x += 1;
            r.width -= 1;
        }
        Some(r)
    }

    pub fn render_with_commands(
        &self,
        width: usize,
        height: usize,
        partial: &[Cell],
        output_width: usize,
        commands: Option<(&str, &[&str], usize)>,
    ) -> Vec<String> {
        self.last_width.set(width);
        self.last_height.set(height);
        let mut rows = vec![String::new(); height];
        if width == 0 || height == 0 {
            return rows;
        }
        let (mut panes, _) = self.geometry();
        panes.sort_by_key(|p| p.rect.x);
        for PaneRect { pane, rect } in panes {
            let w = rect.width as usize - usize::from(rect.x > 0);
            let h = rect.height as usize;
            let mut output = vec![String::new(); h];
            let h = if pane == "main"
                && h >= 4
                && let Some((title, items, selected)) = commands
            {
                let live = h / 2;
                output[live] = header(title, w, true);
                for (i, item) in items.iter().take(h - live - 1).enumerate() {
                    let mark = if i == selected { "›" } else { " " };
                    output[live + 1 + i] = styled_row(
                        &format!(" {mark} {item}"),
                        w,
                        if i == selected { "\x1b[7m" } else { "" },
                    );
                }
                live
            } else {
                h
            };
            let scroll = self.scrollback(&pane);
            let offset = scroll.map_or(0, Scrollback::offset);
            let name = self.title(&pane).unwrap_or(&pane);
            let count = self.unread(&pane);
            let title = format!(
                " {}{}{}",
                name,
                if count > 0 {
                    format!(" • {count}")
                } else {
                    String::new()
                },
                if offset > 0 {
                    format!(" ↑{offset}")
                } else {
                    String::new()
                }
            );
            let focused = commands.is_none() && self.active == pane;
            output[0] = header(&title, w, focused);
            if let Some(lines) = scroll {
                let split = self.history_views.contains(&pane) && h >= 5;
                let historical = if split { (h - 2) / 2 } else { h - 1 };
                let limit = (pane == "main").then_some(output_width.max(2).min(w));
                let prompt = if pane == "main" { partial } else { &[] };
                draw_lines(
                    &mut output[1..=historical],
                    lines,
                    offset,
                    w,
                    if offset == 0 && !split { prompt } else { &[] },
                    self.timestamps,
                    limit,
                );
                if split {
                    output[historical + 1] = header(" Live", w, false);
                    draw_lines(
                        &mut output[historical + 2..h],
                        lines,
                        0,
                        w,
                        prompt,
                        self.timestamps,
                        limit,
                    )
                }
            }
            for (i, s) in output.into_iter().enumerate() {
                let row = &mut rows[rect.y as usize + i];
                if rect.x > 0 {
                    row.push('│')
                }
                if s.is_empty() {
                    row.push_str(&" ".repeat(w))
                } else {
                    row.push_str(&s)
                }
            }
        }
        rows
    }
    pub fn mouse(&mut self, x: usize, y: usize, button: u16, release: bool) {
        if release {
            self.drag = None;
            return;
        }
        if button == 32 {
            if let Some(d) = &self.drag {
                let r = d.rect;
                let ratio = if d.vertical {
                    (x as f32 - r.x as f32) / r.width as f32
                } else {
                    (y as f32 - r.y as f32) / r.height as f32
                };
                let _ = self.layout.set_ratio(&d.path, ratio.clamp(0.05, 0.95));
            }
            return;
        }
        let (panes, bars) = self.geometry();
        if let Some(p) = panes.iter().find(|p| contains(p.rect, x, y)) {
            self.active = p.pane.clone();
            self.clear_unread(&p.pane);
            if button == 64 {
                self.scroll(3)
            } else if button == 65 {
                self.scroll(-3)
            } else if button == 0 {
                self.drag = bars.into_iter().rev().find(|d| {
                    let r = d.rect;
                    if !contains(r, x, y) {
                        return false;
                    }
                    let mut node = self.layout.root().unwrap();
                    for side in &d.path {
                        if let LayoutNode::Split { first, second, .. } = node {
                            node = if *side == SplitSide::First {
                                first
                            } else {
                                second
                            }
                        }
                    }
                    if let LayoutNode::Split { second, .. } = node {
                        let edge = panes
                            .iter()
                            .filter(|p| second.contains(&p.pane))
                            .map(|p| if d.vertical { p.rect.x } else { p.rect.y })
                            .min();
                        edge == Some(if d.vertical { x } else { y } as u16)
                    } else {
                        false
                    }
                });
            }
        }
    }
    pub fn scroll(&mut self, delta: i32) {
        if delta <= 0 {
            self.clear_unread(&self.active.clone());
        }
        if let Some(s) = self.scrollback_mut(&self.active.clone()) {
            match delta.cmp(&0) {
                std::cmp::Ordering::Greater => s.scroll_up(delta as usize),
                std::cmp::Ordering::Less => s.scroll_down(delta.unsigned_abs() as usize),
                _ => s.live(),
            }
        }
    }
    pub fn split_history(&mut self) {
        if !self.history_views.remove(&self.active) {
            self.history_views.insert(self.active.clone());
            if self
                .scrollback(&self.active)
                .is_some_and(|s| s.offset() == 0)
            {
                self.scroll(1)
            }
        }
    }
}
fn contains(r: Rect, x: usize, y: usize) -> bool {
    (r.x as usize..(r.x + r.width) as usize).contains(&x)
        && (r.y as usize..(r.y + r.height) as usize).contains(&y)
}
fn header(label: &str, w: usize, focused: bool) -> String {
    styled_row(label, w, if focused { "\x1b[7;1m" } else { "\x1b[2;7m" })
}
fn styled_row(label: &str, w: usize, style: &str) -> String {
    let mut s = style.to_owned();
    let mut left = w;
    for g in label.graphemes(true) {
        if g.chars().any(char::is_control) {
            continue;
        }
        if g.width() > left {
            break;
        }
        s.push_str(g);
        left -= g.width()
    }
    s.push_str(&" ".repeat(left));
    s.push_str("\x1b[0m");
    s
}
fn draw_lines(
    out: &mut [String],
    lines: &Scrollback<StyledLine>,
    offset: usize,
    w: usize,
    prompt: &[Cell],
    time: bool,
    limit: Option<usize>,
) {
    if out.is_empty() {
        return;
    }
    let mut end = out.len();
    if !prompt.is_empty() {
        append(out, &mut end, wrap(prompt, &[], w, limit, String::new()))
    }
    for line in lines
        .visible_at(out.len(), offset)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if end == 0 {
            break;
        }
        let mut parser = crate::ansi::Parser::default();
        parser.feed(line.raw.as_bytes());
        let prefix = if time && limit.unwrap_or(w) >= 12 {
            format!(
                "{:02}:{:02}:{:02} ",
                line.timestamp / 3600 % 24,
                line.timestamp / 60 % 60,
                line.timestamp % 60
            )
        } else {
            String::new()
        };
        append(
            out,
            &mut end,
            wrap(parser.partial(), &line.highlights, w, limit, prefix),
        )
    }
}
fn append(out: &mut [String], end: &mut usize, rows: Vec<String>) {
    for line in rows.into_iter().rev().take(*end) {
        *end -= 1;
        out[*end] = line
    }
}
fn wrap(
    cells: &[Cell],
    ranges: &[crate::routing::HighlightRange],
    w: usize,
    limit: Option<usize>,
    mut row: String,
) -> Vec<String> {
    let mut used = row.width();
    let mut rows = vec![];
    let mut style = String::new();
    let text: String = cells.iter().map(|c| c.ch).collect();
    let mut index = 0;
    let mut word_start = true;
    let columns = limit.unwrap_or(w);
    for (byte, g) in text.grapheme_indices(true) {
        let cell = &cells[index];
        index += g.chars().count();
        let cw = g.width();
        if cw > w {
            continue;
        }
        // Measure once per word. Keep original byte offsets for highlights.
        let space = g.chars().all(char::is_whitespace);
        let move_word = limit.is_some()
            && word_start
            && !space
            && used > 0
            && text[byte..]
                .split_whitespace()
                .next()
                .is_some_and(|word| word.width() > columns - used);
        word_start = space;
        if limit.is_some() && space && used == columns {
            continue;
        }
        if move_word || used + cw > columns {
            row.push_str("\x1b[0m");
            row.push_str(&" ".repeat(w - used));
            rows.push(std::mem::take(&mut row));
            used = 0;
            style.clear()
        }
        let next = ranges
            .iter()
            .find(|r| r.start <= byte && byte < r.end)
            .map(highlight_style)
            .unwrap_or_else(|| cell.style.to_string());
        if style != next {
            row.push_str("\x1b[0m");
            row.push_str(&next);
            style = next
        }
        row.push_str(g);
        used += cw;
    }
    row.push_str("\x1b[0m");
    row.push_str(&" ".repeat(w - used));
    rows.push(row);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{automation::strip_ansi, config::ConfigPaths};
    fn push(p: &mut Panes, text: &str) {
        p.line(
            text.chars()
                .map(|ch| Cell {
                    ch,
                    ..Default::default()
                })
                .collect(),
        );
    }
    #[test]
    fn docked_panes_share_rows_above_and_below_main() {
        let root = std::env::temp_dir().join(format!("mushr-render-rows-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        for name in ["Alpha", "Beta", "Gamma", "Delta"] {
            p.command(&format!("pane split v {name}")).unwrap();
        }
        for (name, edge) in [
            ("Alpha", "above"),
            ("Beta", "above"),
            ("Gamma", "below"),
            ("Delta", "below"),
        ] {
            p.command(&format!("pane dock {name} {edge}")).unwrap();
        }
        let rows = p.render(120, 40, &[]);
        let header = |rows: &[String], name: &str| {
            rows.iter()
                .enumerate()
                .find_map(|(y, row)| {
                    let plain = strip_ansi(row);
                    plain.find(name).map(|x| (x, y))
                })
                .unwrap()
        };
        let alpha = header(&rows, "Alpha");
        let beta = header(&rows, "Beta");
        let main = header(&rows, "main");
        let gamma = header(&rows, "Gamma");
        let delta = header(&rows, "Delta");
        assert_eq!(alpha.1, beta.1);
        assert_eq!(gamma.1, delta.1);
        assert_ne!(alpha.0, beta.0);
        assert_ne!(gamma.0, delta.0);
        assert!(alpha.1 < main.1 && main.1 < gamma.1);

        p.command("pane dock Beta below").unwrap();
        let rows = p.render(120, 40, &[]);
        let beta = header(&rows, "Beta");
        let gamma = header(&rows, "Gamma");
        let delta = header(&rows, "Delta");
        assert_eq!(beta.1, gamma.1);
        assert_eq!(gamma.1, delta.1);
        assert!(header(&rows, "Alpha").1 < header(&rows, "main").1);
        assert!(header(&rows, "main").1 < beta.1);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn commands_split_only_main_temporarily() {
        let root = std::env::temp_dir().join(format!("mushr-commands-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        push(&mut p, "latest");
        p.command("pane split v pages").unwrap();
        let before = p.render(80, 20, &[]);
        let rows = p.render_with_commands(
            80,
            20,
            &[],
            80,
            Some((" Command history  ·  Find  ", &["look", "north"], 1)),
        );
        assert!(rows[..10].join("").contains("latest"));
        assert!(rows[10].contains("Command history"));
        assert!(rows[12].contains("› north"));
        for (old, new) in before.iter().zip(&rows) {
            assert_eq!(
                old.split_once('│').unwrap().1,
                new.split_once('│').unwrap().1
            );
            assert_eq!(strip_ansi(new).width(), 80);
        }
        assert_eq!(p.render(80, 20, &[]), before);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn nested_drag_and_live_history() {
        let root = std::env::temp_dir().join(format!("mushr-render-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        p.command("pane split v pages").unwrap();
        p.command("pane move pages").unwrap();
        p.command("pane split h chat").unwrap();
        p.command("pane move main").unwrap();
        for i in 0..100 {
            push(&mut p, &format!("line {i}"))
        }
        p.scroll(8);
        p.split_history();
        let before = p.render(80, 24, &[]);
        p.mouse(40, 5, 0, false);
        p.mouse(50, 5, 32, false);
        p.mouse(50, 5, 0, true);
        push(&mut p, "latest");
        let after = p.render(80, 24, &[]);
        assert!(before.join("").contains("line 91"));
        assert!(after.join("").contains("line 91"));
        assert!(after.join("").contains("latest"));
        assert_eq!(strip_ansi(&after[1]).find('│'), Some(50));
        for row in p.render(14, 6, &[]) {
            assert_eq!(strip_ansi(&row).width(), 14)
        }
        std::fs::remove_dir_all(root).unwrap()
    }
    #[test]
    fn word_wrap_pads_to_pane_width() {
        let mut p = crate::ansi::Parser::default();
        p.feed(b"one two three abcdefg");
        let rows = wrap(p.partial(), &[], 9, Some(6), String::new());
        assert_eq!(
            rows.iter().map(|r| strip_ansi(r)).collect::<Vec<_>>(),
            [
                "one      ",
                "two      ",
                "three    ",
                "abcdef   ",
                "g        "
            ]
        );
    }
    #[test]
    fn wraps_unicode_and_preserves_styles() {
        let mut p = crate::ansi::Parser::default();
        p.feed("\x1b[34m1234界e\u{301}".as_bytes());
        let rows = wrap(p.partial(), &[], 5, Some(5), String::new());
        assert_eq!(rows.len(), 2);
        assert!(rows[1].contains("\x1b[34m"));
        assert_eq!(strip_ansi(&rows[1]), "界e\u{301}  ");
    }
}
