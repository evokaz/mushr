use super::*;

#[derive(Clone)]
pub(super) enum TargetAction {
    Open(Choice),
    Transfer {
        kind: RuleKind,
        name: String,
        moving: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RuleKind {
    Alias,
    Trigger,
    Macro,
}

impl RuleKind {
    pub(super) fn command(self) -> &'static str {
        match self {
            Self::Alias => "alias",
            Self::Trigger => "trigger",
            Self::Macro => "macro",
        }
    }

    fn require_scope(self, app: &mut App, name: &str) -> Result<()> {
        match self {
            Self::Alias => app.require_alias_scope(name),
            Self::Trigger => app.require_trigger_scope(name),
            Self::Macro => app.require_macro_scope(name),
        }
    }

    pub(super) fn refresh(self, app: &mut App, name: &str) -> Result<()> {
        match self {
            Self::Alias => app.show_aliases(Some(name)),
            Self::Trigger => app.show_triggers(Some(name)),
            Self::Macro => app.show_macros(Some(name)),
        }
    }
}

pub(super) struct RuleTargetContext {
    pub(super) panes: Panes,
    pub(super) label: String,
}

impl Overlay {
    pub(super) fn rule_target(&self) -> Option<&RuleTargetContext> {
        self.rules
            .as_deref()
            .or_else(|| self.back.as_deref()?.rule_target())
    }
}

impl App {
    pub(super) fn rule_panes(&self) -> Option<&Panes> {
        self.overlay
            .as_ref()
            .and_then(Overlay::rule_target)
            .map(|r| &r.panes)
            .or_else(|| self.sessions.get(self.active).map(|s| &s.panes))
    }

    pub(super) fn rule_panes_mut(&mut self) -> Result<&mut Panes> {
        let mut page = self.overlay.as_mut();
        while let Some(o) = page {
            if let Some(rules) = &mut o.rules {
                return Ok(&mut rules.panes);
            }
            page = o.back.as_deref_mut();
        }
        self.sessions
            .get_mut(self.active)
            .map(|s| &mut s.panes)
            .ok_or_else(|| "Choose a rule scope".into())
    }

    pub(super) fn rule_list_key(&mut self, key: &Key) -> Result<bool> {
        let Some((_, choice)) = self.overlay.as_ref().and_then(|o| o.items.get(o.index)) else {
            return Ok(false);
        };
        let (kind, name) = match choice {
            Choice::Alias(name) => (RuleKind::Alias, name),
            Choice::Macro(name) => (RuleKind::Macro, name),
            Choice::Trigger(name) => (RuleKind::Trigger, name),
            _ => return Ok(false),
        };
        let name = name.clone();
        let command = match key {
            Key::Text(c @ ('c' | 'm')) => {
                let moving = *c == 'm';
                if moving {
                    kind.require_scope(self, &name)?;
                }
                self.pick_rule_target(TargetAction::Transfer { kind, name, moving })?;
                return Ok(true);
            }
            Key::Action(a) if a == "delete" => "remove",
            Key::Text('d') => "disable",
            Key::Text('e') => "enable",
            Key::Action(a)
                if kind == RuleKind::Trigger && matches!(a.as_str(), "shift-up" | "shift-down") =>
            {
                self.require_trigger_scope(&name)?;
                self.rule_panes_mut()?
                    .move_trigger_priority(&name, a == "shift-up")?;
                self.reload_other_automation();
                self.show_triggers(Some(&name))?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        kind.require_scope(self, &name)?;
        let msg = self.rule_panes_mut()?.command(&format!(
            "{} {command} {}",
            kind.command(),
            quoted(&name)
        ))?;
        self.reload_other_automation();
        kind.refresh(self, &name)?;
        self.notice = msg;
        Ok(true)
    }

    pub(super) fn pick_rule_target(&mut self, next: TargetAction) -> Result<()> {
        let worlds = self.store.load_worlds().map_err(|e| e.to_string())?;
        let mut items = vec![];
        let mut add =
            |row: String, label: String, world: Option<String>, character: Option<String>| {
                items.push((
                    row,
                    Choice::RuleTarget(label, world, character, Box::new(next.clone())),
                ));
            };
        for (world, name) in worlds.iter().zip(profiles::world_names(&worlds)) {
            let label = format!("World · {name}");
            add(label.clone(), label, Some(world.id.clone()), None);
            for (i, player) in profiles::character_names(world).into_iter().enumerate() {
                add(
                    profiles::character_branch(&player, i + 1 == world.characters.len()),
                    format!("Character · {name} / {player}"),
                    Some(world.id.clone()),
                    Some(world.characters[i].id.clone()),
                );
            }
        }
        add(
            "Global · all worlds".into(),
            "Global · all worlds".into(),
            None,
            None,
        );
        if worlds.is_empty() {
            items.push((
                "Add world…".into(),
                Choice::Form(
                    "Add world",
                    profiles::MENU
                        .iter()
                        .find(|(label, _)| *label == "Add world")
                        .unwrap()
                        .1,
                ),
            ));
        }
        let mut index = 0;
        let title = match &next {
            TargetAction::Open(Choice::Form(title, cmd)) if !cmd.starts_with("scope ") => {
                if let Some(panes) = self.rule_panes() {
                    let target = panes.edit_target();
                    if let Some(current) = items.iter().position(|(_, choice)| {
                        matches!(choice,
                            Choice::RuleTarget(_, w, c, _) if (w.as_deref(), c.as_deref()) == target
                        )
                    }) {
                        index = current;
                    } else if let (Some(world), character) = target {
                        // Quick connections have no saved profile in the tree.
                        let label = match character {
                            Some(id) => format!("Character · {world} / {id}"),
                            None => format!("World · {world}"),
                        };
                        items.insert(
                            0,
                            (
                                label.clone(),
                                Choice::RuleTarget(
                                    label,
                                    Some(world.into()),
                                    character.map(str::to_owned),
                                    Box::new(next.clone()),
                                ),
                            ),
                        );
                    }
                }
                format!("{title} · Choose rule scope")
            }
            TargetAction::Open(_) => "Choose a world, character or global rules".into(),
            TargetAction::Transfer { kind, name, moving } => {
                let verb = if *moving { "Move" } else { "Copy" };
                format!("{verb} {} “{name}” to…", kind.command())
            }
        };
        self.overlay(&title, items);
        self.overlay.as_mut().unwrap().index = index;
        Ok(())
    }
}
