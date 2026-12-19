//! User-facing command aliases, keyboard macros and output triggers.
//!
//! The module deliberately keeps automation independent from the renderer and
//! network code. The application can evaluate an alias before sending a
//! command and evaluate triggers after decoding a server message.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// A keyboard shortcut that sends a command after alias expansion.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MacroRule {
    pub key: String,
    pub command: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

impl MacroRule {
    pub fn new(key: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            command: command.into(),
            enabled: true,
        }
    }
}

/// A command alias. `template` may contain `$1` through `$9`, `$rest`, or `$*`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AliasRule {
    pub name: String,
    pub template: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

impl AliasRule {
    pub fn new(name: impl Into<String>, template: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            template: template.into(),
            enabled: true,
        }
    }
}

/// A collection of aliases. Expansion is intentionally a single pass so a
/// typo cannot create an alias recursion loop.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AliasTable {
    rules: Vec<AliasRule>,
}

impl AliasTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, rule: AliasRule) {
        if let Some(existing) = self.rules.iter_mut().find(|r| r.name == rule.name) {
            *existing = rule;
        } else {
            self.rules.push(rule);
        }
    }

    pub fn remove(&mut self, name: &str) -> Option<AliasRule> {
        self.rules
            .iter()
            .position(|r| r.name == name)
            .map(|i| self.rules.remove(i))
    }

    pub fn iter(&self) -> impl Iterator<Item = &AliasRule> {
        self.rules.iter()
    }

    pub fn from_rules(rules: impl IntoIterator<Item = AliasRule>) -> Self {
        let mut table = Self::new();
        for rule in rules {
            table.add(rule);
        }
        table
    }

    /// Expand the first command word once. `None` means no enabled alias
    /// matched. A parse error is returned for an unterminated quote or escape.
    pub fn expand(&self, input: &str) -> Result<Option<String>, CommandParseError> {
        let words = parse_command(input)?;
        let Some(command) = words.first() else {
            return Ok(None);
        };
        let Some(rule) = self.rules.iter().find(|r| r.enabled && r.name == *command) else {
            return Ok(None);
        };
        let args = &words[1..];
        // `$*` is the complete argument tail. `$rest` is the tail after the
        // first positional argument, which makes templates such as
        // `whisper $1=$rest` convenient.
        let rest = args.get(1..).unwrap_or_default().join(" ");
        let all_args = args.join(" ");
        let mut expanded = String::new();
        let chars: Vec<char> = rule.template.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '$' {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    expanded.push_str(&all_args);
                    i += 2;
                    continue;
                }
                if chars[i..].starts_with(&['$', 'r', 'e', 's', 't']) {
                    expanded.push_str(&rest);
                    i += 5;
                    continue;
                }
                if i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                    let index = chars[i + 1].to_digit(10).unwrap_or(0) as usize;
                    if index > 0 {
                        if let Some(arg) = args.get(index - 1) {
                            expanded.push_str(arg);
                        }
                        i += 2;
                        continue;
                    }
                }
            }
            expanded.push(chars[i]);
            i += 1;
        }
        Ok(Some(expanded))
    }
}

/// Parse shell-like words while retaining only their logical values. Quotes
/// are useful for aliases such as `tell "Alice Bob" hello`.
pub fn parse_command(input: &str) -> Result<Vec<String>, CommandParseError> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut started = false;
    for c in input.chars() {
        if escaped {
            word.push(c);
            escaped = false;
            started = true;
            continue;
        }
        match quote {
            Some(q) if c == q => {
                quote = None;
                started = true;
            }
            Some('"') | Some('\'') => {
                if c == '\\' {
                    escaped = true;
                } else {
                    word.push(c);
                }
                started = true;
            }
            None if c == '\\' => {
                escaped = true;
                started = true;
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                word.push(c);
                started = true;
            }
            _ => unreachable!(),
        }
    }
    if escaped {
        return Err(CommandParseError::TrailingEscape);
    }
    if quote.is_some() {
        return Err(CommandParseError::UnterminatedQuote);
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandParseError {
    UnterminatedQuote,
    TrailingEscape,
}

impl fmt::Display for CommandParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnterminatedQuote => f.write_str("unterminated quote"),
            Self::TrailingEscape => f.write_str("trailing escape"),
        }
    }
}
impl std::error::Error for CommandParseError {}

