//! Field definitions for the menu's command forms.

pub(super) const SCROLLBACK_LIMIT_LABEL: &str = "Line limit (active world/character)?";

type Spec = (&'static str, &'static str, bool);

// A nonempty key emits a key=value argument. The final flag marks optional fields.
fn spec(cmd: &str) -> Option<(&'static str, Vec<Spec>)> {
    let positional = |label| (label, "", false);
    let optional = |label| (label, "", true);
    let keyed = |label, key| (label, key, true);
    Some(match cmd {
        "world add <name> <host> <port> [plain|tls]" => (
            "world add",
            vec![
                positional("Name"),
                positional("Host"),
                positional("Port"),
                optional("Security (plain or tls)?"),
                keyed("Auto connect (on or off)?", "auto-connect"),
                keyed("Login (manual, template or prompts)?", "login"),
                keyed("Template?", "template"),
                keyed("Username prompt?", "username-prompt"),
                keyed("Password prompt?", "password-prompt"),
                keyed("GMCP (on or off)", "gmcp"),
                keyed("MCCP2 (on or off)", "mccp2"),
                keyed("Connect at Startup (on or off)?", "startup"),
                keyed("Idle minutes (0 disables)?", "idle_minutes"),
                keyed("Send if idle?", "idle_send"),
            ],
        ),
        "world edit <world> <field=value> ..." => (
            "world edit",
            vec![
                positional("World"),
                keyed("Name?", "name"),
                keyed("Host?", "host"),
                keyed("Port?", "port"),
                keyed("Security (plain or tls)?", "security"),
                keyed("Auto connect (on or off)?", "auto-connect"),
                keyed("Login (manual, template or prompts)?", "login"),
                keyed("Template?", "template"),
                keyed("Username prompt?", "username-prompt"),
                keyed("Password prompt?", "password-prompt"),
                keyed("GMCP (on or off)", "gmcp"),
                keyed("MCCP2 (on or off)", "mccp2"),
                keyed("Connect at Startup (on or off)?", "startup"),
                keyed("Idle minutes (0 disables)?", "idle_minutes"),
                keyed("Send if idle?", "idle_send"),
                keyed("Log transcripts", "logging"),
                keyed("Directory?", "directory"),
                keyed("Filename?", "filename"),
                keyed("Rotation (daily or connection)?", "rotation"),
                keyed("Timestamps (on or off)?", "timestamps"),
                keyed("Commands (on or off)?", "commands"),
                keyed("Color (on or off)?", "ansi"),
            ],
        ),
        "character add <world> <name> <username> [auto=true] [credential=<key>]" => (
            "character add",
            vec![
                positional("World"),
                positional("Name"),
                positional("Username"),
                keyed("Auto login (true or false)?", "auto"),
                keyed("Credential key?", "credential"),
                keyed("Login method?", "login"),
                keyed("Template?", "template"),
                keyed("Username prompt?", "username-prompt"),
                keyed("Password prompt?", "password-prompt"),
                keyed("Connect at Startup (on or off)?", "startup"),
                keyed("Idle minutes (0 disables)?", "idle_minutes"),
                keyed("Send if idle?", "idle_send"),
            ],
        ),
        "character edit <world> <character> <field=value> ..." => (
            "character edit",
            vec![
                positional("World"),
                positional("Character"),
                keyed("Name?", "name"),
                keyed("Username?", "username"),
                keyed("Auto login (true or false)?", "auto"),
                keyed("Credential key?", "credential"),
                keyed("Login method?", "login"),
                keyed("Template?", "template"),
                keyed("Username prompt?", "username-prompt"),
                keyed("Password prompt?", "password-prompt"),
                keyed("Connect at Startup (on or off)?", "startup"),
                keyed("Idle minutes (0 disables)?", "idle_minutes"),
                keyed("Send if idle?", "idle_send"),
                keyed("Log transcripts", "logging"),
                keyed("Directory?", "directory"),
                keyed("Filename?", "filename"),
                keyed("Rotation (daily or connection)?", "rotation"),
                keyed("Timestamps (on or off)?", "timestamps"),
                keyed("Commands (on or off)?", "commands"),
                keyed("Color (on or off)?", "ansi"),
            ],
        ),
        "settings scrollback <persist=on|off>" => (
            "settings scrollback",
            vec![keyed("Global persistence (on or off)?", "persist")],
        ),
        "settings history <limit=number> [persist=on|off]" => (
            "settings history",
            vec![
                keyed("Command history limit?", "limit"),
                keyed("Persist (on or off)?", "persist"),
            ],
        ),
        _ if cmd.starts_with("settings show ") => (
            "settings show",
            vec![positional("Scope (*, world or world/character)")],
        ),
        _ if cmd.starts_with("protocols ") => (
            "protocols",
            vec![
                positional("World or *"),
                positional("GMCP (on or off)"),
                positional("MCCP2 (on or off)"),
            ],
        ),
        _ if cmd.starts_with("quick ") => (
            "quick",
            vec![
                positional("Host"),
                positional("Port"),
                optional("Security (plain or tls)?"),
            ],
        ),
        _ if cmd.starts_with("trigger add ") => (
            "trigger add",
            vec![
                positional("Name"),
                positional("Type (literal or regex)"),
                positional("Pattern"),
                positional("Actions"),
            ],
        ),
        _ if cmd.starts_with("pane split ") => (
            "pane split",
            vec![positional("Direction (h or v)"), optional("Name?")],
        ),
        "pane origin <name> <top|bottom>" => (
            "pane origin",
            vec![
                positional("Name"),
                positional("Text starts at (top or bottom)"),
            ],
        ),
        "pane dock <name> <left|right|above|below>" => (
            "pane dock",
            vec![
                positional("Name"),
                positional("Position (left, right, above or below)"),
            ],
        ),
        _ if cmd.starts_with("connect ") => {
            ("connect", vec![positional("World"), optional("Character?")])
        }
        _ => return None,
    })
}

