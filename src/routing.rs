//! Trigger-driven output routing for the main pane and named spawn panes.

use crate::automation::{
    TextAlignment, TextPadding, TriggerAction, TriggerMatch, TriggerSet, strip_ansi,
};
use crate::buffer::Scrollback;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HighlightRange {
    pub start: usize,
    pub end: usize,
    pub foreground: Option<String>,
    pub background: Option<String>,
}

/// A line keeps its original ANSI representation for display while exposing a
/// plain representation to trigger matching. Highlight ranges use byte offsets
/// in `plain` and therefore remain valid UTF-8 boundaries.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct StyledLine {
    pub raw: String,
    #[serde(default)]
    pub timestamp: u64,
    #[serde(default)]
    pub plain: String,
    #[serde(default)]
    pub highlights: Vec<HighlightRange>,
    #[serde(default)]
    pub alignment: TextAlignment,
    #[serde(default)]
    pub padding: TextPadding,
    #[serde(default)]
    pub border: bool,
}

impl StyledLine {
    pub fn from_ansi(raw: impl Into<String>) -> Self {
        let raw = raw.into();
        let plain = strip_ansi(&raw);
        Self {
            raw,
            timestamp: unix_seconds(),
            plain,
            highlights: Vec::new(),
            alignment: TextAlignment::Left,
            padding: TextPadding::default(),
            border: false,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        let plain = text.into();
        Self {
            raw: plain.clone(),
            timestamp: unix_seconds(),
            plain,
            highlights: Vec::new(),
            alignment: TextAlignment::Left,
            padding: TextPadding::default(),
            border: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.plain
    }
    pub fn ansi(&self) -> &str {
        &self.raw
    }

    fn highlight_match(
        &mut self,
        start: usize,
        end: usize,
        foreground: Option<String>,
        background: Option<String>,
    ) {
        if start >= end || self.plain.get(start..end).is_none() {
            return;
        }
        self.highlights.push(HighlightRange {
            start,
            end,
            foreground,
            background,
        });
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RouteResult {
    pub main_visible: bool,
    pub spawns: Vec<String>,
    pub bells: usize,
    pub activity: bool,
    pub matches: Vec<TriggerMatch>,
    pub highlights: Vec<HighlightRange>,
}

/// Persisted output after trigger processing. Restoring it never evaluates triggers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScrollbackSnapshot {
    pub main: Vec<StyledLine>,
    pub spawns: BTreeMap<String, Vec<StyledLine>>,
}

const SCROLLBACK_BYTE_BUDGET: usize = 16 * 1024 * 1024;

fn line_weight(line: &StyledLine) -> usize {
    line.raw
        .len()
        .saturating_add(line.plain.len())
        .saturating_add(std::mem::size_of::<StyledLine>())
        .saturating_add(
            line.highlights
                .len()
                .saturating_mul(std::mem::size_of::<HighlightRange>()),
        )
}

/// Maintains independent bounded scrollbacks for the main output and each
/// named spawn. Triggers are evaluated before the line is copied into panes.
#[derive(Debug)]
pub struct OutputRouter {
    main: Scrollback<StyledLine>,
    spawns: BTreeMap<String, Scrollback<StyledLine>>,
    triggers: TriggerSet,
    capacity: usize,
}

impl OutputRouter {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            main: Scrollback::new(capacity),
            spawns: BTreeMap::new(),
            triggers: TriggerSet::new(),
            capacity,
        }
    }

    pub fn main(&self) -> &Scrollback<StyledLine> {
        &self.main
    }
    pub fn main_mut(&mut self) -> &mut Scrollback<StyledLine> {
        &mut self.main
    }
    pub fn spawn(&self, name: &str) -> Option<&Scrollback<StyledLine>> {
        self.spawns.get(name)
    }
    pub fn spawn_mut(&mut self, name: &str) -> Option<&mut Scrollback<StyledLine>> {
        self.spawns.get_mut(name)
    }
    pub fn trigger_set(&self) -> &TriggerSet {
        &self.triggers
    }
    pub fn trigger_set_mut(&mut self) -> &mut TriggerSet {
        &mut self.triggers
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Keep the display intact while excluding existing output from future saves.
    pub(crate) fn forget_saved_lines(&mut self) {
        self.main.forget_saved_lines();
        for buffer in self.spawns.values_mut() {
            buffer.forget_saved_lines();
        }
    }

    /// Capture eligible lines, including those above the current viewport.
    pub fn snapshot(&self) -> ScrollbackSnapshot {
        ScrollbackSnapshot {
            main: self.main.recoverable_lines().cloned().collect(),
            spawns: self
                .spawns
                .iter()
                .filter_map(|(name, buffer)| {
                    let lines: Vec<_> = buffer.recoverable_lines().cloned().collect();
                    (!lines.is_empty()).then(|| (name.clone(), lines))
                })
                .collect(),
        }
    }

    /// Replace the current buffers using the configured limits and live viewport.
    pub fn restore(&mut self, snapshot: ScrollbackSnapshot) {
        fn restore_buffer(lines: Vec<StyledLine>, capacity: usize) -> Scrollback<StyledLine> {
            let mut buffer = Scrollback::new(capacity);
            for line in lines {
                let weight = line_weight(&line);
                buffer.push_weighted(line, weight, SCROLLBACK_BYTE_BUDGET);
            }
            buffer
        }
        self.main = restore_buffer(snapshot.main, self.capacity);
        self.spawns = snapshot
            .spawns
            .into_iter()
            .map(|(name, lines)| (name, restore_buffer(lines, self.capacity)))
            .collect();
    }

    pub fn ensure_spawn(&mut self, name: impl Into<String>) -> &mut Scrollback<StyledLine> {
        let capacity = self.capacity;
        self.spawns
            .entry(name.into())
            .or_insert_with(|| Scrollback::new(capacity))
    }

    pub fn remove_spawn(&mut self, name: &str) -> Option<Scrollback<StyledLine>> {
        self.spawns.remove(name)
    }
    pub fn spawn_names(&self) -> impl Iterator<Item = &str> {
        self.spawns.keys().map(String::as_str)
    }

    pub fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        self.main.set_capacity(self.capacity);
        for spawn in self.spawns.values_mut() {
            spawn.set_capacity(self.capacity);
        }
    }

    pub fn route_ansi(&mut self, raw: &str) -> RouteResult {
        self.route(StyledLine::from_ansi(raw))
    }

    pub fn route(&mut self, mut line: StyledLine) -> RouteResult {
        let matches = self.triggers.evaluate(&line.raw);
        let mut result = RouteResult {
            main_visible: true,
            matches: matches.clone(),
            ..RouteResult::default()
        };
        let mut destinations = Vec::new();
        // Matches arrive in priority order. Alignment and padding each use their first explicit value.
        let mut alignment = None;
        let mut padding = None;
        for matched in &matches {
            for action in &matched.actions {
                match action {
                    TriggerAction::Align(value) => {
                        alignment.get_or_insert(*value);
                    }
                    TriggerAction::Padding(value) => {
                        padding.get_or_insert(*value);
                    }
                    TriggerAction::Border => line.border = true,
                    TriggerAction::Bell => result.bells += 1,
                    TriggerAction::Activity => result.activity = true,
                    TriggerAction::Hide => result.main_visible = false,
                    TriggerAction::MoveTo(name) => {
                        result.main_visible = false;
                        add_destination(&mut destinations, name);
                    }
                    TriggerAction::CopyTo(name) => add_destination(&mut destinations, name),
                    TriggerAction::Highlight {
                        foreground,
                        background,
                    } => {
                        line.highlight_match(
                            matched.start,
                            matched.end,
                            foreground.clone(),
                            background.clone(),
                        );
                    }
                }
            }
        }
        if let Some(value) = alignment {
            line.alignment = value;
        }
        if let Some(value) = padding {
            line.padding = value;
        }
        result.highlights = line.highlights.clone();
        let weight = line_weight(&line);
        if result.main_visible {
            self.main
                .push_weighted(line.clone(), weight, SCROLLBACK_BYTE_BUDGET);
        }
        for name in destinations {
            self.ensure_spawn(name.clone()).push_weighted(
                line.clone(),
                weight,
                SCROLLBACK_BYTE_BUDGET,
            );
            result.spawns.push(name);
        }
        result
    }
}

fn add_destination(destinations: &mut Vec<String>, name: &str) {
    if !destinations.iter().any(|existing| existing == name) {
        destinations.push(name.to_owned());
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{TriggerAction, TriggerRule};

    #[test]
    fn old_scrollback_lines_have_no_padding() {
        let line: StyledLine = serde_json::from_str(r#"{"raw":"hello","border":true}"#).unwrap();
        assert_eq!(line.padding, TextPadding::default());
        assert!(line.border);
    }

    #[test]
    fn clearing_recovery_keeps_live_output_and_saves_only_new_lines() {
        let mut router = OutputRouter::new(3);
        router.route_ansi("old");
        router.route_ansi("repeat");
        router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("old"));
        router.forget_saved_lines();
        assert_eq!(router.main().len(), 2);
        assert_eq!(router.spawn("pages").unwrap().len(), 1);
        assert!(router.snapshot().main.is_empty());
        assert!(router.snapshot().spawns.is_empty());
        router.route_ansi("repeat");
        router
            .ensure_spawn("pages")
            .push(StyledLine::from_ansi("new"));
        router.set_capacity(2);
        let saved = router.snapshot();
        assert_eq!(saved.main.len(), 1);
        assert_eq!(saved.main[0].raw, "repeat");
        assert_eq!(saved.spawns["pages"].len(), 1);
        assert_eq!(saved.spawns["pages"][0].raw, "new");
        router.route_ansi("next");
        assert_eq!(router.snapshot().main.len(), 2);
    }

    #[test]
    fn snapshot_restores_styled_lines_without_replaying_triggers() {
        let mut source = OutputRouter::new(4);
        source
            .trigger_set_mut()
            .add(TriggerRule::literal(
                "copy",
                "page",
                vec![
                    TriggerAction::CopyTo("pages".into()),
                    TriggerAction::Highlight {
                        foreground: Some("red".into()),
                        background: None,
                    },
                ],
            ))
            .unwrap();
        source.route_ansi("first");
        source.route_ansi("\x1b[31mpage\x1b[0m");
        source.route_ansi("last");
        source.main_mut().scroll_up(1);
        let snapshot: ScrollbackSnapshot =
            serde_json::from_slice(&serde_json::to_vec(&source.snapshot()).unwrap()).unwrap();
        let mut target = OutputRouter::new(2);
        target
            .trigger_set_mut()
            .add(TriggerRule::literal(
                "hide",
                "page",
                vec![TriggerAction::Hide],
            ))
            .unwrap();
        target.restore(snapshot);
        assert_eq!(target.main().offset(), 0);
        let lines: Vec<_> = target.main().visible(10).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].raw, "\x1b[31mpage\x1b[0m");
        assert_eq!(lines[0].highlights[0].foreground.as_deref(), Some("red"));
        assert_eq!(target.spawn("pages").unwrap().visible(10).count(), 1);
    }