/// A trigger pattern. Literal patterns are compiled as escaped regular
/// expressions, so both pattern kinds have consistent match offsets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TriggerPattern {
    Literal(String),
    Regex(String),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlignment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

/// Space around a triggered block, in terminal rows and columns.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct TextPadding {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

impl std::fmt::Display for TextPadding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{},{},{},{}",
            self.top, self.right, self.bottom, self.left
        )
    }
}

impl std::str::FromStr for TextPadding {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            "Use padding:top,right,bottom,left with four nonnegative integers up to 65535"
                .to_owned()
        };
        let mut sides = value.split(',');
        let mut next = || {
            sides
                .next()
                .and_then(|side| side.parse().ok())
                .ok_or_else(invalid)
        };
        let padding = Self {
            top: next()?,
            right: next()?,
            bottom: next()?,
            left: next()?,
        };
        if sides.next().is_some() {
            return Err(invalid());
        }
        Ok(padding)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TriggerAction {
    Align(TextAlignment),
    Padding(TextPadding),
    Border,
    Bell,
    Highlight {
        foreground: Option<String>,
        background: Option<String>,
    },
    MoveTo(String),
    CopyTo(String),
    Hide,
    Activity,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TriggerRule {
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    pub pattern: TriggerPattern,
    #[serde(default = "default_case_sensitive")]
    pub case_sensitive: bool,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub actions: Vec<TriggerAction>,
    #[serde(default)]
    pub suppress: bool,
}

impl TriggerRule {
    pub fn literal(
        name: impl Into<String>,
        text: impl Into<String>,
        actions: Vec<TriggerAction>,
    ) -> Self {
        Self {
            name: name.into(),
            enabled: true,
            pattern: TriggerPattern::Literal(text.into()),
            case_sensitive: true,
            priority: 0,
            actions,
            suppress: false,
        }
    }

    pub fn compile(&self) -> Result<CompiledTrigger, TriggerCompileError> {
        let source = match &self.pattern {
            TriggerPattern::Literal(text) => regex::escape(text),
            TriggerPattern::Regex(source) => source.clone(),
        };
        let regex = regex::RegexBuilder::new(&source)
            .case_insensitive(!self.case_sensitive)
            .build()
            .map_err(TriggerCompileError::InvalidRegex)?;
        Ok(CompiledTrigger {
            name: self.name.clone(),
            enabled: self.enabled,
            priority: self.priority,
            actions: self.actions.clone(),
            suppress: self.suppress,
            regex,
        })
    }
}

#[derive(Debug)]
pub enum TriggerCompileError {
    InvalidRegex(regex::Error),
}
impl fmt::Display for TriggerCompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRegex(e) => write!(f, "invalid trigger expression: {e}"),
        }
    }
}
impl std::error::Error for TriggerCompileError {}

#[derive(Clone, Debug)]
pub struct CompiledTrigger {
    pub name: String,
    pub enabled: bool,
    pub priority: i32,
    pub actions: Vec<TriggerAction>,
    pub suppress: bool,
    regex: Regex,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TriggerMatch {
    pub name: String,
    pub text: String,
    /// Byte offsets in the ANSI-stripped UTF-8 input.
    pub start: usize,
    pub end: usize,
    /// Capturing groups, excluding the complete match at index zero.
    pub captures: Vec<String>,
    pub actions: Vec<TriggerAction>,
    pub suppress: bool,
}

impl CompiledTrigger {
    pub fn apply(&self, input: &str) -> Option<TriggerMatch> {
        self.apply_plain(&strip_ansi(input))
    }