pub(super) fn choices(template: &str, label: &str) -> Option<&'static [&'static str]> {
    Some(match label {
        "Login method?" => &["inherit", "template", "prompts", "manual"],
        "Security (plain or tls)?" => &["plain", "tls"],
        "Auto connect (on or off)?" => &["off", "on"],
        "Connect at Startup (on or off)?" => &["off", "on"],
        "Login (manual, template or prompts)?" if template.starts_with("world add ") => {
            &["", "manual", "template", "prompts"]
        }
        "Login (manual, template or prompts)?" => &["manual", "template", "prompts"],
        "Auto login (true or false)?" if template.starts_with("character edit") => {
            &["true", "false"]
        }
        "Auto login (true or false)?" => &["", "true", "false"],
        "Rotation (daily or connection)?" => &["daily", "connection"],
        "Log transcripts" if template.starts_with("character edit ") => &["inherit", "off", "on"],
        "Log transcripts" => &["off", "on"],
        "Type (literal or regex)" => &["literal", "regex"],
        "Direction (h or v)" => &["h", "v"],
        "Text starts at (top or bottom)" => &["top", "bottom"],
        "Position (left, right, above or below)" => &["left", "right", "above", "below"],
        "Case (sensitive or insensitive)" => &["sensitive", "insensitive"],
        "Scope (global, world or character)" => &["global", "world", "character"],
        "Action" => mushr::controls::ACTIONS,
        "Color" => &["cyan", "green", "magenta", "blue"],
        _ if label.ends_with("(on or off)?") => &["on", "off"],
        _ if label.ends_with("(on or off)") => &["on", "off"],
        _ => return None,
    })
}

