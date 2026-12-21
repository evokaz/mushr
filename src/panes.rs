//! Pane state and local commands shared by the terminal application.

use crate::{
    ansi::Cell,
    automation::{
        AliasRule, AliasTable, AutomationRegistry, MacroRule, TextAlignment, TriggerAction,
        TriggerPattern, TriggerRule, parse_command,
    },
    buffer::Scrollback,
    config::ConfigStore,
    input::InputBuffer,
    layout::{Layout, LayoutNode, Rect, SplitDirection},
    routing::{OutputRouter, StyledLine},
};
use serde::{Deserialize, Serialize};
use std::{cell::Cell as MutCell, collections::BTreeMap, collections::BTreeSet, fs, path::PathBuf};
#[path = "recovery.rs"]
mod recovery;
#[path = "selection.rs"]
mod selection;
#[path = "pane_view.rs"]
mod view;

pub const MENU: &[(&str, &str)] = &[
    ("Rule scope", "scope <global|world|character>"),
    ("List aliases", "alias list"),
    ("Add alias", "alias add <name> <template>"),
    ("Preview alias", "alias preview <command>"),
    ("List triggers", "trigger list"),
    (
        "Add trigger",
        "trigger add <name> literal|regex <pattern> <actions>",
    ),
    ("Preview trigger", "trigger preview <text>"),
    (
        "Trigger case",
        "trigger case <name> <sensitive|insensitive>",
    ),
    ("Trigger suppression", "trigger suppress <name> <on|off>"),
    ("List macros", "macro list"),
    ("Add macro", "macro add <key> <command>"),
    ("Swap panes", "pane swap <name>"),
    ("Reset layout", "pane reset"),
    ("Unread separator", "pane unread <on|off>"),
    ("Timestamps", "timestamps <on|off>"),
    ("Scrollback", "pane limit <lines>"),
    ("Split pane", "pane split <h|v> [name]"),
    ("Remove pane", "pane remove <name>"),
    ("Hide pane", "pane hide <name>"),
    ("Reopen pane", "pane reopen <name>"),
    ("Rename pane", "pane title <name> <title>"),
    ("Focus pane", "pane move <name>"),
    ("Resize pane", "pane resize <ratio>"),
    ("Toggle history split", "pane history"),
    ("Next pane", "pane next"),
    ("Scroll up", "scroll up"),
    ("Scroll down", "scroll down"),
    ("Live output", "scroll live"),
    ("Save pane settings", "save"),
    ("Reload settings", "reload"),
    ("Dock pane", "pane dock <name> <left|right|above|below>"),
    ("Text origin", "pane origin <name> <top|bottom>"),
];

const DEFAULT_SCROLLBACK: usize = 10_000;

/// Where short blocks of pane output are anchored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextOrigin {
    Top,
    #[default]
    Bottom,
}

#[derive(Default)]
struct Unread {
    count: usize,
    // Includes live output after focus returns, so the separator stays put.
    lines_since_first: usize,
}

pub struct Panes {
    store: ConfigStore,
    world: Option<String>,
    character: Option<String>,
    registry: AutomationRegistry,
    aliases: AliasTable,
    router: OutputRouter,
    recovery: Option<recovery::Recovery>,
    output_changed: bool,
    layout: Layout,
    active: String,
    input: InputBuffer,

    background: bool,
    unread: BTreeMap<String, Unread>,
    titles: BTreeMap<String, String>,
    hidden: BTreeMap<String, bool>,
    separator_disabled: bool,
    timestamps: bool,
    history_views: BTreeSet<String>,
    origins: BTreeMap<String, TextOrigin>,
    drag: Option<view::Drag>,
    copy: std::cell::RefCell<view::CopyState>,
    scope: String,
    scrollback_limit: usize,
    last_width: MutCell<usize>,
    last_height: MutCell<usize>,
}

impl Panes {
    pub fn new(
        store: &ConfigStore,
        world: Option<&str>,
        character: Option<&str>,
    ) -> Result<Self, String> {
        let registry = load_registry(store)?;
        let effective = registry.effective(world, character);
        let triggers = effective
            .trigger_set()
            .map_err(|error| format!("invalid trigger configuration: {error}"))?;
        let layout = load_layout(store, world, character)?;
        let active = layout.pane_ids().next().unwrap_or("main").to_owned();
        let history_limit = store
            .load_settings()
            .map_err(|e| e.to_string())?
            .history
            .limit;
        let metadata = load_metadata(store, world, character)?;
        let scrollback_limit = metadata
            .scrollback_limit
            .unwrap_or(DEFAULT_SCROLLBACK)
            .max(1);
        let mut router = OutputRouter::new(scrollback_limit);
        *router.trigger_set_mut() = triggers;
        Ok(Self {
            store: store.clone(),
            world: world.map(str::to_owned),
            character: character.map(str::to_owned),
            aliases: effective.alias_table(),
            registry,
            router,
            recovery: None,
            output_changed: false,
            layout,
            active,
            input: InputBuffer::with_history_capacity(history_limit),

            background: false,
            unread: BTreeMap::new(),
            titles: metadata.titles,
            hidden: metadata.hidden,
            separator_disabled: metadata.separator_disabled,
            timestamps: metadata.timestamps,
            history_views: metadata.history_views,
            origins: metadata.origins,
            drag: None,
            copy: Default::default(),
            scope: if character.is_some() {
                "character"
            } else if world.is_some() {
                "world"
            } else {
                "global"
            }
            .into(),
            scrollback_limit,
            last_width: MutCell::new(0),
            last_height: MutCell::new(0),
        })
    }