    #[test]
    fn highlight_uses_regex_match_offset_in_plain_utf8() {
        use crate::automation::TriggerPattern;
        let mut router = OutputRouter::new(4);
        let mut rule = TriggerRule::literal(
            "later",
            "unused",
            vec![TriggerAction::Highlight {
                foreground: Some("red".into()),
                background: None,
            }],
        );
        // The second occurrence is selected by a context-dependent expression.
        rule.pattern = TriggerPattern::Regex(r"\bfoo$".into());
        router.trigger_set_mut().add(rule).unwrap();
        router.route_ansi("é foo \x1b[31mfoo\x1b[0m");
        let line = router.main().visible(1).next().unwrap();
        assert_eq!(line.highlights[0].start, "é foo ".len());
        assert_eq!(
            &line.plain[line.highlights[0].start..line.highlights[0].end],
            "foo"
        );
    }

    #[test]
    fn move_bell_and_highlight_route_ansi_line_to_spawn() {
        let mut router = OutputRouter::new(4);
        router
            .trigger_set_mut()
            .add(TriggerRule::literal(
                "page",
                "Alice pages",
                vec![
                    TriggerAction::MoveTo("pages".into()),
                    TriggerAction::Bell,
                    TriggerAction::Activity,
                    TriggerAction::Highlight {
                        foreground: Some("magenta".into()),
                        background: None,
                    },
                ],
            ))
            .unwrap();
        let result = router.route_ansi("\x1b[35mAlice pages: hello\x1b[0m");
        assert!(!result.main_visible);
        assert_eq!(result.spawns, vec!["pages"]);
        assert_eq!(result.bells, 1);
        assert!(result.activity);
        let line = router.spawn("pages").unwrap().visible(1).next().unwrap();
        assert_eq!(line.text(), "Alice pages: hello");
        assert_eq!(line.highlights[0].foreground.as_deref(), Some("magenta"));
        assert!(router.main().visible(1).next().is_none());
    }

