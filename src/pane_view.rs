use super::*;
use crate::layout::{LayoutNode, PaneRect, SplitSide};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(super) struct CopyState {
    views: Vec<CopyView>,
    selection: Option<CopySelection>,
}

struct CopyView {
    pane: String,
    rect: Rect,
    limit: Option<usize>,
    prompt: Vec<Cell>,
    live: bool,
}

struct CopySelection {
    pane: String,
    rect: Rect,
    text: selection::Selection,
    top: usize,
    max_top: usize,
    pressed: Option<(usize, usize)>,
    visible: bool,
    auto_scroll: Option<(Instant, usize, bool)>,
}

impl CopyView {
    fn display(&self, panes: &Panes) -> PaneDisplay {
        PaneDisplay {
            width: self.rect.width as usize,
            separator: panes.separator_index(&self.pane),
            timestamps: panes.timestamps,
            limit: self.limit,
            origin: panes.text_origin(&self.pane),
        }
    }

    fn select(&self, panes: &Panes, press: Option<(usize, usize)>) -> CopySelection {
        let w = self.rect.width as usize;
        let h = self.rect.height as usize;
        let mut rows = Vec::new();
        let mut end = 0;
        let mut separator_row = None;
        if let Some(lines) = panes.scrollback(&self.pane) {
            let display = self.display(panes);
            let (bottom, count) = PaneDisplay::bottom(lines, self.live);
            for i in 0..=lines.len() {
                if display.separator == Some(i) && i < lines.len() {
                    separator_row = Some(rows.len());
                }
                let group = display.rows(lines, i, h, &self.prompt);
                if i == bottom {
                    end = rows.len() + count.min(group.len());
                }
                rows.extend(group);
            }
        }
        let top = end.saturating_sub(h);
        if end < h {
            if panes.text_origin(&self.pane) == TextOrigin::Top {
                separator_row = separator_row.map(|i| if i >= end { i + h - end } else { i });
                rows.splice(end..end, (end..h).map(|_| " ".repeat(w)));
            } else {
                separator_row = separator_row.map(|i| i + h - end);
                rows.splice(..0, (end..h).map(|_| " ".repeat(w)));
            }
        }
        let initial_row = if panes.text_origin(&self.pane) == TextOrigin::Top {
            end.min(h).saturating_sub(1)
        } else {
            h - 1
        };
        let (x, y) = press.map_or((0, initial_row), |(x, y)| {
            (x - self.rect.x as usize, y - self.rect.y as usize)
        });
        let max_top = rows.len() - h;
        let mut text = selection::Selection::new(rows, x, top + y);
        text.separator_row = separator_row;
        CopySelection {
            pane: self.pane.clone(),
            rect: self.rect,
            max_top,
            top,
            text,
            pressed: press,
            visible: press.is_none(),
            auto_scroll: None,
        }
    }
}

impl CopySelection {
    fn follow_cursor(&mut self) {
        let row = self.text.cursor_row();
        self.top = self
            .top
            .min(row)
            .max((row + 1).saturating_sub(self.rect.height as usize));
    }

    fn extend_edge(&mut self, x: usize, down: bool) -> bool {
        let old = self.top;
        let y = if down {
            self.top = (self.top + 1).min(self.max_top);
            self.top + self.rect.height as usize - 1
        } else {
            self.top = self.top.saturating_sub(1);
            self.top
        };
        self.text.point(x, y);
        old != self.top
    }
}

impl Panes {
    // Logical line index, independent of wrapping and the current viewport.
    fn separator_index(&self, pane: &str) -> Option<usize> {
        if !self.separator_enabled() {
            return None;
        }
        let span = self.unread.get(pane)?.lines_since_first;
        self.scrollback(pane)?.len().checked_sub(span)
    }

    pub fn start_copy(&mut self) -> bool {
        let mut state = self.copy.borrow_mut();
        state.selection = state
            .views
            .iter()
            .find(|v| v.pane == self.active)
            .map(|v| v.select(self, None));
        state.selection.is_some()
    }

    pub fn selecting(&self) -> bool {
        self.copy
            .borrow()
            .selection
            .as_ref()
            .is_some_and(|s| s.visible && s.text.selecting())
    }

    pub fn copy_dragging(&self) -> bool {
        self.copy
            .borrow()
            .selection
            .as_ref()
            .is_some_and(|s| s.pressed.is_some())
    }

    pub fn tick_copy(&mut self, now: Instant) -> bool {
        if let Some(s) = &mut self.copy.get_mut().selection
            && let Some((next, x, down)) = s.auto_scroll
            && now >= next
        {
            let moved = s.extend_edge(x, down);
            s.auto_scroll = moved.then_some((now + Duration::from_millis(80), x, down));
            return moved;
        }
        false
    }