fn generic(cmd: &str) -> Option<(&str, Vec<&'static str>)> {
    let start = cmd.find('<')?;
    let prefix = cmd[..start].trim_end();
    let mut labels = Vec::new();
    for token in cmd[start..].split_whitespace() {
        let label = match token {
            "<character>" => "Character",
            "<world>" => "World",
            "<name>" => "Name",
            "<password>" => "Password",
            "<key>" => "Key",
            "<action>" => "Action",
            "<integer>" => "Integer",
            "<sensitive|insensitive>" => "Case (sensitive or insensitive)",
            "<on|off>" => "Setting (on or off)",
            "<global|world|character>" => "Scope (global, world or character)",
            "<lines>" => "Lines",
            "<template>" => "Template",
            "<command>" => "Command",
            "<text>" => "Text",
            "<title>" => "Title",
            "<ratio>" => "Ratio",
            "<rows>" => "Rows",
            "<number>" => "Number",
            "<cyan|green|magenta|blue>" => "Color",
            _ => return None,
        };
        labels.push(label);
    }
    (!labels.is_empty()).then_some((prefix, labels))
}

pub(super) fn edit_keys(template: &str) -> Vec<&'static str> {
    spec(template)
        .expect("profile edit template")
        .1
        .into_iter()
        .filter_map(|(_, key, _)| (!key.is_empty()).then_some(key))
        .collect()
}

/// Optional fields have a trailing question mark. Values follow this order.
pub(super) fn labels(cmd: &str) -> Vec<&'static str> {
    if let Some((_, fields)) = spec(cmd) {
        return fields.into_iter().map(|(label, _, _)| label).collect();
    }
    generic(cmd).map(|(_, labels)| labels).unwrap_or_default()
}

/// Build a command from individual field values, preserving spaces and quotes.
pub(super) fn command(cmd: &str, values: &[&str]) -> Result<String, String> {
    let (prefix, fields) = if let Some(s) = spec(cmd) {
        s
    } else {
        let (prefix, labels) = generic(cmd).ok_or("Unknown form")?;
        // Only labels are needed for validation in this case.
        return build(prefix, labels.len(), &[], values);
    };
    if prefix == "world add" && !matches!(values.get(3), Some(&("" | "plain" | "tls"))) {
        return Err("Security must be plain or tls".into());
    }
    if prefix == "quick" {
        if values.len() != 3 || values[0].is_empty() || values[1].is_empty() {
            return Err("Host and port are required".into());
        }
        let port = values[1]
            .parse::<u16>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or("Enter a valid port")?;
        let scheme = match values[2] {
            "" | "plain" => "",
            "tls" => "tls://",
            _ => return Err("Security must be plain or tls".into()),
        };
        let host = if values[0].contains(':') && !values[0].starts_with('[') {
            format!("[{}]", values[0])
        } else {
            values[0].to_owned()
        };
        return Ok(format!("quick {scheme}{host}:{port}"));
    }
    if prefix == "trigger add" {
        if values.len() != 4 {
            return Err("Incorrect number of fields".into());
        }
        let kind = if values[1].is_empty() {
            "literal"
        } else {
            values[1]
        };
        let mut result = build(prefix, 3, &fields[..3], &[values[0], kind, values[2]])?;
        if values[3].trim().is_empty() {
            return Err("Enter at least one action, such as bell or copy:Chat".into());
        }
        result.push(' ');
        result.push_str(values[3].trim());
        return Ok(result);
    }
    build(prefix, fields.len(), &fields, values)
}