    pub fn active(&self) -> &str {
        &self.active
    }
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn layout_mut(&mut self) -> &mut Layout {
        &mut self.layout
    }
    pub fn router(&self) -> &OutputRouter {
        &self.router
    }
    pub fn router_mut(&mut self) -> &mut OutputRouter {
        self.output_changed = true;
        &mut self.router
    }
    pub fn input(&self) -> &InputBuffer {
        &self.input
    }
    pub fn input_mut(&mut self) -> &mut InputBuffer {
        &mut self.input
    }
    pub fn edit_scope(&self) -> &str {
        &self.scope
    }
    pub fn edit_target(&self) -> (Option<&str>, Option<&str>) {
        match self.edit_scope() {
            "character" => (self.world.as_deref(), self.character.as_deref()),
            "world" => (self.world.as_deref(), None),
            _ => (None, None),
        }
    }
    pub fn available_scopes(&self) -> &'static [&'static str] {
        if self.world.is_some() && self.character.is_some() {
            &["global", "world", "character"]
        } else if self.world.is_some() {
            &["global", "world"]
        } else {
            &["global"]
        }
    }
    fn edit_rules(&self) -> Option<&crate::automation::AutomationRules> {
        match self.scope.as_str() {
            "global" => Some(&self.registry.global),
            "world" => self
                .world
                .as_ref()
                .and_then(|w| self.registry.worlds.get(w)),
            "character" => self
                .world
                .as_ref()
                .and_then(|w| self.registry.characters.get(w))
                .and_then(|c| self.character.as_ref().and_then(|id| c.get(id))),
            _ => None,
        }
    }
    pub fn edit_macros(&self) -> &[MacroRule] {
        self.edit_rules().map_or(&[], |r| r.macros.as_slice())
    }

    fn find_macro(&self, key: &str) -> Option<(&MacroRule, &'static str)> {
        let world = self.world.as_ref();
        let character_rules = world
            .and_then(|w| self.registry.characters.get(w))
            .and_then(|c| c.get(self.character.as_ref()?));
        let world_rules = world.and_then(|w| self.registry.worlds.get(w));
        [
            ("character", character_rules),
            ("world", world_rules),
            ("global", Some(&self.registry.global)),
        ]
        .into_iter()
        .find_map(|(origin, rules)| {
            let rule = rules?
                .macros
                .iter()
                .find(|r| r.key.eq_ignore_ascii_case(key))?;
            Some((rule, origin))
        })
    }

    pub fn effective_macros(&self) -> Vec<(MacroRule, &'static str)> {
        self.registry
            .effective(self.world.as_deref(), self.character.as_deref())
            .macros
            .into_iter()
            .map(|rule| {
                let origin = self.find_macro(&rule.key).unwrap().1;
                (rule, origin)
            })
            .collect()
    }

    pub fn macro_command_for_key(&self, key: &str) -> Option<String> {
        let (rule, _) = self.find_macro(key)?;
        rule.enabled.then(|| rule.command.clone())
    }

    pub fn edit_aliases(&self) -> &[AliasRule] {
        self.edit_rules().map_or(&[], |r| r.aliases.as_slice())
    }
    pub fn effective_aliases(&self) -> Vec<(AliasRule, &'static str)> {
        self.aliases
            .iter()
            .map(|rule| (rule.clone(), self.rule_origin(&rule.name, false)))
            .collect()
    }

    pub fn effective_triggers(&self) -> Vec<(TriggerRule, &'static str)> {
        let mut rules = self
            .registry
            .effective(self.world.as_deref(), self.character.as_deref())
            .triggers;
        rules.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.name.cmp(&b.name))
        });
        rules
            .into_iter()
            .map(|rule| {
                let origin = self.rule_origin(&rule.name, true);
                (rule, origin)
            })
            .collect()
    }

    fn rule_origin(&self, name: &str, trigger: bool) -> &'static str {
        let contains = |rules: &crate::automation::AutomationRules| {
            if trigger {
                rules.triggers.iter().any(|r| r.name == name)
            } else {
                rules.aliases.iter().any(|r| r.name == name)
            }
        };
        if self
            .world
            .as_ref()
            .and_then(|w| self.registry.characters.get(w))
            .and_then(|c| self.character.as_ref().and_then(|id| c.get(id)))
            .is_some_and(contains)
        {
            "character"
        } else if self
            .world
            .as_ref()
            .and_then(|w| self.registry.worlds.get(w))
            .is_some_and(contains)
        {
            "world"
        } else {
            "global"
        }
    }
    pub fn separator_enabled(&self) -> bool {
        !self.separator_disabled
    }
    pub fn timestamps_enabled(&self) -> bool {
        self.timestamps
    }
    pub fn edit_triggers(&self) -> &[crate::automation::TriggerRule] {
        self.edit_rules().map_or(&[], |r| r.triggers.as_slice())
    }

    pub fn move_trigger_priority(&mut self, name: &str, upward: bool) -> Result<(), String> {
        let mut rows = self.effective_triggers();
        let index = rows
            .iter()
            .position(|(r, _)| r.name == name)
            .ok_or("Trigger unavailable")?;
        let Some(top) = (if upward {
            index.checked_sub(1)
        } else {
            Some(index)
        }) else {
            return Ok(());
        };
        if top + 1 >= rows.len() {
            return Ok(());
        }
        let mut priorities: Vec<_> = rows.iter().map(|(r, _)| r.priority).collect();
        rows.swap(top, top + 1);
        // Keep the existing priority slots. Resolve name-order ties outward
        // from the moved pair, leaving other priorities intact.
        let pivot = if upward { top + 1 } else { top };
        for i in (0..pivot).rev() {
            let gap = i32::from(rows[i].0.name > rows[i + 1].0.name);
            let min = priorities[i + 1]
                .checked_add(gap)
                .ok_or("Maximum priority reached")?;
            priorities[i] = priorities[i].max(min);
        }
        for i in pivot + 1..rows.len() {
            let gap = i32::from(rows[i - 1].0.name > rows[i].0.name);
            let max = priorities[i - 1]
                .checked_sub(gap)
                .ok_or("Minimum priority reached")?;
            priorities[i] = priorities[i].min(max);
        }
        let mut changes = BTreeMap::new();
        for ((rule, origin), priority) in rows.into_iter().zip(priorities) {
            if priority != rule.priority {
                if origin != self.edit_scope() {
                    return Err(format!("Cannot change {} in {origin} scope", rule.name));
                }
                changes.insert(rule.name, priority);
            }
        }
        self.modify_scope(|rules| {
            for rule in &mut rules.triggers {
                if let Some(priority) = changes.get(&rule.name) {
                    rule.priority = *priority;
                }
            }
        })
    }

    pub fn text_origin(&self, pane: &str) -> TextOrigin {
        self.origins.get(pane).copied().unwrap_or_default()
    }

    pub fn title(&self, pane: &str) -> Option<&str> {
        self.titles.get(pane).map(String::as_str)
    }
    pub fn set_background(&mut self, background: bool) {
        self.background = background;
    }
    pub fn unread(&self, pane: &str) -> usize {
        self.unread.get(pane).map_or(0, |state| state.count)
    }
    pub fn clear_unread(&mut self, pane: &str) {
        self.unread.remove(pane);
    }
    pub fn has_unread(&self) -> bool {
        !self.unread.is_empty()
    }
    pub fn clear_all_unread(&mut self) {
        self.unread.clear();
    }
    pub fn set_timestamps(&mut self, enabled: bool) {
        self.timestamps = enabled;
    }
    pub fn hidden(&self, pane: &str) -> bool {
        self.hidden.get(pane).copied().unwrap_or(false)
    }
    pub fn scrollback_limit(&self) -> usize {
        self.scrollback_limit
    }
    pub fn line(&mut self, cells: Vec<Cell>) -> (bool, bool) {
        self.line_with_log(cells).0
    }

    /// Route once and render the same highlight ranges for the transcript.
    pub fn line_with_log(&mut self, cells: Vec<Cell>) -> ((bool, bool), String) {
        let raw = cells_to_raw(&cells);
        let result = self.router_mut().route_ansi(&raw);
        self.record_output(&result);
        let logged = if result.highlights.is_empty() {
            let mut raw = raw;
            if cells.last().is_some_and(|cell| !cell.style.is_empty()) {
                raw.push_str("\x1b[0m");
            }
            raw
        } else {
            highlighted_cells_to_raw(&cells, &result.highlights)
        };
        ((result.bells > 0, result.activity), logged)
    }
    fn record_output(&mut self, result: &crate::routing::RouteResult) {
        self.ensure_trigger_panes(&result.spawns);
        for pane in result
            .spawns
            .iter()
            .map(String::as_str)
            .chain(result.main_visible.then_some("main"))
        {
            if self.background || self.scrollback(pane).is_some_and(|s| !s.at_live()) {
                let state = self.unread.entry(pane.into()).or_default();
                state.count += 1;
                state.lines_since_first += 1;
            } else if let Some(state) = self.unread.get_mut(pane) {
                state.lines_since_first += 1;
            }
        }
    }
    pub fn gmcp(&mut self, package: &str, payload: &str) -> (bool, bool) {
        let text = format!("{package} {payload}");
        let matches = self.router.trigger_set().evaluate(&text);
        let bell = matches.iter().any(|matched| {
            matched
                .actions
                .iter()
                .any(|action| matches!(action, TriggerAction::Bell))
        });
        let activity = matches.iter().any(|matched| {
            matched
                .actions
                .iter()
                .any(|action| matches!(action, TriggerAction::Activity))
        });
        let routed = matches.iter().any(|matched| {
            matched
                .actions
                .iter()
                .any(|action| matches!(action, TriggerAction::MoveTo(_) | TriggerAction::CopyTo(_)))
        });
        if routed {
            let result = self.router_mut().route_ansi(&text);
            self.record_output(&result);
        }
        (bell, activity)
    }
    pub fn expand(&self, input: &str) -> Result<String, String> {
        if !self
            .aliases
            .iter()
            .any(|a| a.enabled && Some(a.name.as_str()) == input.split_whitespace().next())
        {
            return Ok(input.into());
        }
        self.aliases
            .expand(input)
            .map_err(|e| e.to_string())
            .map(|value| value.unwrap_or_else(|| input.to_owned()))
    }

    pub fn next(&mut self) {
        let ids: Vec<_> = self.layout.pane_ids().map(str::to_owned).collect();
        let visible: Vec<_> = ids.into_iter().filter(|id| !self.hidden(id)).collect();
        if visible.is_empty() {
            return;
        }
        if let Some(index) = visible.iter().position(|id| id == &self.active) {
            self.active = visible[(index + 1) % visible.len()].clone();
        } else if let Some(first) = visible.first() {
            self.active = first.clone();
        }
        self.clear_unread(&self.active.clone());
    }

    pub fn command(&mut self, command: &str) -> Result<String, String> {
        let command = command.trim().strip_prefix(':').unwrap_or(command.trim());
        let parts = parse_command(command).map_err(|e| e.to_string())?;
        let Some(section) = parts.first().map(String::as_str) else {
            return Ok(String::new());
        };
        if matches!(section, "alias" | "trigger" | "macro") {
            self.reload_automation()?;
        }
        match section {
            "macro" => self.macro_command(&parts),
            "alias" => self.alias_command(&parts),
            "trigger" => self.trigger_command(&parts),
            "pane" => {
                let result = self.pane_command(&parts)?;
                self.persist()?;
                Ok(result)
            }
            "scroll" => self.scroll_command(&parts),
            "scope" => self.scope_command(&parts),
            "timestamps" => self.timestamp_command(&parts),
            "reset" => {
                self.reset_state();
                self.persist()?;
                Ok("reset".to_owned())
            }
            "save" => self.persist().map(|()| "saved".to_owned()),
            "reload" => {
                self.reload_automation()?;
                Ok("reloaded".to_owned())
            }
            "help" => Ok("alias, macro, trigger, pane, scroll, save, reload".to_owned()),
            _ => Err(format!("unknown local command: {section}")),
        }
    }

    fn macro_command(&mut self, parts: &[String]) -> Result<String, String> {
        let key = |index: usize| -> Result<String, String> {
            crate::controls::normalize_key(parts.get(index).ok_or("Expected a key")?)
        };
        let command = |index: usize| -> Result<String, String> {
            let value = parts.get(index..).unwrap_or_default().join(" ");
            if value.trim().is_empty() || value.contains(['\n', '\r']) {
                return Err("Expected a single nonempty command".into());
            }
            Ok(value)
        };
        match parts.get(1).map(String::as_str) {
            Some("add") if parts.len() >= 4 => {
                let key = key(2)?;
                let command = command(3)?;
                self.modify_scope(|rules| rules.add_macro(MacroRule::new(&key, command)))?;
                Ok(format!("macro {key} saved"))
            }
            Some("edit") if parts.len() >= 5 => {
                let old = key(2)?;
                let new = key(3)?;
                let command = command(4)?;
                let index = self.edit_macros().iter().position(|r| r.key == old)
                    .ok_or_else(|| format!("No such macro at {} scope", self.scope))?;
                if old != new && self.edit_macros().iter().any(|r| r.key == new) {
                    return Err(format!("Macro {new} already exists at this scope"));
                }
                self.modify_scope(|rules| {
                    rules.macros[index].key = new.clone();
                    rules.macros[index].command = command;
                })?;
                Ok(format!("macro {new} saved"))
            }
            Some(action @ ("remove" | "enable" | "disable")) if parts.len() == 3 => {
                let key = key(2)?;
                let index = self.edit_macros().iter().position(|r| r.key == key)
                    .ok_or_else(|| format!("No such macro at {} scope", self.scope))?;
                self.modify_scope(|rules| match action {
                    "remove" => { rules.remove_macro(&key); }
                    _ => rules.macros[index].enabled = action == "enable",
                })?;
                Ok(format!("macro {key} {action}"))
            }
            Some("list") => Ok(self.effective_macros().iter()
                .map(|(r, scope)| format!("{} = {} [{}]{}", r.key, r.command, scope,
                    if r.enabled { "" } else { " (disabled)" }))
                .collect::<Vec<_>>().join("\n")),
            _ => Err("macro syntax: macro add <key> <command> | macro edit <key> <new-key> <command> | macro remove|enable|disable <key> | macro list".into()),
        }
    }

    fn alias_command(&mut self, parts: &[String]) -> Result<String, String> {
        let validate_name = |name: &String| {
            if name.is_empty()
                || name.starts_with('/')
                || name.contains(char::is_whitespace)
                || parse_command(name).as_deref() != Ok(std::slice::from_ref(name))
            {
                return Err(
                    "Use a single alias word without a leading slash, quotes or escapes".to_owned(),
                );
            }
            Ok(())
        };
        match parts.get(1).map(String::as_str) {
            Some("add") if parts.len() >= 4 => {
                let name = &parts[2];
                validate_name(name)?;
                self.modify_scope(|rules| rules.add_alias(AliasRule::new(name, parts[3..].join(" "))))?;
                Ok(format!("alias {name} saved"))
            }
            Some(action @ ("remove" | "del" | "enable" | "disable" | "edit"))
                if (action == "edit" && parts.len() >= 5) || (action != "edit" && parts.len() == 3) => {
                let name = &parts[2];
                let index = self.edit_aliases().iter().position(|r| r.name == *name)
                    .ok_or_else(|| format!("No such alias at {} scope", self.scope))?;
                match action {
                    "edit" => {
                        let new_name = &parts[3];
                        validate_name(new_name)?;
                        if new_name != name && self.aliases.iter().any(|r| r.name == *new_name) {
                            return Err(format!("Alias {new_name} already exists"));
                        }
                        self.modify_scope(|rules| {
                            let rule = &mut rules.aliases[index];
                            rule.name.clone_from(new_name);
                            rule.template = parts[4..].join(" ");
                        })?;
                        Ok(format!("alias {new_name} saved"))
                    }
                    "enable" | "disable" => {
                        self.modify_scope(|rules| rules.aliases[index].enabled = action == "enable")?;
                        Ok(format!("alias {name} {action}d"))
                    }
                    _ => {
                        self.modify_scope(|rules| { rules.remove_alias(name); })?;
                        Ok(format!("alias {name} removed"))
                    }
                }
            }
            Some("list") => Ok(self.aliases.iter().map(|r| format!("{} = {} [{}]", r.name, r.template, self.rule_origin(&r.name, false))).collect::<Vec<_>>().join("\n")),
            Some("preview") if parts.len() >= 3 => self.expand(&parts[2..].join(" ")),
            _ => Err("alias syntax: alias add <name> <template> | alias remove <name> | alias enable <name> | alias disable <name> | alias list | alias preview <command>".into()),
        }
    }

    fn trigger_command(&mut self, parts: &[String]) -> Result<String, String> {
        if parts.len() >= 3
            && matches!(
                parts[1].as_str(),
                "remove" | "enable" | "disable" | "priority" | "suppress" | "case"
            )
            && !self
                .scope_rules_mut()
                .triggers
                .iter()
                .any(|r| r.name == parts[2])
        {
            return Err(format!("No such trigger at {} scope", self.scope));
        }
        match parts.get(1).map(String::as_str) {
            Some("add") if parts.len() >= 5 => {
                if !matches!(parts[3].as_str(),"regex"|"literal"){return Err("Use literal or regex".into())}
                let pattern = if parts[3].eq_ignore_ascii_case("regex") { TriggerPattern::Regex(parts[4].clone()) } else { TriggerPattern::Literal(parts[4].clone()) };
                let (enabled, case_sensitive, priority, suppress) = parse_trigger_settings(&parts[5..])?;
                let actions = parse_actions(&parts[5..])?;
                let name = parts[2].clone();
                self.modify_scope(|rules| rules.add_trigger(TriggerRule { name: name.clone(), enabled, pattern, case_sensitive, priority, actions, suppress }))?;
                Ok(format!("trigger {} saved", name))
            }
            Some("remove") | Some("del") if parts.len() == 3 => {
                let name = parts[2].clone(); self.modify_scope(|rules| { rules.remove_trigger(&name); })?; Ok(format!("trigger {} removed", name))
            }
            Some("enable") | Some("disable") if parts.len() == 3 => { let enabled = parts[1] == "enable"; let name = parts[2].clone(); self.modify_scope(|rules| set_trigger(rules, &name, |rule| rule.enabled = enabled))?; Ok(format!("trigger {} {}", name, if enabled { "enabled" } else { "disabled" })) }
            Some("priority") if parts.len() == 4 => { let priority: i32 = parts[3].parse().map_err(|_| "trigger priority expects an integer".to_owned())?; let name = parts[2].clone(); self.modify_scope(|rules| set_trigger(rules, &name, |rule| rule.priority = priority))?; Ok(format!("trigger {} priority {}", name, priority)) }
            Some("case") if parts.len() == 4 => { let sensitive = match parts[3].as_str() { "sensitive" | "on" => true, "insensitive" | "off" => false, _ => return Err("trigger case expects sensitive or insensitive".into()) }; let name = parts[2].clone(); self.modify_scope(|rules| set_trigger(rules, &name, |rule| rule.case_sensitive = sensitive))?; Ok(format!("trigger {} case updated", name)) }
            Some("suppress") if parts.len() == 4 => { let suppress = parse_bool(&parts[3])?; let name = parts[2].clone(); self.modify_scope(|rules| set_trigger(rules, &name, |rule| rule.suppress = suppress))?; Ok(format!("trigger {} suppression updated", name)) }
            Some("preview") if parts.len() >= 3 => { let matches = self.router.trigger_set().evaluate(&parts[2..].join(" ")); if matches.is_empty() { Ok("no matches".into()) } else { Ok(matches.iter().map(|matched| format!("{}: {}", matched.name, matched.actions.iter().map(action_name).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("\n")) } }
            Some("list") => {
                let rules = self.registry.effective(self.world.as_deref(), self.character.as_deref());
                Ok(rules.triggers.iter().map(|rule| {
                    let state = if rule.enabled { "enabled" } else { "disabled" };
                    let origin = self.rule_origin(&rule.name, true);
                    let (kind, pattern) = match &rule.pattern {
                        TriggerPattern::Literal(text) => ("literal", text),
                        TriggerPattern::Regex(text) => ("regex", text),
                    };
                    let actions = rule.actions.iter().map(action_name).collect::<Vec<_>>().join(", ");
                    format!("{} [{state}, {origin}] {kind} {pattern} → {actions}", rule.name)
                }).collect::<Vec<_>>().join("\n"))
            }
            _ => Err("trigger syntax: trigger add <name> literal|regex <pattern> [bell|hide|activity|move:name|copy:name|highlight:fg|align:left/center/right|padding:top,right,bottom,left|border] | trigger enable|disable <name> | trigger priority <name> <n> | trigger case <name> sensitive|insensitive | trigger suppress <name> on|off | trigger preview <text>".into()),
        }
    }

    fn pane_command(&mut self, parts: &[String]) -> Result<String, String> {
        match parts.get(1).map(String::as_str) {
            Some("reset")=>{
self.reset_state();Ok("Layout reset".into())},
            Some("limit") if parts.len()==3=>{
self.scrollback_limit=parts[2].parse::<usize>().ok().filter(|n|*n>0).ok_or("Enter positive line limit")?;self.output_changed=true;self.router.set_capacity(self.scrollback_limit);Ok("Scrollback limit updated".into())},
            Some("origin") if parts.len() == 4 => {
                let pane = &parts[2];
                if !self.layout.contains(pane) {
                    return Err("Select an existing pane".into());
                }
                let origin = match parts[3].as_str() {
                    "top" => TextOrigin::Top,
                    "bottom" => TextOrigin::Bottom,
                    _ => return Err("Choose top or bottom".into()),
                };
                self.origins.insert(pane.clone(), origin);
                Ok(format!("{pane} text starts at the {}", parts[3]))
            }
            Some("dock") if parts.len() == 4 => {
                use crate::layout::SplitSide;
                let pane = &parts[2];
                if pane == "main" || !self.layout.contains(pane) {
                    return Err("Select an existing spawn pane".into());
                }
                let (direction, side) = match parts[3].as_str() {
                    "left" => (SplitDirection::Vertical, SplitSide::First),
                    "right" => (SplitDirection::Vertical, SplitSide::Second),
                    "above" => (SplitDirection::Horizontal, SplitSide::First),
                    "below" => (SplitDirection::Horizontal, SplitSide::Second),
                    _ => return Err("Choose left, right, above or below".into()),
                };
                self.layout
                    .reposition(pane, "main", direction, side)
                    .map_err(|e| e.to_string())?;
                self.drag = None;
                self.hidden.remove(pane);
                Ok(format!("{pane} docked {}", parts[3]))
            }
            Some("unread") if parts.len() == 3 => {
                self.separator_disabled = !parse_bool(&parts[2])?;
                Ok(format!("Unread separator {}", parts[2]))
            }
            Some("swap") if parts.len()==3&&self.layout.contains(&parts[2])=>{
if let Some(root)=self.layout.root_mut(){swap(root,&self.active,&parts[2])}
Ok("Swapped".into())},
            Some("split") if parts.len() >= 3 => {

                let direction = match parts[2].as_str() { "h" | "horizontal" => SplitDirection::Horizontal, "v" | "vertical" => SplitDirection::Vertical, _ => return Err("pane split expects h or v".into()) };
                let name = parts.get(3).cloned().unwrap_or_else(|| format!("spawn{}", self.layout.pane_ids().count()));
                self.layout.split(&self.active, direction, name.clone(), 0.5).map_err(|e| e.to_string())?;
 Ok(name)
            }
            Some("remove") if parts.len() == 3 => {
 if parts[2]=="main"||self.registry.effective(self.world.as_deref(),self.character.as_deref()).triggers.iter().flat_map(|t|&t.actions).any(|a|matches!(a,TriggerAction::CopyTo(s)|TriggerAction::MoveTo(s) if s==&parts[2])){return Err("Cannot delete main or a pane referenced by a trigger".into())}
            self.clear_unread(&parts[2]);
            self.origins.remove(&parts[2]);self.router_mut().remove_spawn(&parts[2]);self.hidden.remove(&parts[2]);self.history_views.remove(&parts[2]);self.titles.remove(&parts[2]);self.layout.remove(&parts[2]).map_err(|e| e.to_string())?;
self.next();
 Ok(parts[2].clone()) }
            Some("hide") if parts.len() == 3 => {
 if parts[2]=="main"||!self.layout.contains(&parts[2]){return Err("Select a spawn pane".into())}self.hidden.insert(parts[2].clone(), true);
self.next();
Ok(format!("{} hidden", parts[2])) }
            Some("reopen") | Some("show") if parts.len() == 3 => {
 self.hidden.remove(&parts[2]);
Ok(format!("{} reopened", parts[2])) }
            Some("title") if parts.len() >= 4 => {
 self.titles.insert(parts[2].clone(), parts[3..].join(" "));
Ok(format!("{} titled", parts[2])) }
            Some("move") if parts.len() == 3 => {
 if self.layout.contains(&parts[2]) { self.active = parts[2].clone();
self.clear_unread(&parts[2]);
Ok(parts[2].clone()) } else { Err(format!("pane not found: {}", parts[2])) } }
            Some("resize") if parts.len() == 3 => {
 let ratio: f32 = parts[2].parse().map_err(|_| "pane resize expects a ratio".to_owned())?;
self.layout.resize_split(&self.active, ratio).map_err(|e| e.to_string())?;
 Ok("resized".into()) }
            Some("history") => {
 self.split_history();
 Ok("history split toggled".into()) }
            Some("next") => {
 self.next();
Ok(self.active.clone()) }
            Some("list") => Ok(self.layout.pane_ids().map(str::to_owned).collect::<Vec<_>>().join(" ")),
            _ => Err("pane syntax: pane unread <on|off> | pane origin <name> <top|bottom> | pane dock <name> <left|right|above|below> | pane split <h|v> [name] | pane remove <name> | pane hide <name> | pane reopen <name> | pane title <name> <title> | pane move <name> | pane resize <ratio> | pane history | pane next | pane list".into()),
        }
    }

    fn scroll_command(&mut self, parts: &[String]) -> Result<String, String> {
        match parts.get(1).map(String::as_str) {
            Some("up") => self.scroll(3),
            Some("down") => self.scroll(-3),
            Some("live") => self.scroll(0),
            _ => return Err("scroll syntax: scroll up|down|live".into()),
        }
        Ok("scrolled".into())
    }

    fn scope_rules_mut(&mut self) -> &mut crate::automation::AutomationRules {
        if self.scope == "global" {
            return self.registry.global_mut();
        }
        if self.scope == "world" {
            return self.registry.world_mut(self.world.clone().unwrap());
        }
        match (&self.world, &self.character) {
            (Some(world), Some(character)) => self
                .registry
                .character_mut(world.clone(), character.clone()),
            (Some(world), None) => self.registry.world_mut(world.clone()),
            _ => self.registry.global_mut(),
        }
    }

    fn modify_scope(
        &mut self,
        edit: impl FnOnce(&mut crate::automation::AutomationRules),
    ) -> Result<(), String> {
        let prev = self.registry.clone();
        let scope = self.scope_rules_mut();
        edit(scope);
        let validation = scope.trigger_set().map(|_| ()).map_err(|e| e.to_string());
        self.commit_registry(prev, validation)
    }

    fn commit_registry(
        &mut self,
        prev: AutomationRegistry,
        validation: Result<(), String>,
    ) -> Result<(), String> {
        if let Err(e) = validation
            .and_then(|_| self.refresh_automation())
            .and_then(|_| {
                fs::create_dir_all(&self.store.paths.root).map_err(|e| e.to_string())?;
                crate::config::write_json_atomic(
                    self.store.paths.root.join("automation.json").as_path(),
                    &self.registry,
                    false,
                )
                .map_err(|e| e.to_string())
            })
        {
            self.registry = prev;
            self.refresh_automation()?;
            return Err(e);
        }
        Ok(())
    }

    /// Copy a visible rule or move an owned rule in one registry write.
    pub fn transfer_rule(
        &mut self,
        kind: &str,
        name: &str,
        world: Option<&str>,
        character: Option<&str>,
        moving: bool,
    ) -> Result<String, String> {
        if character.is_some() && world.is_none() {
            return Err("A character requires a world".into());
        }
        let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
        if let Some(id) = world {
            let profile = worlds
                .iter()
                .find(|w| w.id == id)
                .ok_or("World unavailable")?;
            if let Some(id) = character
                && !profile.characters.iter().any(|c| c.id == id)
            {
                return Err("Character unavailable".into());
            }
        }
        // Read the latest rules before editing, including changes made by other tabs.
        self.reload_automation()?;
        let editing = match self.scope.as_str() {
            "global" => (None, None),
            "world" => (self.world.as_deref(), None),
            _ => (self.world.as_deref(), self.character.as_deref()),
        };
        enum Rule {
            Alias(AliasRule),
            Trigger(TriggerRule),
            Macro(MacroRule),
        }
        let lookup = |rules: &crate::automation::AutomationRules| match kind {
            "alias" => rules
                .aliases
                .iter()
                .find(|r| r.name == name)
                .cloned()
                .map(Rule::Alias),
            "trigger" => rules
                .triggers
                .iter()
                .find(|r| r.name == name)
                .cloned()
                .map(Rule::Trigger),
            "macro" => rules
                .macros
                .iter()
                .find(|r| r.key == name)
                .cloned()
                .map(Rule::Macro),
            _ => None,
        };
        // Resolve the visible rule using the same precedence as the rule lists.
        let candidates = [
            (self.world.as_deref(), self.character.as_deref()),
            (self.world.as_deref(), None),
            (None, None),
        ];
        let (source, rule) = candidates
            .into_iter()
            .find_map(|(w, c)| {
                let rules = match (w, c) {
                    (Some(w), Some(c)) => self.registry.characters.get(w)?.get(c)?,
                    (Some(w), None) => self.registry.worlds.get(w)?,
                    _ => &self.registry.global,
                };
                Some(((w, c), lookup(rules)?))
            })
            .ok_or("Rule unavailable in this scope")?;
        if moving && source != editing {
            return Err("Switch to the rule's original scope to move it".into());
        }
        if source == (world, character) {
            return Err("Choose a different destination".into());
        }
        let mut next = self.registry.clone();
        if moving {
            let from = match source {
                (None, _) => &mut next.global,
                (Some(w), None) => next.world_mut(w),
                (Some(w), Some(c)) => next.character_mut(w, c),
            };
            match &rule {
                Rule::Alias(_) => {
                    from.remove_alias(name);
                }
                Rule::Trigger(_) => {
                    from.remove_trigger(name);
                }
                Rule::Macro(_) => {
                    from.remove_macro(name);
                }
            }
        }
        let to = match (world, character) {
            (None, _) => &mut next.global,
            (Some(w), None) => next.world_mut(w),
            (Some(w), Some(c)) => next.character_mut(w, c),
        };
        let collision = match &rule {
            Rule::Alias(r) => to.aliases.iter().any(|v| v.name == r.name),
            Rule::Trigger(r) => to.triggers.iter().any(|v| v.name == r.name),
            Rule::Macro(r) => to.macros.iter().any(|v| v.key.eq_ignore_ascii_case(&r.key)),
        };
        if collision {
            return Err("A rule with this name or key already exists at the destination".into());
        }
        match rule {
            Rule::Alias(r) => to.add_alias(r),
            Rule::Trigger(r) => to.add_trigger(r),
            Rule::Macro(r) => to.add_macro(r),
        }
        let validation = to.trigger_set().map(|_| ()).map_err(|e| e.to_string());
        let prev = std::mem::replace(&mut self.registry, next);
        self.commit_registry(prev, validation)?;
        Ok(format!(
            "{kind} {name} {}",
            if moving { "moved" } else { "copied" }
        ))
    }
    fn scope_command(&mut self, p: &[String]) -> Result<String, String> {
        let scope = p.get(1).map(String::as_str).unwrap_or("");
        if !(scope == "global"
            || scope == "world" && self.world.is_some()
            || scope == "character" && self.character.is_some())
        {
            return Err("Scope unavailable for this connection".into());
        }
        self.scope = scope.to_owned();
        Ok(format!("Editing {scope} rules"))
    }
    fn timestamp_command(&mut self, p: &[String]) -> Result<String, String> {
        self.timestamps = parse_bool(p.get(1).ok_or("Expected on or off")?)?;
        self.persist()?;
        Ok(format!("Timestamps {}", self.timestamps))
    }
    fn reset_state(&mut self) {
        self.active = "main".into();
        self.clear_unread("main");
        self.layout = Layout::single("main");
        self.hidden.clear();
        self.titles.clear();
        self.origins.clear();
        self.history_views.clear()
    }
    fn refresh_automation(&mut self) -> Result<(), String> {
        let effective = self
            .registry
            .effective(self.world.as_deref(), self.character.as_deref());
        self.aliases = effective.alias_table();
        *self.router.trigger_set_mut() = effective.trigger_set().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn reload_automation(&mut self) -> Result<(), String> {
        let registry = load_registry(&self.store)?;
        let effective = registry.effective(self.world.as_deref(), self.character.as_deref());
        let triggers = effective.trigger_set().map_err(|e| e.to_string())?;
        self.registry = registry;
        self.aliases = effective.alias_table();
        *self.router.trigger_set_mut() = triggers;
        Ok(())
    }

    fn persist_layout(&self) -> Result<(), String> {
        fs::create_dir_all(&self.store.paths.root).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.store.paths.layouts_directory()).map_err(|e| e.to_string())?;
        crate::config::write_json_atomic(
            layout_path(
                &self.store,
                self.world.as_deref(),
                self.character.as_deref(),
            )
            .as_path(),
            &self.layout,
            false,
        )
        .map_err(|e| e.to_string())
    }

    fn persist(&self) -> Result<(), String> {
        self.persist_layout()?;
        let metadata = PaneMetadata {
            titles: self.titles.clone(),
            hidden: self.hidden.clone(),
            history_views: self.history_views.clone(),
            origins: self.origins.clone(),
            separator_disabled: self.separator_disabled,
            timestamps: self.timestamps,
            scrollback_limit: Some(self.scrollback_limit),
        };
        crate::config::write_json_atomic(
            metadata_path(
                &self.store,
                self.world.as_deref(),
                self.character.as_deref(),
            )
            .as_path(),
            &metadata,
            false,
        )
        .map_err(|e| e.to_string())
    }

    fn ensure_trigger_panes(&mut self, names: &[String]) {
        let mut changed = false;
        for name in names {
            changed |= self.ensure_pane(name);
        }
        if changed {
            // Keep routing live output even if the layout cannot be written.
            let _ = self.persist_layout();
        }
    }

    fn ensure_pane(&mut self, pane: &str) -> bool {
        !self.layout.contains(pane)
            && self
                .layout
                .split(&self.active, SplitDirection::Vertical, pane.to_owned(), 0.7)
                .is_ok()
    }
    fn scrollback(&self, pane: &str) -> Option<&Scrollback<StyledLine>> {
        if pane == "main" {
            Some(self.router.main())
        } else {
            self.router.spawn(pane)
        }
    }
    fn scrollback_mut(&mut self, pane: &str) -> Option<&mut Scrollback<StyledLine>> {
        if pane == "main" {
            Some(self.router.main_mut())
        } else {
            self.router.spawn_mut(pane)
        }
    }
}

fn load_registry(store: &ConfigStore) -> Result<AutomationRegistry, String> {
    let path = store.paths.root.join("automation.json");
    if !path.exists() {
        return Ok(AutomationRegistry::default());
    }
    AutomationRegistry::from_json(&fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

fn load_layout(
    store: &ConfigStore,
    world: Option<&str>,
    character: Option<&str>,
) -> Result<Layout, String> {
    let path = layout_path(store, world, character);
    if !path.exists() {
        return Ok(Layout::single("main"));
    }
    Layout::from_json(&fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

fn layout_path(store: &ConfigStore, world: Option<&str>, character: Option<&str>) -> PathBuf {
    let scope = format!(
        "{}{}",
        world.unwrap_or("global"),
        character
            .map(|value| format!("-{value}"))
            .unwrap_or_default()
    );
    store
        .paths
        .layouts_directory()
        .join(format!("{}.json", safe_filename(&scope)))
}
fn metadata_path(store: &ConfigStore, world: Option<&str>, character: Option<&str>) -> PathBuf {
    let scope = format!(
        "{}{}",
        world.unwrap_or("global"),
        character
            .map(|value| format!("-{value}"))
            .unwrap_or_default()
    );
    store
        .paths
        .layouts_directory()
        .join(format!("{}.meta.json", safe_filename(&scope)))
}
fn safe_filename(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct PaneMetadata {
    #[serde(default)]
    titles: BTreeMap<String, String>,
    #[serde(default)]
    hidden: BTreeMap<String, bool>,
    #[serde(default)]
    history_views: BTreeSet<String>,
    #[serde(default)]
    separator_disabled: bool,
    #[serde(default)]
    timestamps: bool,
    #[serde(default)]
    origins: BTreeMap<String, TextOrigin>,
    #[serde(default)]
    scrollback_limit: Option<usize>,
}

fn load_metadata(
    store: &ConfigStore,
    world: Option<&str>,
    character: Option<&str>,
) -> Result<PaneMetadata, String> {
    let path = metadata_path(store, world, character);
    if !path.exists() {
        return Ok(PaneMetadata::default());
    }
    serde_json::from_str(&fs::read_to_string(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn cells_to_raw(cells: &[Cell]) -> String {
    let mut raw = String::new();
    let mut style = String::new();
    for cell in cells {
        let next = cell.style.to_string();
        if next != style {
            if !style.is_empty() {
                raw.push_str("\x1b[0m");
            }
            if !next.is_empty() {
                raw.push_str(&next);
            }
            style = next;
        }
        raw.push(cell.ch);
    }
    raw
}

fn highlighted_cells_to_raw(cells: &[Cell], ranges: &[crate::routing::HighlightRange]) -> String {
    let mut raw = String::new();
    let mut style = String::new();
    let mut byte = 0;
    for cell in cells {
        let next = ranges
            .iter()
            .find(|range| range.start <= byte && byte < range.end)
            .map(highlight_style)
            .unwrap_or_else(|| cell.style.to_string());
        if next != style {
            raw.push_str("\x1b[0m");
            raw.push_str(&next);
            style = next;
        }
        raw.push(cell.ch);
        byte += cell.ch.len_utf8();
    }
    if !style.is_empty() {
        raw.push_str("\x1b[0m");
    }
    raw
}
fn swap(node: &mut LayoutNode, a: &str, b: &str) {
    match node {
        LayoutNode::Pane(id) => {
            if id == a {
                *id = b.into()
            } else if id == b {
                *id = a.into()
            }
        }
        LayoutNode::Split { first, second, .. } => {
            swap(first, a, b);
            swap(second, a, b)
        }
    }
}
fn parse_bool(s: &str) -> Result<bool, String> {
    match s {
        "true" | "on" => Ok(true),
        "false" | "off" => Ok(false),
        _ => Err("Use on or off".into()),
    }
}
fn parse_trigger_settings(parts: &[String]) -> Result<(bool, bool, i32, bool), String> {
    let mut opts = (true, true, 0, false);
    for p in parts {
        if let Some((key, value)) = p.split_once('=') {
            match key {
                "enabled" => opts.0 = parse_bool(value)?,
                "case" => {
                    opts.1 = match value {
                        "sensitive" => true,
                        "insensitive" => false,
                        _ => parse_bool(value)?,
                    }
                }
                "priority" => opts.2 = value.parse().map_err(|_| "Expected integer priority")?,
                "suppress" => opts.3 = parse_bool(value)?,
                _ => {}
            }
        }
    }
    Ok(opts)
}
fn set_trigger(
    rules: &mut crate::automation::AutomationRules,
    name: &str,
    f: impl FnOnce(&mut TriggerRule),
) {
    if let Some(t) = rules.triggers.iter_mut().find(|t| t.name == name) {
        f(t)
    }
}
fn action_name(a: &TriggerAction) -> String {
    match a {
        TriggerAction::Align(value) => format!("Align {}", value.as_str()),
        TriggerAction::Padding(value) => format!("Padding {value}"),
        TriggerAction::Border => "Border".into(),
        TriggerAction::Bell => "Bell".into(),
        TriggerAction::Activity => "Mark activity".into(),
        TriggerAction::Hide => "Hide from main".into(),
        TriggerAction::MoveTo(pane) => format!("Move to {pane}"),
        TriggerAction::CopyTo(pane) => format!("Copy to {pane}"),
        TriggerAction::Highlight {
            foreground,
            background,
        } => {
            let fg = foreground.as_deref().unwrap_or("default");
            match background {
                Some(bg) => format!("Highlight {fg} on {bg}"),
                None => format!("Highlight {fg}"),
            }
        }
    }
}
fn parse_actions(parts: &[String]) -> Result<Vec<TriggerAction>, String> {
    let mut actions = Vec::new();
    let mut aligned = false;
    let mut padded = false;
    for part in parts {
        if matches!(
            part.split_once('=').map(|p| p.0),
            Some("case" | "priority" | "enabled" | "suppress")
        ) {
            continue;
        }
        let action = match part.as_str() {
            "bell" => TriggerAction::Bell,
            "hide" => TriggerAction::Hide,
            "activity" => TriggerAction::Activity,
            "border" => TriggerAction::Border,
            _ => match part.split_once([':', '=']) {
                Some(("padding", value)) => {
                    if padded {
                        return Err("Choose just one padding setting per trigger".into());
                    }
                    padded = true;
                    TriggerAction::Padding(value.parse()?)
                }
                Some(("align", value)) => {
                    if aligned {
                        return Err("Choose just one alignment per trigger".into());
                    }
                    aligned = true;
                    TriggerAction::Align(match value {
                        "left" => TextAlignment::Left,
                        "center" => TextAlignment::Center,
                        "right" => TextAlignment::Right,
                        _ => return Err("Choose align:left, align:center or align:right".into()),
                    })
                }
                Some((kind @ ("move" | "copy"), name)) => {
                    if name.trim().is_empty() || name == "main" {
                        return Err("Choose a spawn name".into());
                    }
                    if kind == "move" {
                        TriggerAction::MoveTo(name.into())
                    } else {
                        TriggerAction::CopyTo(name.into())
                    }
                }
                Some(("highlight", colors)) => {
                    let (fg, bg) = colors
                        .split_once(',')
                        .map_or((colors, None), |(fg, bg)| (fg, Some(bg)));
                    if fg.split('+').any(|v| color_code(v).is_none())
                        || bg.is_some_and(|v| background_code(v).is_none())
                    {
                        return Err("Invalid highlight color or attribute".into());
                    }
                    TriggerAction::Highlight {
                        foreground: Some(fg.into()),
                        background: bg.map(str::to_owned),
                    }
                }
                _ => {
                    return Err(format!(
                        "Unknown action {part}. Use bell, hide, activity, highlight:color, move:pane, copy:pane, align:center, padding:top,right,bottom,left or border"
                    ));
                }
            },
        };
        actions.push(action);
    }
    if actions.is_empty() {
        return Err("Choose at least one trigger action".into());
    }
    Ok(actions)
}
fn highlight_style(range: &crate::routing::HighlightRange) -> String {
    let mut style = String::new();
    for color in range
        .foreground
        .iter()
        .flat_map(|s| s.split('+'))
        .filter_map(color_code)
    {
        style.push_str(&format!("\x1b[{color}m"));
    }
    if let Some(color) = range.background.as_deref().and_then(background_code) {
        style.push_str(&format!("\x1b[{color}m"));
    }
    style
}
fn color_code(color: &str) -> Option<u8> {
    match color.to_ascii_lowercase().as_str() {
        "bold" => Some(1),
        "dim" => Some(2),
        "italic" => Some(3),
        "underline" => Some(4),
        "reverse" => Some(7),
        "strike" => Some(9),
        "default" => Some(39),
        "black" => Some(30),
        "red" => Some(31),
        "green" => Some(32),
        "yellow" => Some(33),
        "blue" => Some(34),
        "magenta" => Some(35),
        "cyan" => Some(36),
        "white" => Some(37),
        "brightblack" => Some(90),
        "brightred" => Some(91),
        "brightgreen" => Some(92),
        "brightyellow" => Some(93),
        "brightblue" => Some(94),
        "brightmagenta" => Some(95),
        "brightcyan" => Some(96),
        "brightwhite" => Some(97),
        _ => None,
    }
}
fn background_code(color: &str) -> Option<u8> {
    color_code(color)
        .filter(|code| *code >= 30)
        .map(|code| code + 10)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigPaths, ConfigStore};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn transfer_rules_preserves_properties_and_rejects_collisions() {
        use crate::config::{CharacterProfile, WorldProfile};
        let (mut global, root) = panes();
        let mut world = WorldProfile::new("alpha", "Alpha", "localhost", 1);
        world.characters.push(CharacterProfile {
            id: "hero".into(),
            name: "Hero".into(),
            username: "Hero".into(),
            credential_key: None,
            auto_login: false,
            login: Default::default(),
            logging: None,
            ..Default::default()
        });
        global.store.save_worlds(&[world]).unwrap();
        global.command("alias add at attack $*").unwrap();
        global.command("alias disable at").unwrap();
        global
            .command("trigger add alert literal danger bell")
            .unwrap();
        global.command("macro add f12 look").unwrap();
        for (kind, name) in [("alias", "at"), ("trigger", "alert"), ("macro", "f12")] {
            assert!(global.transfer_rule(kind, name, None, None, false).is_err());
            global
                .transfer_rule(kind, name, Some("alpha"), None, false)
                .unwrap();
            assert!(
                global
                    .transfer_rule(kind, name, Some("alpha"), None, true)
                    .is_err()
            );
        }
        let mut hero = Panes::new(&global.store, Some("alpha"), Some("hero")).unwrap();
        for (kind, name) in [("alias", "at"), ("trigger", "alert"), ("macro", "f12")] {
            // Inherited rules can be copied, and require their original scope to move.
            assert!(
                hero.transfer_rule(kind, name, Some("alpha"), Some("hero"), true)
                    .is_err()
            );
            hero.transfer_rule(kind, name, Some("alpha"), Some("hero"), false)
                .unwrap();
            hero.transfer_rule(kind, name, None, None, true)
                .unwrap_err();
        }
        assert!(!hero.edit_aliases()[0].enabled);
        assert_eq!(hero.edit_triggers()[0].actions.len(), 1);
        assert_eq!(hero.edit_macros()[0].command, "look");
        hero.transfer_rule("macro", "f12", Some("alpha"), None, true)
            .unwrap_err();
        // Move to an empty destination after removing the world copy.
        let mut world = Panes::new(&global.store, Some("alpha"), None).unwrap();
        world.command("macro remove f12").unwrap();
        hero.transfer_rule("macro", "f12", Some("alpha"), None, true)
            .unwrap();
        assert!(hero.edit_macros().is_empty());
        world.reload_automation().unwrap();
        assert_eq!(world.edit_macros()[0].command, "look");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn macros_persist_and_inherit_by_key() {
        let (mut global, root) = panes();
        global.command("macro add F12 look").unwrap();
        assert!(global.command("macro add invalid look").is_err());
        let mut world = Panes::new(&global.store, Some("world"), None).unwrap();
        assert_eq!(world.macro_command_for_key("f12").as_deref(), Some("look"));
        world.command("macro add f12 inventory").unwrap();
        let mut character = Panes::new(&global.store, Some("world"), Some("hero")).unwrap();
        assert_eq!(
            character.macro_command_for_key("F12").as_deref(),
            Some("inventory")
        );
        character.command("macro add f12 score").unwrap();
        character.command("macro disable f12").unwrap();
        character.reload_automation().unwrap();
        assert!(character.macro_command_for_key("f12").is_none());
        character.command("macro enable f12").unwrap();
        character.command("macro edit f12 alt-k look").unwrap();
        assert_eq!(
            character.macro_command_for_key("alt-k").as_deref(),
            Some("look")
        );
        character.command("macro remove alt-k").unwrap();
        assert_eq!(
            character.macro_command_for_key("f12").as_deref(),
            Some("inventory")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transcript_uses_trigger_colors_and_restores_server_style() {
        let (mut panes, root) = panes();
        panes
            .command("trigger add notice literal alert highlight:yellow,blue")
            .unwrap();
        let mut line = cells("é alert end");
        for cell in &mut line {
            cell.style = "\x1b[31m".into();
        }
        let (_, logged) = panes.line_with_log(line);
        assert!(logged.contains("\x1b[33m\x1b[44malert"));
        assert!(logged.contains("\x1b[0m\x1b[31m end"));
        assert_eq!(crate::automation::strip_ansi(&logged), "é alert end");
        let (_, plain) = panes.line_with_log(vec![Cell {
            ch: 'x',
            style: "\x1b[31m".into(),
        }]);
        assert!(plain.ends_with("\x1b[0m"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_invalid_trigger_padding() {
        for value in ["1,2,3", "1,2,3,4,5", "0,-1,0,0", "0,0,0,65536", "0,,0,0"] {
            assert!(parse_actions(&[format!("padding:{value}")]).is_err());
        }
        assert!(parse_actions(&["padding:1,2,3,4".into(), "padding:0,0,0,0".into()]).is_err());
    }

    #[test]
    fn formatted_trigger_survives_reload_and_preserves_copied_text() {
        let (mut p, root) = panes();
        p.command("trigger add notice literal alert highlight:yellow,blue align:center padding:1,2,3,4 border copy:Alerts bell priority=5").unwrap();
        p.command("trigger add fallback literal alert align:right padding:0,0,0,8")
            .unwrap();
        assert!(
            p.command("trigger add notice literal alert align:middle")
                .is_err()
        );
        p.reload_automation().unwrap();
        let preview = p.command("trigger preview alert").unwrap();
        assert!(preview.contains(
            "Highlight yellow on blue, Align center, Padding 1,2,3,4, Border, Copy to Alerts, Bell"
        ));
        assert!(p.line(cells("An alert!")).0);
        for buffer in [p.router.main(), p.router.spawn("Alerts").unwrap()] {
            let line = buffer.visible(1).next().unwrap();
            assert_eq!(line.text(), "An alert!");
            assert_eq!(line.alignment, TextAlignment::Center);
            assert_eq!(line.padding.to_string(), "1,2,3,4");
            assert!(line.border);
            assert_eq!((line.highlights[0].start, line.highlights[0].end), (3, 8));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn moving_a_trigger_breaks_ties_without_renumbering_unrelated_rules() {
        let (mut p, root) = panes();
        for (name, priority) in [("first", 90), ("a", 0), ("b", 0), ("c", 0), ("last", -10)] {
            p.command(&format!(
                "trigger add {name} literal hello bell priority={priority}"
            ))
            .unwrap();
        }
        p.move_trigger_priority("c", true).unwrap();
        p.reload_automation().unwrap();
        let rows = p.effective_triggers();
        assert_eq!(
            rows.iter()
                .map(|(r, _)| r.name.as_str())
                .collect::<Vec<_>>(),
            ["first", "a", "c", "b", "last"]
        );
        assert_eq!(rows[0].0.priority, 90);
        assert_eq!(rows[4].0.priority, -10);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn edit_values_reflect_current_scope_and_pane_state() {
        let (mut panes, root) = panes();
        assert_eq!(panes.scrollback_limit(), 10_000);
        assert_eq!(panes.edit_scope(), "global");
        assert!(!panes.timestamps_enabled());
        panes.command("timestamps on").unwrap();
        panes.command("pane limit 750").unwrap();
        panes.command("pane title main Main Window").unwrap();
        panes
            .command("trigger add page literal hello bell")
            .unwrap();
        panes.command("trigger priority page 7").unwrap();
        panes.command("trigger case page insensitive").unwrap();
        panes.command("trigger suppress page on").unwrap();
        assert!(panes.timestamps_enabled());
        assert_eq!(panes.scrollback_limit(), 750);
        assert_eq!(panes.title("main"), Some("Main Window"));
        let trigger = &panes.edit_triggers()[0];
        assert_eq!(trigger.name, "page");
        assert_eq!(trigger.priority, 7);
        assert!(!trigger.case_sensitive);
        assert!(trigger.suppress);
        assert!(panes.command("scope world").is_err());
        assert_eq!(panes.edit_triggers().len(), 1);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn invalid_edits_do_not_poison_persistent_rules() {
        let (mut p, root) = panes();
        p.command("trigger add test literal hello move:pages bell case=off")
            .unwrap();
        assert!(p.command("trigger add test regex [ hide").is_err());
        assert!(p.command(r#"alias add "two words" hello"#).is_err());
        assert!(p.command("alias add /bad hello").is_err());
        assert_eq!(
            p.command("trigger preview HELLO").unwrap(),
            "test: Move to pages, Bell"
        );
        assert!(
            p.command("trigger list")
                .unwrap()
                .contains("literal hello → Move to pages, Bell")
        );
        p.line(cells("Hello"));
        assert!(p.command("pane remove pages").is_err());
        p.command("pane swap pages").unwrap();
        p.command("timestamps on").unwrap();
        let q = Panes::new(&p.store, None, None).unwrap();
        assert!(q.timestamps);
        assert!(q.layout.contains("pages"));
        assert_eq!(q.expand("I can't").unwrap(), "I can't");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scope_picker_and_rules_follow_connection() {
        let (global, root) = panes();
        assert_eq!(global.available_scopes(), &["global"]);
        let mut world = Panes::new(&global.store, Some("alpha"), None).unwrap();
        assert_eq!(world.available_scopes(), &["global", "world"]);
        world.command("alias add look look around").unwrap();
        assert_eq!(world.edit_aliases().len(), 1);
        world.command("scope global").unwrap();
        assert!(world.edit_aliases().is_empty());
        assert_eq!(world.expand("look").unwrap(), "look around");
        let character = Panes::new(&global.store, Some("alpha"), Some("hero")).unwrap();
        assert_eq!(
            character.available_scopes(),
            &["global", "world", "character"]
        );
        assert!(character.edit_aliases().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn alias_changes_respect_scope_and_reject_duplicate_names() {
        let (mut global, root) = panes();
        global.command("alias add a attack").unwrap();
        let mut world = Panes::new(&global.store, Some("alpha"), None).unwrap();
        world.command("alias add b buy").unwrap();
        assert!(world.command("alias disable a").is_err());
        assert!(world.command("alias edit a c cast").is_err());
        assert!(world.command("alias edit b a cast").is_err());
        world.reload_automation().unwrap();
        assert_eq!(world.expand("a").unwrap(), "attack");
        assert_eq!(world.expand("b").unwrap(), "buy");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_sessions_preserve_other_automation_edits() {
        let (mut first, root) = panes();
        let mut second = Panes::new(&first.store, Some("alpha"), None).unwrap();
        first.command("alias add look look around").unwrap();
        second
            .command("trigger add page literal hello bell")
            .unwrap();
        second.command("alias add greet say hello").unwrap();
        first.command("pane limit 600").unwrap();
        first.command("alias add wave wave hello").unwrap();
        second.command("trigger list").unwrap();
        assert_eq!(second.expand("look").unwrap(), "look around");
        assert_eq!(second.expand("greet").unwrap(), "say hello");
        assert_eq!(second.expand("wave").unwrap(), "wave hello");
        assert!(second.command("trigger list").unwrap().contains("world"));
        assert!(second.command("alias remove look").is_err());
        fs::remove_dir_all(root).unwrap();
    }
    fn panes() -> (Panes, std::path::PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "mushr-panes-{}-{nonce}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        let store = ConfigStore::new(ConfigPaths::new(&root));
        (Panes::new(&store, None, None).unwrap(), root)
    }

    #[test]
    fn clear_waits_for_checkpoint_and_does_not_resave_live_lines() {
        let (mut live, root) = panes();
        let store = live.store.clone();
        let target = crate::config::SessionTarget::World {
            world_id: "alpha".into(),
            character_id: None,
        };
        let mut settings = store.load_settings().unwrap();
        settings.persist_scrollback = true;
        store.save_settings(&settings).unwrap();
        live.open_scrollback(&target).unwrap();
        live.line(cells("old"));
        live.tick_scrollback(std::time::Instant::now()).unwrap();
        live.line(cells("unsaved"));
        live.prepare_scrollback_clear();
        assert_eq!(Panes::clear_saved_scrollback(&store).unwrap(), 1);
        live.scrollback_cleared();
        live.flush_scrollback().unwrap();
        assert_eq!(
            fs::read_dir(store.paths.history_directory())
                .unwrap()
                .count(),
            0
        );
        assert_eq!(live.router.main().len(), 2);
        live.line(cells("new"));
        drop(live);
        let mut reopened = Panes::new(&store, Some("alpha"), None).unwrap();
        reopened.open_scrollback(&target).unwrap();
        let saved: Vec<_> = reopened
            .router
            .main()
            .visible(10)
            .map(|line| line.raw.as_str())
            .collect();
        assert_eq!(saved, ["new"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scrollback_is_opt_in_and_checkpointed_before_close() {
        use crate::config::SessionTarget;
        let (mut original, root) = panes();
        let store = original.store.clone();
        let target = SessionTarget::World {
            world_id: "alpha".into(),
            character_id: None,
        };
        original.open_scrollback(&target).unwrap();
        original.line(cells("private"));
        original.flush_scrollback().unwrap();
        assert!(!store.paths.history_directory().exists());
        drop(original);

        let mut settings = store.load_settings().unwrap();
        settings.persist_scrollback = true;
        store.save_settings(&settings).unwrap();
        let reopen = |target: &SessionTarget| {
            let mut session = Panes::new(&store, Some("alpha"), None).unwrap();
            session.open_scrollback(target).unwrap();
            session
        };
        let mut live = reopen(&target);
        live.line(cells("first"));
        live.tick_scrollback(std::time::Instant::now()).unwrap();
        live.recovery.as_mut().unwrap().finish().unwrap();
        live.line(cells("second"));
        assert_eq!(reopen(&target).router.main().len(), 1);
        assert_eq!(
            reopen(&SessionTarget::World {
                world_id: "alpha".into(),
                character_id: Some("hero".into())
            })
            .router
            .main()
            .len(),
            0
        );
        drop(live);
        assert_eq!(reopen(&target).router.main().len(), 2);
        settings.persist_scrollback = false;
        store.save_settings(&settings).unwrap();
        assert_eq!(reopen(&target).router.main().len(), 0);
        store.factory_reset().unwrap();
        assert_eq!(
            fs::read_dir(store.paths.history_directory())
                .unwrap()
                .count(),
            0
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn cells(text: &str) -> Vec<Cell> {
        text.chars()
            .map(|ch| Cell {
                ch,
                style: "".into(),
            })
            .collect()
    }

    #[test]
    fn aliases_triggers_and_scoped_persistence_work() {
        let (mut panes, root) = panes();
        assert_eq!(panes.expand("hello").unwrap(), "hello");
        panes.command(":alias add at attack $*").unwrap();
        assert_eq!(panes.expand("at goblin").unwrap(), "attack goblin");
        panes
            .command(":trigger add page literal page move:pages bell")
            .unwrap();
        let (bell, _) = panes.line(cells("A page"));
        assert!(bell);
        assert!(panes.layout().contains("pages"));
        drop(panes);
        let store = ConfigStore::new(ConfigPaths::new(&root));
        let panes = Panes::new(&store, None, None).unwrap();
        assert_eq!(panes.expand("at goblin").unwrap(), "attack goblin");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn render_is_exact_height_and_preserves_ansi_style() {
        let (mut panes, root) = panes();
        panes.line(vec![
            Cell {
                ch: 'R',
                style: "\x1b[31m".into(),
            },
            Cell {
                ch: 'e',
                style: "\x1b[31m".into(),
            },
        ]);
        let rows = panes.render(8, 3, &cells("🙂"));
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .all(|row| row.chars().filter(|ch| *ch != '\x1b').count() >= 1)
        );
        assert!(rows.iter().any(|row| row.contains("\x1b[31m")));
        assert!(rows[2].contains("🙂"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn trigger_panes_reopen_without_scrollback_or_manual_layout_changes() {
        let (global, root) = panes();
        let open = || Panes::new(&global.store, Some("home"), Some("player")).unwrap();
        let mut live = open();
        live.command("trigger add page literal page move:Pages")
            .unwrap();
        live.command("trigger add status literal Status copy:Stats")
            .unwrap();
        live.line(cells("page one"));
        assert!(open().layout().contains("Pages"));
        live.gmcp("Status", "{}");
        assert!(live.layout().contains("Stats"));
        let saved = live.layout().clone();
        drop(live);
        assert_eq!(open().layout(), &saved);
        assert!(
            !Panes::new(&global.store, Some("home"), None)
                .unwrap()
                .layout()
                .contains("Pages")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn docking_trigger_panes_preserves_output_focus_and_saved_layout() {
        let (mut panes, root) = panes();
        panes
            .command("trigger add page literal page move:Pages")
            .unwrap();
        panes
            .command("trigger add chat literal chat copy:Chat")
            .unwrap();
        panes.line(cells("page one"));
        panes.line(cells("chat one"));
        panes.command("pane move Chat").unwrap();
        panes.command("pane dock Pages left").unwrap();
        panes.command("pane dock Chat right").unwrap();
        assert_eq!(panes.active(), "Chat");
        assert_eq!(panes.command("pane list").unwrap(), "Pages main Chat");
        panes.command("pane hide Pages").unwrap();
        panes.command("pane dock Pages below").unwrap();
        assert!(!panes.hidden("Pages"));
        let saved = panes.layout().clone();
        panes.line(cells("page two"));
        let rows = panes.render(100, 24, &[]);
        let row = |text: &str| rows.iter().position(|line| line.contains(text)).unwrap();
        assert!(row("main") < row("Pages"));
        assert!(row("Pages") < row("page one"));
        assert!(row("page one") < row("page two"));
        for invalid in ["main left", "missing above", "Chat bottom"] {
            assert!(panes.command(&format!("pane dock {invalid}")).is_err());
        }
        assert_eq!(panes.layout(), &saved);
        let reopened = Panes::new(&panes.store, None, None).unwrap();
        assert_eq!(reopened.layout(), &saved);
        panes.command("pane dock Pages above").unwrap();
        let rows = panes.render(100, 24, &[]);
        assert!(rows[0].contains("Pages"));
        assert!(rows.iter().skip(1).any(|line| line.contains("main")));
        panes.command("pane dock Chat above").unwrap();
        let mut reopened = Panes::new(&panes.store, None, None).unwrap();
        reopened.line(cells("page three"));
        reopened.line(cells("chat two"));
        let rows = reopened.render(100, 24, &[]);
        assert!(rows[0].contains("Pages") && rows[0].contains("Chat"));
        assert!(
            rows.iter()
                .any(|line| line.contains("page three") && line.contains("chat two"))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pane_commands_support_split_resize_title_hide_reopen_and_mouse_focus() {
        let (mut panes, root) = panes();
        panes.command("pane split v pages").unwrap();
        panes.command("pane title pages Pages").unwrap();
        panes.command("pane resize 0.6").unwrap();
        panes.render(80, 20, &[]);
        panes.mouse(70, 5, 0, false);
        assert_eq!(panes.active(), "pages");
        panes.command("pane hide pages").unwrap();
        assert!(panes.hidden("pages"));
        panes.command("pane reopen pages").unwrap();
        assert!(!panes.hidden("pages"));
        let _ = fs::remove_dir_all(root);
    }
}
