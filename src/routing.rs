//! Trigger-driven output routing for the main pane and named spawn panes.

use crate::automation::{TriggerAction, TriggerMatch, TriggerSet, strip_ansi};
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
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        let plain = text.into();
        Self {
            raw: plain.clone(),
            timestamp: unix_seconds(),
            plain,
            highlights: Vec::new(),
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
        matched: &str,
        foreground: Option<String>,
        background: Option<String>,
    ) {
        if matched.is_empty() {
            return;
        }
        if let Some(start) = self.plain.find(matched) {
            self.highlights.push(HighlightRange {
                start,
                end: start + matched.len(),
                foreground,
                background,
            });
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RouteResult {
    pub main_visible: bool,
    pub spawns: Vec<String>,
    pub bells: usize,
    pub activity: bool,
    pub matches: Vec<TriggerMatch>,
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
        for matched in &matches {
            for action in &matched.actions {
                match action {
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
                        line.highlight_match(&matched.text, foreground.clone(), background.clone());
                    }
                }
            }
        }
        let weight = line.raw.len()
            + line.plain.len()
            + std::mem::size_of::<StyledLine>()
            + line.highlights.len() * std::mem::size_of::<HighlightRange>();
        if result.main_visible {
            self.main
                .push_weighted(line.clone(), weight, 16 * 1024 * 1024);
        }
        for name in destinations {
            self.ensure_spawn(name.clone())
                .push_weighted(line.clone(), weight, 16 * 1024 * 1024);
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