    fn apply_plain(&self, plain: &str) -> Option<TriggerMatch> {
        if !self.enabled {
            return None;
        }
        let captures = self.regex.captures(plain)?;
        let full = captures.get(0)?;
        Some(TriggerMatch {
            name: self.name.clone(),
            text: full.as_str().to_owned(),
            start: full.start(),
            end: full.end(),
            captures: captures
                .iter()
                .skip(1)
                .map(|m| m.map_or_else(String::new, |m| m.as_str().to_owned()))
                .collect(),
            actions: self.actions.clone(),
            suppress: self.suppress,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct TriggerSet {
    triggers: Vec<CompiledTrigger>,
}

impl TriggerSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, rule: TriggerRule) -> Result<(), TriggerCompileError> {
        let compiled = rule.compile()?;
        if let Some(existing) = self.triggers.iter_mut().find(|t| t.name == compiled.name) {
            *existing = compiled;
        } else {
            self.triggers.push(compiled);
        }
        self.triggers.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Option<CompiledTrigger> {
        self.triggers
            .iter()
            .position(|t| t.name == name)
            .map(|i| self.triggers.remove(i))
    }

    pub fn evaluate(&self, input: &str) -> Vec<TriggerMatch> {
        let mut matches = Vec::new();
        let plain = strip_ansi(input);
        for trigger in &self.triggers {
            if let Some(found) = trigger.apply_plain(&plain) {
                let suppress = found.suppress;
                matches.push(found);
                if suppress {
                    break;
                }
            }
        }
        matches
    }
}

/// A serializable group of aliases, macros and triggers at one inheritance level.
/// Rules with the same name replace earlier rules when inherited.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AutomationRules {
    #[serde(default)]
    pub macros: Vec<MacroRule>,
    #[serde(default)]
    pub aliases: Vec<AliasRule>,
    #[serde(default)]
    pub triggers: Vec<TriggerRule>,
}

impl AutomationRules {
    pub fn add_macro(&mut self, rule: MacroRule) {
        if let Some(existing) = self.macros.iter_mut().find(|r| r.key == rule.key) {
            *existing = rule;
        } else {
            self.macros.push(rule);
        }
    }

    pub fn remove_macro(&mut self, key: &str) -> Option<MacroRule> {
        self.macros
            .iter()
            .position(|r| r.key == key)
            .map(|i| self.macros.remove(i))
    }

    pub fn add_alias(&mut self, rule: AliasRule) {
        if let Some(existing) = self.aliases.iter_mut().find(|r| r.name == rule.name) {
            *existing = rule;
        } else {
            self.aliases.push(rule);
        }
    }

    pub fn add_trigger(&mut self, rule: TriggerRule) {
        if let Some(existing) = self.triggers.iter_mut().find(|r| r.name == rule.name) {
            *existing = rule;
        } else {
            self.triggers.push(rule);
        }
    }

    pub fn remove_alias(&mut self, name: &str) -> Option<AliasRule> {
        self.aliases
            .iter()
            .position(|r| r.name == name)
            .map(|i| self.aliases.remove(i))
    }

    pub fn remove_trigger(&mut self, name: &str) -> Option<TriggerRule> {
        self.triggers
            .iter()
            .position(|r| r.name == name)
            .map(|i| self.triggers.remove(i))
    }

    pub fn alias_table(&self) -> AliasTable {
        AliasTable::from_rules(self.aliases.clone())
    }

    pub fn trigger_set(&self) -> Result<TriggerSet, TriggerCompileError> {
        let mut set = TriggerSet::new();
        for rule in &self.triggers {
            // Disabled rules can be retained as drafts without preventing
            // unrelated active rules from running.
            if rule.enabled {
                set.add(rule.clone())?;
            }
        }
        Ok(set)
    }
}

/// Rule storage with the inheritance order global, world, then character.
/// Character rules are nested under their world so the JSON representation is
/// easy to edit and stable across renames of unrelated worlds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AutomationRegistry {
    #[serde(default)]
    pub global: AutomationRules,
    #[serde(default)]
    pub worlds: BTreeMap<String, AutomationRules>,
    #[serde(default)]
    pub characters: BTreeMap<String, BTreeMap<String, AutomationRules>>,
}

impl AutomationRegistry {
    pub fn global_mut(&mut self) -> &mut AutomationRules {
        &mut self.global
    }
    pub fn world_mut(&mut self, world: impl Into<String>) -> &mut AutomationRules {
        self.worlds.entry(world.into()).or_default()
    }
    pub fn character_mut(
        &mut self,
        world: impl Into<String>,
        character: impl Into<String>,
    ) -> &mut AutomationRules {
        self.characters
            .entry(world.into())
            .or_default()
            .entry(character.into())
            .or_default()
    }