fn build(prefix: &str, count: usize, fields: &[Spec], values: &[&str]) -> Result<String, String> {
    if values.len() != count {
        return Err("Incorrect number of fields".into());
    }
    let mut out = prefix.to_owned();
    for (i, value) in values.iter().enumerate() {
        let field = fields.get(i);
        if value.is_empty() {
            if field.is_some_and(|f| f.2) {
                continue;
            }
            return Err(format!("{} is required", field.map_or("Field", |f| f.0)));
        }
        let arg = match field {
            Some((_, key, _)) if !key.is_empty() => format!("{key}={value}"),
            _ => value.to_string(),
        };
        out.push(' ');
        if arg
            .chars()
            .all(|c| !c.is_whitespace() && !matches!(c, '\\' | '"' | '\''))
        {
            out.push_str(&arg);
        } else {
            out.push('"');
            for c in arg.chars() {
                if matches!(c, '\\' | '"') {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mushr::automation::parse_command;

    #[test]
    fn macro_form_preserves_command_and_key() {
        let command = command(
            "macro add <key> <command>",
            &["alt-g", "say \"hello there\""],
        )
        .unwrap();
        assert_eq!(
            parse_command(&command).unwrap(),
            ["macro", "add", "alt-g", "say \"hello there\""]
        );
        assert!(super::command("macro add <key> <command>", &["", "look"]).is_err());
        assert!(super::command("macro add <key> <command>", &["F1", ""]).is_err());
    }

    #[test]
    fn registry_forms_have_fields() {
        for (_, template) in crate::profiles::MENU
            .iter()
            .chain(crate::controls::MENU)
            .chain(crate::panes::MENU)
        {
            if template.contains('<') {
                assert!(!labels(template).is_empty(), "{template}");
            }
        }
        assert!(!labels("settings show <* or world or world/character>").is_empty());
    }

    #[test]
    fn quick_and_trigger() {
        assert_eq!(
            command("quick <host:port>", &["::1", "4201", "tls"]).unwrap(),
            "quick tls://[::1]:4201"
        );
        let trigger = "trigger add <name> literal|regex <pattern> <actions>";
        assert!(command(trigger, &["pages", "", "pages you:", " "]).is_err());
        let default = command(trigger, &["pages", "", "pages you:", "bell"]).unwrap();
        assert_eq!(parse_command(&default).unwrap()[3], "literal");
        let result = command(
            trigger,
            &["pages", "regex", "pages you:", "move:Pages bell"],
        )
        .unwrap();
        assert_eq!(
            parse_command(&result).unwrap(),
            [
                "trigger",
                "add",
                "pages",
                "regex",
                "pages you:",
                "move:Pages",
                "bell"
            ]
        );
    }

    #[test]
    fn dock_form_builds_command() {
        let template = "pane dock <name> <left|right|above|below>";
        assert_eq!(
            labels(template),
            ["Name", "Position (left, right, above or below)"]
        );
        assert_eq!(
            choices(template, "Position (left, right, above or below)"),
            Some(["left", "right", "above", "below"].as_slice())
        );
        let command = command(template, &["Page Chat", "above"]).unwrap();
        assert_eq!(
            parse_command(&command).unwrap(),
            ["pane", "dock", "Page Chat", "above"]
        );
    }

    #[test]
    fn world_add_quotes_values() {
        let cmd = "world add <name> <host> <port> [plain|tls]";
        let result = command(
            cmd,
            &[
                "My World",
                "example.org",
                "4201",
                "tls",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
            ],
        )
        .unwrap();
        assert_eq!(
            parse_command(&result).unwrap(),
            ["world", "add", "My World", "example.org", "4201", "tls"]
        );
        assert!(command(cmd, &["", "host", "4201", "", "", "", "", "", "", "", ""]).is_err());
    }

    #[test]
    fn world_add_includes_only_supplied_optional_fields() {
        let cmd = "world add <name> <host> <port> [plain|tls]";
        let result = command(
            cmd,
            &[
                "Town",
                "example.org",
                "4201",
                "",
                "",
                "prompts",
                "",
                "Your name?",
                "Password please",
                "off",
                "on",
                "",
                "",
                "",
            ],
        )
        .unwrap();
        assert_eq!(
            parse_command(&result).unwrap(),
            [
                "world",
                "add",
                "Town",
                "example.org",
                "4201",
                "login=prompts",
                "username-prompt=Your name?",
                "password-prompt=Password please",
                "gmcp=off",
                "mccp2=on"
            ]
        );
        assert!(
            command(
                cmd,
                &[
                    "Town",
                    "example.org",
                    "4201",
                    "invalid",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    ""
                ]
            )
            .is_err()
        );
    }

    #[test]
    fn edit_skips_empty_fields_and_escapes_values() {
        let cmd = "character edit <world> <character> <field=value> ...";
        let result = command(
            cmd,
            &[
                "home",
                "hero",
                "A \"quoted\" name",
                "",
                "true",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
            ],
        )
        .unwrap();
        assert_eq!(
            parse_command(&result).unwrap(),
            [
                "character",
                "edit",
                "home",
                "hero",
                "name=A \"quoted\" name",
                "auto=true"
            ]
        );
    }
}
