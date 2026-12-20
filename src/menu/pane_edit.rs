use super::*;

pub(super) fn initial(template: &str, panes: &Panes) -> Option<String> {
    match template {
        "scope <global|world|character>" => Some(panes.edit_scope().to_owned()),
        "timestamps <on|off>" => Some(
            if panes.timestamps_enabled() {
                "on"
            } else {
                "off"
            }
            .into(),
        ),
        "pane unread <on|off>" => Some(
            if panes.separator_enabled() {
                "on"
            } else {
                "off"
            }
            .into(),
        ),
        "pane limit <lines>" => Some(panes.scrollback_limit().to_string()),
        _ => None,
    }
}

pub(crate) fn requires_rule(template: &str) -> bool {
    template == "alias remove <name>"
        || (template.starts_with("macro ")
            && !template.starts_with("macro add ")
            && template.contains("<key>"))
        || (template.starts_with("trigger ")
            && !template.starts_with("trigger add ")
            && !template.starts_with("trigger preview ")
            && template.contains("<name>"))
}

pub(crate) fn targets(template: &str, panes: &Panes) -> Vec<String> {
    if template.starts_with("macro ") && requires_rule(template) {
        return panes.edit_macros().iter().map(|m| m.key.clone()).collect();
    }
    if template == "alias remove <name>" {
        return panes
            .edit_aliases()
            .iter()
            .map(|a| a.name.clone())
            .collect();
    }
    if requires_rule(template) {
        return panes
            .edit_triggers()
            .iter()
            .map(|t| t.name.clone())
            .collect();
    }
    if template.starts_with("pane title ") || template.starts_with("pane origin ") {
        return panes.layout().pane_ids().map(str::to_owned).collect();
    }
    if template.starts_with("pane dock ") {
        return panes
            .layout()
            .pane_ids()
            .filter(|&id| id != "main")
            .map(str::to_owned)
            .collect();
    }
    Vec::new()
}

pub(super) fn value(template: &str, panes: &Panes, target: &str) -> Option<String> {
    if template.starts_with("pane origin ") {
        return panes
            .layout()
            .contains(target)
            .then(|| match panes.text_origin(target) {
                crate::panes::TextOrigin::Top => "top".to_owned(),
                crate::panes::TextOrigin::Bottom => "bottom".to_owned(),
            });
    }
    if template.starts_with("pane title ") {
        return panes
            .layout()
            .contains(target)
            .then(|| panes.title(target).unwrap_or(target).to_owned());
    }
    let trigger = panes.edit_triggers().iter().find(|t| t.name == target)?;
    match template {
        "trigger priority <name> <integer>" => Some(trigger.priority.to_string()),
        "trigger case <name> <sensitive|insensitive>" => Some(
            if trigger.case_sensitive {
                "sensitive"
            } else {
                "insensitive"
            }
            .into(),
        ),
        "trigger suppress <name> <on|off>" => {
            Some(if trigger.suppress { "on" } else { "off" }.into())
        }
        _ => None,
    }
}