    /// Return the merged rules for a session. A child rule with the same name
    /// replaces its parent, including an explicitly disabled rule.
    pub fn effective(&self, world: Option<&str>, character: Option<&str>) -> AutomationRules {
        let mut result = self.global.clone();
        if let Some(world_id) = world {
            if let Some(world_rules) = self.worlds.get(world_id) {
                merge_rules(&mut result, world_rules);
            }
            if let Some(character_id) = character
                && let Some(characters) = self.characters.get(world_id)
                && let Some(character_rules) = characters.get(character_id)
            {
                merge_rules(&mut result, character_rules);
            }
        }
        result
    }

    pub fn effective_aliases(&self, world: Option<&str>, character: Option<&str>) -> AliasTable {
        self.effective(world, character).alias_table()
    }

    pub fn effective_triggers(
        &self,
        world: Option<&str>,
        character: Option<&str>,
    ) -> Result<TriggerSet, TriggerCompileError> {
        self.effective(world, character).trigger_set()
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

fn merge_rules(target: &mut AutomationRules, source: &AutomationRules) {
    for rule in &source.macros {
        target.add_macro(rule.clone());
    }
    for rule in &source.aliases {
        target.add_alias(rule.clone());
    }
    for rule in &source.triggers {
        target.add_trigger(rule.clone());
    }
}

fn default_enabled() -> bool {
    true
}
fn default_case_sensitive() -> bool {
    true
}

/// Strip supported ANSI/VT control sequences before matching trigger text.
/// The returned string retains ordinary Unicode and control characters such as
/// newlines, while styling and terminal commands are removed.
pub fn strip_ansi(input: &str) -> String {
    let mut chars = input.chars().peekable();
    let mut out = String::with_capacity(input.len());
    while let Some(c) = chars.next() {
        let control = if c == '\u{1b}' {
            match chars.next() {
                Some('[') => Some('['),
                Some(']') => Some(']'),
                // Preserve a non-ASCII character following an unknown escape.
                Some(next) if !next.is_ascii() => {
                    out.push(next);
                    None
                }
                _ => None,
            }
        } else if c == '\u{9b}' {
            Some('[')
        } else {
            out.push(c);
            None
        };
        match control {
            Some('[') => {
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_stripping_preserves_unicode_and_removes_terminal_commands() {
        assert_eq!(strip_ansi("ě؛界\x1b[31mred\x1b[0m"), "ě؛界red");
        assert_eq!(strip_ansi("a\u{9b}31mb\x1b]title\x07c"), "abc");
        assert_eq!(strip_ansi("a\x1b]title\x1b\\b"), "ab");
    }

    #[test]
    fn disabled_invalid_trigger_does_not_block_active_rules() {
        let mut rules = AutomationRules::default();
        let mut draft = TriggerRule::literal("draft", "", vec![]);
        draft.pattern = TriggerPattern::Regex("[".into());
        draft.enabled = false;
        rules.add_trigger(draft);
        rules.add_trigger(TriggerRule::literal(
            "active",
            "hello",
            vec![TriggerAction::Bell],
        ));
        let set = rules.trigger_set().unwrap();
        assert_eq!(set.evaluate("\x1b[31mhello\x1b[0m")[0].name, "active");
    }

    #[test]
    fn aliases_expand_quotes_and_arguments_once() {
        let mut aliases = AliasTable::new();
        aliases.add(AliasRule::new("at", "attack $1 $rest"));
        aliases.add(AliasRule::new("attack", "should-not-reexpand"));
        assert_eq!(
            aliases.expand("at \"red goblin\" now").unwrap(),
            Some("attack red goblin now".into())
        );
        assert_eq!(
            aliases.expand("attack target").unwrap(),
            Some("should-not-reexpand".into())
        );
    }

    #[test]
    fn aliases_reject_unfinished_input() {
        let aliases = AliasTable::new();
        assert_eq!(
            aliases.expand("say \"").unwrap_err(),
            CommandParseError::UnterminatedQuote
        );
    }

    #[test]
    fn trigger_matches_ansi_free_text_and_captures() {
        let rule = TriggerRule {
            name: "page".into(),
            enabled: true,
            pattern: TriggerPattern::Regex(r"^(\w+) pages: (.*)$".into()),
            case_sensitive: true,
            priority: 4,
            actions: vec![TriggerAction::Bell],
            suppress: false,
        };
        let compiled = rule.compile().unwrap();
        let found = compiled.apply("\x1b[35mAlice pages: hello\x1b[0m").unwrap();
        assert_eq!(found.captures, vec!["Alice", "hello"]);
    }

    #[test]
    fn trigger_priority_and_suppression_are_deterministic() {
        let mut set = TriggerSet::new();
        let mut high = TriggerRule::literal("high", "alert", vec![TriggerAction::Activity]);
        high.priority = 10;
        high.suppress = true;
        set.add(high).unwrap();
        set.add(TriggerRule::literal(
            "low",
            "alert",
            vec![TriggerAction::Bell],
        ))
        .unwrap();
        let found = set.evaluate("alert");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "high");
    }

    #[test]
    fn scoped_rules_inherit_and_override_by_name() {
        let mut registry = AutomationRegistry::default();
        registry.global_mut().add_alias(AliasRule::new("l", "look"));
        registry.global_mut().add_trigger(TriggerRule::literal(
            "attention",
            "ping",
            vec![TriggerAction::Bell],
        ));
        registry
            .world_mut("alpha")
            .add_alias(AliasRule::new("l", "look around"));
        registry.world_mut("alpha").add_alias(AliasRule {
            name: "global_only".into(),
            template: "say global".into(),
            enabled: false,
        });
        registry
            .character_mut("alpha", "hero")
            .add_alias(AliasRule::new("l", "look at room"));
        registry
            .character_mut("alpha", "hero")
            .add_trigger(TriggerRule::literal(
                "attention",
                "urgent",
                vec![TriggerAction::Activity],
            ));

        let aliases = registry.effective_aliases(Some("alpha"), Some("hero"));
        assert_eq!(aliases.expand("l").unwrap(), Some("look at room".into()));
        assert_eq!(aliases.expand("global_only").unwrap(), None); // child disabled rule masks absent parent
        assert_eq!(
            registry
                .effective_aliases(Some("other"), None)
                .expand("l")
                .unwrap(),
            Some("look".into())
        );
        let triggers = registry
            .effective_triggers(Some("alpha"), Some("hero"))
            .unwrap();
        assert_eq!(triggers.evaluate("ping urgent")[0].name, "attention");
        assert_eq!(triggers.evaluate("ping urgent")[0].text, "urgent");
    }

    #[test]
    fn registry_round_trips_as_editable_json() {
        let mut registry = AutomationRegistry::default();
        registry
            .world_mut("alpha")
            .add_alias(AliasRule::new("at", "attack $*"));
        registry
            .character_mut("alpha", "hero")
            .add_trigger(TriggerRule::literal(
                "page",
                "pages you",
                vec![TriggerAction::Bell],
            ));
        let encoded = registry.to_json().unwrap();
        let decoded = AutomationRegistry::from_json(&encoded).unwrap();
        assert_eq!(
            decoded
                .effective_aliases(Some("alpha"), None)
                .expand("at goblin")
                .unwrap(),
            Some("attack goblin".into())
        );
        assert_eq!(
            decoded
                .effective_triggers(Some("alpha"), Some("hero"))
                .unwrap()
                .evaluate("pages you")
                .len(),
            1
        );
    }
}