    #[test]
    fn copy_keeps_main_and_bounded_scrollbacks_are_independent() {
        let mut router = OutputRouter::new(2);
        router
            .trigger_set_mut()
            .add(TriggerRule::literal(
                "ooc",
                "[OOC]",
                vec![TriggerAction::CopyTo("ooc".into())],
            ))
            .unwrap();
        for line in ["one", "[OOC] two", "three"] {
            router.route_ansi(line);
        }
        assert_eq!(
            router
                .main()
                .visible(10)
                .map(|line| line.text())
                .collect::<Vec<_>>(),
            vec!["[OOC] two", "three"]
        );
        assert_eq!(
            router
                .spawn("ooc")
                .unwrap()
                .visible(10)
                .map(|line| line.text())
                .collect::<Vec<_>>(),
            vec!["[OOC] two"]
        );
    }

    #[test]
    fn hide_suppresses_main_without_creating_a_spawn() {
        let mut router = OutputRouter::new(2);
        router
            .trigger_set_mut()
            .add(TriggerRule::literal(
                "noise",
                "secret",
                vec![TriggerAction::Hide],
            ))
            .unwrap();
        let result = router.route_ansi("secret message");
        assert!(!result.main_visible);
        assert!(result.spawns.is_empty());
        assert_eq!(router.spawn_names().count(), 0);
        assert!(router.main().visible(1).next().is_none());
    }
}