    pub fn copying(&self) -> bool {
        self.copy
            .borrow()
            .selection
            .as_ref()
            .is_some_and(|s| s.visible)
    }

    pub fn cancel_copy(&mut self) {
        self.copy.get_mut().selection = None;
    }

    pub fn copy_motion(&mut self, motion: &str) {
        if let Some(s) = &mut self.copy.get_mut().selection {
            let height = s.rect.height as usize;
            match motion {
                "pageup" => s.top = s.top.saturating_sub(height),
                "pagedown" => s.top = (s.top + height).min(s.max_top),
                _ => {}
            }
            s.text.motion(motion, height);
            s.follow_cursor();
        }
    }

    pub fn take_copy(&mut self) -> String {
        self.copy
            .get_mut()
            .selection
            .take()
            .map_or_else(String::new, |s| s.text.text())
    }
}

pub(super) struct Drag {
    path: Vec<SplitSide>,
    rect: Rect,
    vertical: bool,
    resized: bool,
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
                    resized: false,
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
        let mut copy = self.copy.borrow_mut();
        copy.views.clear();
        let mut matched = false;
        self.last_width.set(width);
        self.last_height.set(height);
        let mut rows = vec![String::new(); height];
        if width == 0 || height == 0 {
            copy.selection = None;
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
            let offset = scroll.map_or(0, |s| s.offset().max(usize::from(!s.at_live())));
            let name = self.title(&pane).unwrap_or(&pane);
            let count = self.unread(&pane);
            let separator = self.separator_index(&pane);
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
                let display = PaneDisplay {
                    width: w,
                    separator,
                    timestamps: self.timestamps,
                    limit,
                    origin: self.text_origin(&pane),
                };
                draw_lines(
                    &mut output[1..=historical],
                    lines,
                    false,
                    if !split { prompt } else { &[] },
                    display,
                );
                if split {
                    output[historical + 1] = header(" Live", w, false);
                    draw_lines(&mut output[historical + 2..h], lines, true, prompt, display)
                }
            }
            // Save layout and the redacted prompt. Snapshot history only on entry.
            // Treat the two halves of a history split as separate text areas.
            if commands.is_none() && w > 0 && h > 1 {
                let split = self.history_views.contains(&pane) && h >= 5;
                let end = if split { 1 + (h - 2) / 2 } else { h };
                for range in [1..end, end + 1..h] {
                    if range.is_empty() {
                        continue;
                    }
                    let area = Rect {
                        x: rect.x + u16::from(rect.x > 0),
                        y: rect.y + range.start as u16,
                        width: w as u16,
                        height: range.len() as u16,
                    };
                    let live = range.start != 1;
                    let body = &mut output[range];
                    copy.views.push(CopyView {
                        pane: pane.clone(),
                        rect: area,
                        limit: (pane == "main").then_some(output_width.max(2).min(w)),
                        prompt: if pane == "main" && (!split || live) {
                            partial.to_vec()
                        } else {
                            vec![]
                        },
                        live,
                    });
                    if let Some(s) = &copy.selection
                        && s.pane == pane
                        && self.active == pane
                        && s.rect == area
                    {
                        matched = true;
                        if s.visible {
                            body.swap_with_slice(&mut s.text.render(s.top, body.len()));
                        }
                    }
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
        if !matched {
            copy.selection = None;
        }
        rows
    }
    pub fn mouse(&mut self, x: usize, y: usize, button: u16, release: bool) {
        if let Some(s) = &mut self.copy.get_mut().selection {
            if button == 0 && !release && contains(s.rect, x, y) && s.visible {
                s.text
                    .reset(x - s.rect.x as usize, s.top + y - s.rect.y as usize);
                s.pressed = Some((x, y));
                s.auto_scroll = None;
                s.visible = false;
                return;
            }
            if matches!(button, 64 | 65)
                && !release
                && (s.pressed.is_some() || contains(s.rect, x, y))
            {
                let old = s.top;
                s.top = if button == 64 {
                    old.saturating_sub(3)
                } else {
                    (old + 3).min(s.max_top)
                };
                s.auto_scroll = None;
                if s.pressed.is_some() {
                    s.visible = true;
                    s.text.point(
                        x.saturating_sub(s.rect.x as usize),
                        s.top
                            + y.saturating_sub(s.rect.y as usize)
                                .min(s.rect.height as usize - 1),
                    );
                } else {
                    for _ in 0..old.abs_diff(s.top) {
                        s.text.motion(
                            if button == 64 { "up" } else { "down" },
                            s.rect.height as usize,
                        );
                    }
                }
                s.follow_cursor();
                return;
            }
        }
        if (button == 32 || release)
            && let Some(s) = &mut self.copy.get_mut().selection
            && let Some(start) = s.pressed
        {
            if start != (x, y) || s.visible {
                s.visible = true;
                let col = x
                    .saturating_sub(s.rect.x as usize)
                    .min(s.rect.width as usize - 1);
                let first = s.rect.y as usize;
                let last = first + s.rect.height as usize - 1;
                if !release && (y < first || y > last) {
                    let down = y > last;
                    if !s.auto_scroll.is_some_and(|(_, _, d)| d == down) {
                        s.extend_edge(col, down);
                        s.auto_scroll =
                            Some((Instant::now() + Duration::from_millis(160), col, down));
                    } else if let Some((_, x, _)) = &mut s.auto_scroll {
                        *x = col;
                    }
                } else {
                    s.auto_scroll = None;
                }
                s.text.point(col, s.top + (y.clamp(first, last) - first));
            }
            if release {
                s.pressed = None;
                if !s.visible {
                    self.cancel_copy();
                }
            }
            return;
        }
        if release {
            if self.drag.take().is_some_and(|drag| drag.resized) {
                let _ = self.persist_layout();
            }
            return;
        }
        if button == 32 {
            if let Some(d) = &mut self.drag {
                let r = d.rect;
                let ratio = if d.vertical {
                    (x as f32 - r.x as f32) / r.width as f32
                } else {
                    (y as f32 - r.y as f32) / r.height as f32
                };
                d.resized |= self
                    .layout
                    .set_ratio(&d.path, ratio.clamp(0.05, 0.95))
                    .is_ok();
            }
            return;
        }
        self.cancel_copy();
        let (panes, bars) = self.geometry();
        if let Some(p) = panes.iter().find(|p| contains(p.rect, x, y)) {
            // The wheel targets the pane under the pointer without taking focus.
            if matches!(button, 64 | 65) {
                self.scroll_pane(&p.pane, if button == 64 { 3 } else { -3 });
            } else if button == 0 {
                self.active = p.pane.clone();
                self.clear_unread(&p.pane);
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
                if self.drag.is_none() {
                    let mut state = self.copy.borrow_mut();
                    state.selection = state
                        .views
                        .iter()
                        .find(|v| contains(v.rect, x, y))
                        .map(|v| v.select(self, Some((x, y))));
                }
            }
        }
    }
    pub fn page(&mut self, up: bool) {
        let copy = self.copy.borrow();
        let Some(view) = copy.views.iter().find(|v| v.pane == self.active && !v.live) else {
            return;
        };
        let Some(lines) = self.scrollback(&self.active) else {
            return;
        };
        let h = view.rect.height as usize;
        let display = view.display(self);
        let (bottom, count) = lines.page_position();
        let step = h.saturating_sub(1).max(1);
        // Only measure nearby lines. Each contributes at least one screen row.
        let first = if up {
            bottom.saturating_sub(h + step)
        } else {
            bottom
        };
        let last = if up {
            bottom
        } else {
            (bottom + step + 1).min(lines.len())
        };
        let mut total = 0;
        let mut current = 0;
        let mut ends = Vec::new();
        for i in first..=last {
            let n = display.rows(lines, i, h, &view.prompt).len();
            if i == bottom {
                current = total + count.min(n);
            }
            total += n;
            ends.push(total);
        }
        let target = if up {
            current.saturating_sub(step).max(h).min(current)
        } else {
            (current + step).min(total)
        };
        drop(copy);
        if !up && last == lines.len() && target == total {
            self.scroll(0);
        } else if target != current {
            let index = ends.partition_point(|&end| end < target);
            let start = if index == 0 { 0 } else { ends[index - 1] };
            let pane = self.active.clone();
            self.scrollback_mut(&pane)
                .unwrap()
                .set_page_position(first + index, target - start);
        }
    }

    pub fn scroll(&mut self, delta: i32) {
        self.scroll_pane(&self.active.clone(), delta);
    }
    fn scroll_pane(&mut self, pane: &str, delta: i32) {
        if let Some(s) = self.scrollback_mut(pane) {
            match delta.cmp(&0) {
                std::cmp::Ordering::Greater => s.scroll_up(delta as usize),
                std::cmp::Ordering::Less => s.scroll_down(delta.unsigned_abs() as usize),
                _ => s.live(),
            }
            if delta <= 0 && s.at_live() {
                self.clear_unread(pane);
            }
        }
    }
    pub fn split_history(&mut self) {
        if !self.history_views.remove(&self.active) {
            self.history_views.insert(self.active.clone());
            if self.scrollback(&self.active).is_some_and(|s| s.at_live()) {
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
#[derive(Clone, Copy)]
struct PaneDisplay {
    separator: Option<usize>,
    width: usize,
    timestamps: bool,
    limit: Option<usize>,
    origin: TextOrigin,
}

fn unread_separator(width: usize) -> String {
    let label = if width >= 10 { " Unread " } else { "" };
    let remaining = width - label.len();
    format!(
        "\x1b[0;36m{}{}{}\x1b[0m",
        "─".repeat(remaining / 2),
        label,
        "─".repeat(remaining.div_ceil(2))
    )
}

impl PaneDisplay {
    fn bottom(lines: &Scrollback<StyledLine>, live: bool) -> (usize, usize) {
        if live {
            (lines.len(), usize::MAX)
        } else {
            lines.page_position()
        }
    }

    // The prompt occupies the virtual line just past the scrollback.
    fn rows(
        self,
        lines: &Scrollback<StyledLine>,
        i: usize,
        height: usize,
        prompt: &[Cell],
    ) -> Vec<String> {
        let Some(line) = lines.get(i) else {
            return if prompt.is_empty() {
                Vec::new()
            } else {
                wrap(prompt, &[], self.width, self.limit, String::new())
            };
        };
        let mut rows = wrap_line(line, self.width, height, self.timestamps, self.limit);
        if self.separator == Some(i) {
            rows.insert(0, unread_separator(self.width));
        }
        rows
    }
}

fn draw_lines(
    out: &mut [String],
    lines: &Scrollback<StyledLine>,
    live: bool,
    prompt: &[Cell],
    display: PaneDisplay,
) {
    let (bottom, count) = PaneDisplay::bottom(lines, live);
    let mut end = out.len();
    for i in (0..=bottom).rev() {
        if end == 0 {
            break;
        }
        let mut rows = display.rows(lines, i, out.len(), prompt);
        if i == bottom {
            rows.truncate(count);
        }
        append(out, &mut end, rows);
    }
    if display.origin == TextOrigin::Top {
        out.rotate_left(end);
    }
}

fn wrap_line(
    line: &StyledLine,
    w: usize,
    height: usize,
    time: bool,
    limit: Option<usize>,
) -> Vec<String> {
    let mut parser = crate::ansi::Parser::default();
    parser.feed(line.raw.as_bytes());
    // Keep at least one row of text visible in a shallow split.
    let border = line.border && height >= 3;
    let available = limit
        .unwrap_or(w)
        .min(w)
        .saturating_sub(usize::from(line.padding.left) + usize::from(line.padding.right));
    let prefix = if time && available >= if border { 16 } else { 12 } {
        format!(
            "{:02}:{:02}:{:02} ",
            line.timestamp / 3600 % 24,
            line.timestamp / 60 % 60,
            line.timestamp % 60
        )
    } else {
        String::new()
    };
    let cells = parser.partial();
    let padding = line.padding;
    let render = |width, limit| {
        wrap_formatted(
            cells,
            &line.highlights,
            width,
            limit,
            prefix,
            line.alignment,
            border,
        )
    };
    if padding == crate::automation::TextPadding::default() {
        return render(w, limit);
    }
    // Reserve space inside the configured pane width, outside the border.
    let outer = limit.unwrap_or(w).min(w);
    if outer == 0 {
        return vec![String::new()];
    }
    let widest = cells
        .iter()
        .map(|c| c.ch)
        .collect::<String>()
        .graphemes(true)
        .map(|g| g.width())
        .max()
        .unwrap_or(1)
        .max(1);
    let minimum = (widest + 2 * usize::from(border)).min(outer);
    let left = usize::from(padding.left).min(outer - minimum);
    let right = usize::from(padding.right).min(outer - minimum - left);
    // Keep at least one displayable character when the pane is narrow.
    let inner = outer - left - right;
    let rows = render(inner, None);
    let blank = " ".repeat(w);
    let reserved = rows.len().min(height);
    let available = height.saturating_sub(reserved);
    let top = usize::from(padding.top).min(available);
    let bottom = usize::from(padding.bottom).min(available - top);
    let mut result = Vec::with_capacity(top + rows.len() + bottom);
    result.extend(std::iter::repeat_n(blank.clone(), top));
    let before = " ".repeat(left);
    let after = " ".repeat(w - left - inner);
    result.extend(rows.into_iter().map(|row| format!("{before}{row}{after}")));
    result.extend(std::iter::repeat_n(blank, bottom));
    result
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
    row: String,
) -> Vec<String> {
    wrap_formatted(
        cells,
        ranges,
        w,
        limit,
        row,
        crate::automation::TextAlignment::Left,
        false,
    )
}

fn wrap_formatted(
    cells: &[Cell],
    ranges: &[crate::routing::HighlightRange],
    w: usize,
    limit: Option<usize>,
    mut row: String,
    alignment: crate::automation::TextAlignment,
    border: bool,
) -> Vec<String> {
    if w == 0 {
        return vec![String::new()];
    }
    let text: String = cells.iter().map(|c| c.ch).collect();
    let outer = limit.unwrap_or(w).min(w).max(1);
    // At very narrow widths there is no room for both borders and text.
    let border =
        border && outer >= 3 && (outer > 3 || text.graphemes(true).all(|g| g.width() <= 1));
    // Drop padding before sacrificing a wide character in a narrow split.
    let padding = usize::from(
        border && (outer >= 6 || (outer == 5 && text.graphemes(true).all(|g| g.width() <= 1))),
    );
    let columns = if border {
        outer - 2 - 2 * padding
    } else {
        outer
    };
    if row.width() > columns {
        row.clear();
    }
    let mut used = row.width();
    let mut rows = vec![];
    let mut style = String::new();
    let mut index = 0;
    let mut word_start = true;
    for (byte, g) in text.grapheme_indices(true) {
        let cell = &cells[index];
        index += g.chars().count();
        let cw = g.width();
        if cw > columns {
            continue;
        }
        // Measure once per word. Keep original byte offsets for highlights.
        let space = g.chars().all(char::is_whitespace);
        let move_word = word_start
            && !space
            && used > 0
            && text[byte..]
                .split_whitespace()
                .next()
                .is_some_and(|word| word.width() > columns.saturating_sub(used));
        word_start = space;
        if space && used == columns {
            continue;
        }
        if move_word || used + cw > columns {
            // A separator at the break should not shift right or centered text.
            if move_word {
                let end = row.trim_end_matches(' ').len();
                used -= row.len() - end;
                row.truncate(end);
            }
            rows.push((std::mem::take(&mut row), used));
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
    rows.push((row, used));

    // Measure visible cells before adding ANSI resets, padding and box edges.
    // Align the whole box first, then align shorter rows inside it.
    let offset = |space| match alignment {
        TextAlignment::Left => 0,
        TextAlignment::Center => space / 2,
        TextAlignment::Right => space,
    };
    let mut output = Vec::with_capacity(rows.len() + 2 * usize::from(border));
    if border {
        let widest = rows.iter().map(|(_, width)| *width).max().unwrap_or(0);
        let left = offset(columns - widest);
        let before = " ".repeat(left);
        let after = " ".repeat(w - widest - 2 * padding - 2 - left);
        let edge = "─".repeat(widest + 2 * padding);
        output.push(format!("{before}┌{edge}┐{after}"));
        for (content, used) in rows {
            let spare = widest - used;
            let indent = offset(spare);
            let start = " ".repeat(padding + indent);
            let end = " ".repeat(padding + spare - indent);
            output.push(format!("{before}│{start}{content}\x1b[0m{end}│{after}"));
        }
        output.push(format!("{before}└{edge}┘{after}"));
    } else {
        for (content, used) in rows {
            let left = offset(columns - used);
            output.push(format!(
                "{}{content}\x1b[0m{}",
                " ".repeat(left),
                " ".repeat(w - used - left)
            ));
        }
    }
    output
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
    fn paging_overlaps_one_row_inside_a_long_message() {
        let root = std::env::temp_dir().join(format!("mushr-pages-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        push(&mut p, "aaaabbbbccccddddeeeeffffgggghhhhiiiijjjj");
        let screen = |p: &Panes| {
            p.render_with_width(20, 5, &[], 4)[1..]
                .iter()
                .map(|r| strip_ansi(r).trim().to_owned())
                .collect::<Vec<_>>()
        };
        let live = screen(&p);
        assert_eq!(live, ["gggg", "hhhh", "iiii", "jjjj"]);
        p.page(true);
        let middle = screen(&p);
        assert_eq!(middle, ["dddd", "eeee", "ffff", "gggg"]);
        p.page(true);
        p.page(true);
        assert_eq!(screen(&p), ["aaaa", "bbbb", "cccc", "dddd"]);
        p.page(false);
        assert_eq!(screen(&p), middle);
        p.page(false);
        assert_eq!(screen(&p), live);
        assert!(p.scrollback("main").unwrap().at_live());
        p.page(true);
        push(&mut p, "new");
        assert_eq!(screen(&p), middle);
        assert_eq!(p.unread("main"), 1);
        p.page(false);
        assert_eq!(screen(&p), live);
        p.page(false);
        assert_eq!(p.unread("main"), 0);
        assert_eq!(screen(&p)[3], "new");
    }

    #[test]
    fn paging_uses_only_the_history_half_of_a_split() {
        let root = std::env::temp_dir().join(format!("mushr-split-pages-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        for i in 1..=20 {
            push(&mut p, &format!("line {i}"));
        }
        p.split_history();
        let before = p.render(40, 10, &[]);
        p.page(true);
        let after = p.render(40, 10, &[]);
        assert_eq!(after[4], before[1]);
        assert!(after[1].contains("line 13"));
        assert_eq!(after[5..], before[5..]);
        p.page(false);
        assert_eq!(p.render(40, 10, &[]), before);
    }

    #[test]
    fn unread_boundary_follows_each_pane_and_respects_saved_preference() {
        let root = std::env::temp_dir().join(format!("mushr-unread-{}", std::process::id()));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut p = Panes::new(&store, None, None).unwrap();
        p.command("trigger add chat literal chat copy:Chat")
            .unwrap();
        push(&mut p, "chat old");
        assert!(!p.has_unread());
        p.command("pane move Chat").unwrap();
        push(&mut p, "chat live");
        assert!(!p.has_unread());
        p.set_background(true);
        push(&mut p, "chat first");
        push(&mut p, "chat second");
        p.set_background(false);
        p.command("pane move Chat").unwrap();
        let view = |p: &Panes| {
            strip_ansi(&p.render(100, 12, &[]).join(
                "
",
            ))
        };
        let screen = view(&p);
        assert_eq!(screen.matches("Unread").count(), 1);
        assert!(screen.find("chat old").unwrap() < screen.find("Unread").unwrap());
        assert!(screen.find("Unread").unwrap() < screen.find("chat first").unwrap());
        p.next();
        assert!(!view(&p).contains("Unread"));
        push(&mut p, "chat live");
        assert!(!p.has_unread());
        p.set_background(true);
        push(&mut p, "chat third");
        p.set_background(false);
        p.command("pane move main").unwrap();
        assert!(view(&p).contains("Unread"));
        p.command("pane unread off").unwrap();
        assert!(!view(&p).contains("Unread"));
        assert_eq!(p.unread("Chat"), 1);
        assert!(!Panes::new(&store, None, None).unwrap().separator_enabled());
        p.command("pane unread on").unwrap();
        assert!(view(&p).contains("Unread"));
        p.command("pane move Chat").unwrap();
        assert!(!view(&p).contains("Unread"));
    }

    #[test]
    fn wheel_catch_up_does_not_take_focus_or_prevent_the_next_separator() {
        let root = std::env::temp_dir().join(format!("mushr-wheel-unread-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        p.command("trigger add chat literal chat copy:Chat")
            .unwrap();
        push(&mut p, "chat old");
        for (focus, target, x) in [("Chat", "main", 2), ("main", "Chat", 95)] {
            p.command(&format!("pane move {focus}")).unwrap();
            for _ in 0..3 {
                p.set_background(true);
                push(&mut p, "chat new");
                p.set_background(false);
                p.command(&format!("pane move {focus}")).unwrap();
                assert!(p.render(100, 12, &[]).join("").contains("Unread"));
                p.mouse(x, 2, 64, false);
                assert_eq!(p.unread(target), 1);
                p.mouse(x, 2, 65, false);
                assert_eq!(p.active(), focus);
                assert_eq!(p.unread(target), 0);
                assert!(!p.render(100, 12, &[]).join("").contains("Unread"));
            }
        }
    }

    #[test]
    fn partial_scroll_keeps_unread_boundary_until_live() {
        let root = std::env::temp_dir().join(format!("mushr-unread-scroll-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        for line in ["one", "two", "three", "four"] {
            push(&mut p, line);
        }
        p.scroll(2);
        for line in ["five", "six", "seven", "eight"] {
            push(&mut p, line);
        }
        p.render(40, 12, &[]);
        p.mouse(2, 2, 65, false);
        assert_eq!(p.unread("main"), 4);
        let rows = p.render(40, 12, &[]);
        let i = rows.iter().position(|row| row.contains("Unread")).unwrap();
        assert!(rows[i - 1].contains("four") && rows[i + 1].contains("five"));
        assert!(p.start_copy());
        {
            let mut state = p.copy.borrow_mut();
            let text = &mut state.selection.as_mut().unwrap().text;
            text.point(0, 0);
            assert!(text.text().ends_with("four\nf"), "{:?}", text.text());
        }
        p.cancel_copy();
        p.scroll(-3);
        assert_eq!(p.unread("main"), 0);
        assert!(!p.render(40, 12, &[]).join("").contains("Unread"));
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
    fn cursor_and_visual_motion_cross_wrapped_viewport_edges() {
        let root = std::env::temp_dir().join(format!("mushr-scroll-copy-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        for line in [
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ] {
            push(&mut p, line);
        }
        p.scroll(2);
        let before = p.render(20, 4, &[]);
        assert!(p.start_copy());
        assert!(!p.selecting());
        assert_eq!(strip_ansi(&before[3]), strip_ansi(&p.render(20, 4, &[])[3]));
        p.copy_motion("pageup");
        assert!(!p.selecting());
        assert!(strip_ansi(&p.render(20, 4, &[])[1]).starts_with("one"));
        p.copy_motion("V");
        push(&mut p, "new");
        p.copy_motion("G");
        assert!(strip_ansi(&p.render(20, 4, &[])[3]).starts_with("eight"));
        assert_eq!(p.take_copy(), "three\nfour\nfive\nsix\nseven\neight");
        p.scroll(0);
        push(&mut p, "abcdefghijklmnopqrst");
        p.render_with_width(20, 4, &[], 5);
        assert!(p.start_copy());
        p.copy_motion("V");
        for _ in 0..3 {
            p.copy_motion("k");
        }
        assert_eq!(p.take_copy(), "abcde\nfghij\nklmno\npqrst");
    }

    #[test]
    fn held_mouse_drag_scrolls_until_release() {
        let root = std::env::temp_dir().join(format!("mushr-drag-copy-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        for i in 0..10 {
            push(&mut p, &i.to_string());
        }
        p.render(20, 4, &[]);
        p.mouse(0, 3, 0, false);
        p.mouse(0, 0, 32, false);
        let now = Instant::now() + Duration::from_secs(1);
        assert!(p.tick_copy(now));
        assert!(strip_ansi(&p.render(20, 4, &[])[1]).starts_with('5'));
        p.mouse(0, 0, 0, true);
        assert!(!p.tick_copy(now + Duration::from_secs(1)));
        assert_eq!(p.take_copy(), "5\n6\n7\n8\n9");
        p.scroll(4);
        p.render(20, 4, &[]);
        p.mouse(0, 3, 0, false);
        p.mouse(0, 4, 32, false);
        assert!(p.tick_copy(now));
        p.mouse(0, 4, 0, true);
        assert_eq!(p.take_copy(), "5\n6\n7");
    }

    #[test]
    fn copy_stays_in_the_selected_pane_as_output_arrives() {
        let root = std::env::temp_dir().join(format!("mushr-copy-{}", std::process::id()));
        let mut p = Panes::new(&ConfigStore::new(ConfigPaths::new(&root)), None, None).unwrap();
        push(&mut p, "main message");
        p.command("pane split v pages").unwrap();
        p.router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("side message"));
        p.render(80, 10, &[]);
        p.mouse(44, 9, 0, false);
        assert!(!p.copying());
        p.mouse(0, 9, 32, false);
        p.mouse(0, 9, 0, true);
        assert!(p.copying());
        p.router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("new output"));
        let rows = p.render(80, 10, &[]);
        assert!(rows.iter().all(|r| strip_ansi(r).width() == 80));
        assert_eq!(p.take_copy(), "side");
        p.mouse(0, 9, 0, false);
        p.mouse(0, 9, 0, true);
        assert!(!p.copying());
        assert!(p.start_copy());
        p.copy_motion("v");
        p.copy_motion("$");
        assert_eq!(p.take_copy(), "main message");
        assert!(p.start_copy());
        p.render(60, 10, &[]);
        assert!(!p.copying());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn divider_release_saves_left_and_right_spawn_widths() {
        for (edge, start, end) in [("left", 30, 20), ("right", 70, 80)] {
            let root =
                std::env::temp_dir().join(format!("mushr-drag-{edge}-{}", std::process::id()));
            let store = ConfigStore::new(ConfigPaths::new(&root));
            let open = || Panes::new(&store, None, None).unwrap();
            let mut p = open();
            p.command("pane split v pages").unwrap();
            p.command(&format!("pane dock pages {edge}")).unwrap();
            p.render(100, 20, &[]);
            let before = p.layout().clone();
            p.mouse(start, 5, 0, false);
            p.mouse(end, 5, 32, false);
            assert_ne!(p.layout(), &before);
            assert_eq!(open().layout(), &before);
            p.mouse(end, 5, 0, true);
            assert_eq!(open().layout(), p.layout());
            std::fs::remove_dir_all(root).unwrap();
        }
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
    fn pane_text_origin_is_independent_and_persists() {
        let root = std::env::temp_dir().join(format!("mushr-origin-{}", std::process::id()));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let mut panes = Panes::new(&store, None, None).unwrap();
        panes.command("pane split v pages").unwrap();
        assert_eq!(panes.text_origin("pages"), TextOrigin::Bottom);
        panes.command("pane origin pages top").unwrap();
        assert!(panes.command("pane origin missing top").is_err());
        assert!(panes.command("pane origin pages sideways").is_err());
        panes
            .router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("first"));
        panes
            .router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("second"));
        let rows = panes.render(80, 10, &[]);
        let first = rows.iter().position(|row| row.contains("first")).unwrap();
        let second = rows.iter().position(|row| row.contains("second")).unwrap();
        assert_eq!((first, second), (1, 2));
        panes.command("pane move pages").unwrap();
        assert!(panes.start_copy());
        panes.copy_motion("V");
        assert_eq!(panes.take_copy(), "second");
        let restored = Panes::new(&store, None, None).unwrap();
        assert_eq!(restored.text_origin("pages"), TextOrigin::Top);
        assert_eq!(restored.text_origin("main"), TextOrigin::Bottom);
        std::fs::remove_dir_all(root).unwrap();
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
    #[test]
    fn tiny_panes_prefer_the_message_to_its_border() {
        let mut line = StyledLine::plain("界");
        line.border = true;
        for (width, height) in [(3, 5), (10, 1)] {
            let rows = wrap_line(&line, width, height, false, None);
            assert_eq!(rows.len(), 1);
            assert_eq!(strip_ansi(&rows[0]).trim(), "界");
        }
    }

    #[test]
    fn formats_borders_and_alignment_with_unicode() {
        let mut parser = crate::ansi::Parser::default();
        parser.feed("\x1b[34m界ab".as_bytes());
        let rows = wrap_formatted(
            parser.partial(),
            &[],
            16,
            Some(12),
            String::new(),
            crate::automation::TextAlignment::Center,
            true,
        );
        assert_eq!(
            rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>(),
            ["  ┌──────┐      ", "  │ 界ab │      ", "  └──────┘      "]
        );
        assert!(rows[1].contains("\x1b[34m"));
        let rows = wrap_formatted(
            parser.partial(),
            &[],
            8,
            None,
            String::new(),
            crate::automation::TextAlignment::Right,
            false,
        );
        assert_eq!(strip_ansi(&rows[0]), "    界ab");
    }

    #[test]
    fn split_pane_wraps_bordered_messages_at_word_boundaries() {
        let mut line = StyledLine::plain("row 01 example two");
        line.border = true;
        line.alignment = crate::automation::TextAlignment::Right;
        let rows = wrap_line(&line, 16, 4, false, None);
        assert_eq!(strip_ansi(&rows[1]), " │      row 01 │");
        assert_eq!(strip_ansi(&rows[2]), " │ example two │");
    }

    #[test]
    fn trigger_padding_reserves_each_side_before_wrapping() {
        let mut line = StyledLine::plain("one two three");
        line.border = true;
        line.alignment = crate::automation::TextAlignment::Right;
        line.padding = crate::automation::TextPadding {
            top: 1,
            right: 2,
            bottom: 1,
            left: 3,
        };
        let rows = wrap_line(&line, 16, 10, false, None);
        let plain: Vec<_> = rows.iter().map(|row| strip_ansi(row)).collect();
        assert_eq!(plain.len(), 6);
        assert_eq!(plain[0], "                ");
        assert_eq!(plain[1], "   ┌─────────┐  ");
        assert_eq!(plain[2], "   │ one two │  ");
        assert_eq!(plain[3], "   │   three │  ");
        assert_eq!(plain[4], "   └─────────┘  ");
        assert_eq!(plain[5], "                ");
    }

    #[test]
    fn excessive_padding_preserves_text_in_small_panes() {
        let mut line = StyledLine::plain("界");
        line.border = true;
        line.padding = crate::automation::TextPadding {
            top: u16::MAX,
            right: u16::MAX,
            bottom: u16::MAX,
            left: u16::MAX,
        };
        let rows = wrap_line(&line, 4, 3, false, None);
        assert!(rows.iter().any(|row| strip_ansi(row).contains('界')));
        assert!(rows.iter().all(|row| strip_ansi(row).width() <= 4));
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn wrapped_border_fits_widest_unicode_line() {
        let mut parser = crate::ansi::Parser::default();
        parser.feed("界abcd ef".as_bytes());
        let rows = wrap_formatted(
            parser.partial(),
            &[],
            12,
            Some(10),
            String::new(),
            crate::automation::TextAlignment::Left,
            true,
        );
        assert_eq!(
            rows.iter().map(|row| strip_ansi(row)).collect::<Vec<_>>(),
            [
                "┌────────┐  ",
                "│ 界abcd │  ",
                "│ ef     │  ",
                "└────────┘  "
            ]
        );
    }

    #[test]
    fn border_keeps_wide_character_visible_in_narrow_pane() {
        let mut parser = crate::ansi::Parser::default();
        parser.feed("界".as_bytes());
        let rows = wrap_formatted(
            parser.partial(),
            &[],
            4,
            None,
            String::new(),
            crate::automation::TextAlignment::Left,
            true,
        );
        assert!(rows.iter().any(|row| strip_ansi(row).contains('界')));
        assert!(rows.iter().all(|row| strip_ansi(row).width() <= 4));
    }
}
