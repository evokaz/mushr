use super::*;

impl App {
    pub(super) fn show_macros(&mut self, selected: Option<&str>) -> Result<()> {
        let panes = self.rule_panes_mut()?;
        panes.reload_automation()?;
        let mut items: Items = panes
            .effective_macros()
            .into_iter()
            .map(|(rule, origin)| {
                (
                    format!(
                        "{} [{} · {origin}] = {}",
                        rule.key,
                        if rule.enabled { "enabled" } else { "disabled" },
                        rule.command
                    ),
                    Choice::Macro(rule.key),
                )
            })
            .collect();
        if items.is_empty() {
            items.push((
                "No macros yet. Choose Add macro to create one.".into(),
                Choice::Back,
            ));
        }
        let mut previous = 0;
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| o.title == "Macros for this scope")
        {
            let old = self.overlay.take().unwrap();
            previous = old.index;
            self.overlay = old.back.map(|p| *p);
        }
        self.overlay("Macros for this scope", items);
        let page = self.overlay.as_mut().unwrap();
        page.index = selected
            .and_then(|key| {
                page.items
                    .iter()
                    .position(|(_, c)| matches!(c, Choice::Macro(n) if n == key))
            })
            .unwrap_or_else(|| previous.min(page.items.len() - 1));
        Ok(())
    }

    pub(super) fn require_macro_scope(&self, key: &str) -> Result<()> {
        let panes = self
            .rule_panes()
            .ok_or("Select a world or character first")?;
        if let Some((_, origin)) = panes.effective_macros().iter().find(|(r, _)| r.key == key)
            && *origin != panes.edit_scope()
        {
            return Err(format!("Switch Rule scope to {origin} to edit this macro"));
        }
        Ok(())
    }

    pub(super) fn edit_macro(&mut self, key: &str) -> Result<()> {
        self.require_macro_scope(key)?;
        let rule = self
            .rule_panes()
            .ok_or("Select a world or character first")?
            .edit_macros()
            .iter()
            .find(|r| r.key == key)
            .cloned()
            .ok_or("Macro unavailable")?;
        self.overlay("Edit macro", vec![]);
        self.overlay.as_mut().unwrap().fields = Some(form::Form::for_macro(&rule));
        Ok(())
    }
}
