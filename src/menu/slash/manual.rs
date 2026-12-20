use super::*;

const GUIDE: &str = r#"Getting started
Save a world with /world add "My World" example.org 4201 tls
Then use /connect "My World" to play. For a one-time visit, use /quick host:port.

Talking to a world
Type normally to send a line. A leading / runs a local command. Use //who to send /who literally. Hidden input sends everything directly to the world.

Finding a command
Try /help connect, /help pane or /help pane split. Use /commands to search and insert a command. Tab completes names in the editor.

Reading the examples
Replace <values>, leave out [optional parts] and choose one option separated by |. Quote names with spaces. Many commands open a form when you omit the arguments.

Worlds and characters
/worlds  /world  /character  /connect  /quick  /protocols

Connections and tabs
/connections  /switch  /prev  /next  /disconnect  /reconnect  /close

Reading and writing
/panes  /pane  /scroll  /timestamps  /history  /recent  /hide

Automation
/automation  /scope  /alias  /trigger  /macro  /save  /reload

Appearance and controls
/settings  /appearance  /theme  /status  /online  /idle  /typed  /input  /output  /bind  /unbind  /reset  /mouse

Getting around
/menu  /commands  /help  /quit"#;

fn description(command: &str) -> &'static str {
    match command {
        "help" => {
            "Read the guide or look up a command with or without its slash. Try /help /trigger add."
        }
        "commands" => {
            "Search names and descriptions. Enter puts the selection in your editor so you can change it before running it. Try /commands pane."
        }
        "recent" => {
            "Recall a local slash command from any tab. The last 100 are available until you quit."
        }
        "history" => {
            "Search commands sent to the active world. Select one to edit it before sending again. For local commands use /recent."
        }
        "menu" => "Open the main menu to manage worlds, connections, panes and settings.",
        "worlds" => "Open the Worlds menu to choose or manage saved destinations.",
        "world list" => {
            "See which worlds you have saved. Use /connect with a world name to open it."
        }
        "world add" => {
            "Save a server address for later. Choose tls for an encrypted connection. Example: /world add Town example.org 4201 tls"
        }
        "world edit" => {
            "Open the saved details with /world edit Town or change fields directly with /world edit Town port=4202."
        }
        "world delete" => {
            "Remove a saved world and its characters immediately. Omit the name to pick a world and confirm first."
        }
        "character list" => "List saved characters. Supply a world name to narrow the list.",
        "character add" => {
            "Save a character and login name under a world. Example: /character add Town Hero alice"
        }
        "character edit" => {
            "Change a saved login. Use /character edit Town Hero to review the current values in a form."
        }
        "character delete" => {
            "Remove the named character immediately. Omit the arguments to choose and confirm first."
        }
        "character password" => {
            "Choose a character and enter its password in a masked form. Inline arguments are discarded. Saved passwords are stored in plaintext."
        }
        "connect" => {
            "Open a saved world, optionally as a character. Automatic login can send saved credentials immediately. Example: /connect Town Hero"
        }
        "quick" => {
            "Connect without saving a world. For an encrypted connection use /quick tls://example.org:4201."
        }
        "protocols" => {
            "Choose whether to negotiate GMCP data and MCCP2 compression, in that order. Use * for defaults. Example: /protocols Town on off"
        }
        "connections" => "Open the connection menu to switch tabs or manage the active connection.",
        "switch" => {
            "Focus a tab by its position, counting from 1. Use /switch 2 for the second tab."
        }
        "prev" => "Move to the previous tab, wrapping from the first to the last.",
        "next" => "Move to the next tab, wrapping from the last to the first.",
        "disconnect" => "End the active network connection but keep its tab and output available.",
        "reconnect" => "Connect the active tab again. Automatic login may resend your credentials.",
        "close" => "Close the active tab. Use /disconnect to keep the tab open.",
        "hide" => {
            "Send the next line privately, without alias expansion or local command handling. Even a leading slash goes to the world."
        }
        "quit" => "Exit mushr immediately, closing all connections without a confirmation prompt.",
        "panes" => "Open the pane menu to arrange output and manage scrollback.",
        "pane split" => {
            "Divide the focused pane horizontally (h) or vertically (v). Give the new pane a name to route messages to it. Example: /pane split v Pages"
        }
        "pane swap" => "Exchange the focused pane’s position with the named pane.",
        "pane reset" => "Restore the default pane layout. For shortcut defaults use /reset.",
        "pane unread" => {
            "Show or hide the unread separator in all panes. Example: /pane unread off"
        }
        "pane limit" => {
            "Set how many lines each pane retains for scrolling back. Example: /pane limit 10000"
        }
        "pane remove" => {
            "Remove a pane from the layout. To put it away temporarily use /pane hide."
        }
        "pane hide" => "Take a pane out of view until you use /pane reopen.",
        "pane reopen" => "Bring a hidden pane back into view. Example: /pane reopen Pages",
        "pane title" => {
            "Change the displayed title. Example: /pane title Pages \"Private messages\""
        }
        "pane move" => "Focus a pane by name. To reposition it use /pane dock.",
        "pane resize" => {
            "Adjust the split around the focused pane. Use /pane resize 0.5 for equal shares."
        }
        "pane history" => {
            "Show scrollback alongside live output in the focused pane. Run again to return to a single view."
        }
        "pane next" => "Move focus to the next pane in this tab.",
        "pane dock" => {
            "Place the named pane beside the focused pane. Example: /pane dock Pages right"
        }
        "pane origin" => {
            "Choose where text starts when a pane is partly empty. Example: /pane origin Pages top"
        }
        "scroll up" => "Read older output in the focused pane.",
        "scroll down" => "Move toward newer output in the focused pane.",
        "scroll live" => "Jump to the latest output and follow incoming lines.",
        "timestamps" => "Show or hide the time on output lines. Example: /timestamps on",
        "automation" => "Manage aliases, triggers and macros, even before connecting.",
        "scope" => {
            "Choose where to edit rules. Character rules override world rules, which override global rules."
        }
        "alias list" => "Review the aliases available in the selected scope.",
        "alias add" => {
            "Expand a short command once before sending it. $* inserts all arguments and $1 inserts the first. With /alias add at attack $*, typing at goblin sends attack goblin."
        }
        "alias preview" => {
            "Check an expansion without sending it. Example: /alias preview at goblin"
        }
        "alias remove" => {
            "Delete an alias from its original scope. An inherited alias may take its place."
        }
        "trigger list" => "Review rules that watch incoming text in the selected scope.",
        "trigger add" => {
            "Match incoming text literally or with a regular expression. To move matching lines and ring the bell, create Pages first, then use /trigger add pages literal \"pages you:\" move:Pages bell"
        }
        "trigger preview" => "Test sample text against your rules to see which triggers match.",
        "trigger case" => {
            "Choose whether capitalization matters. Example: /trigger case pages insensitive"
        }
        "trigger suppress" => "Turn on to stop checking further rules after this trigger matches.",
        "trigger priority" => {
            "Higher numbers run first. Ties are resolved by name. Example: /trigger priority pages 10"
        }
        "trigger enable" => "Resume checking incoming lines against a saved trigger.",
        "trigger disable" => "Pause a trigger without deleting its pattern or actions.",
        "trigger remove" => {
            "Delete the named rule from its original scope. Use /trigger disable to pause it instead."
        }
        "macro list" => "See which keys send commands in the selected scope.",
        "macro add" => {
            "Assign a key to send a world command while playing. Macros take precedence over shortcuts. Example: /macro add alt-g \"get all\""
        }
        "macro enable" => "Reactivate the command assigned to a key.",
        "macro disable" => "Pause a key’s macro while keeping the saved command.",
        "macro remove" => "Delete the macro assigned to a key in its original scope.",
        "save" => "Write the current pane settings to disk.",
        "reload" => "Read saved pane and automation settings from disk again.",
        "settings" => "Open settings for appearance, history, controls and configuration backups.",
        "settings show" => {
            "Inspect settings for a scope. Use /settings show * for global settings or /settings show Town/Hero for a character."
        }
        "settings history" => {
            "Set the command recall limit per connection and whether to save commands between sessions. Example: /settings history limit=1000 persist=on"
        }
        "settings scrollback" => {
            "Save output for recovery after a crash. This global choice applies to newly opened tabs. Example: /settings scrollback persist=on"
        }
        "appearance" => {
            "Choose an accent color, toggle the status bar and its counters, or adjust input and output dimensions."
        }
        "theme" => "Choose the accent color used in the interface. Example: /theme green",
        "status" => "Show or hide the status line above the editor.",
        "online" => {
            "Show or hide the Online connection timer. Use /online on or /online off, or omit the argument to toggle."
        }
        "idle" => {
            "Show or hide the Idle timer since the last manual submission. Use /idle on or /idle off, or omit the argument to toggle."
        }
        "typed" => {
            "Show or hide the Typed word count. Use /typed on or /typed off, or omit the argument to toggle."
        }
        "input height" => {
            "Reserve 1 to 20 rows for typing. Longer lines wrap when you use multiple rows. Example: /input height 3"
        }
        "input width" => {
            "Set the maximum editor width including the prompt across all tabs. Example: /input width 80"
        }
        "output width" => {
            "Set the maximum line width for main output across tabs. Narrower panes wrap sooner. Example: /output width 100"
        }
        "bind" => {
            "Assign a key to an app action. Example: /bind alt-m menu. To send a world command use /macro add."
        }
        "unbind" => "Remove a key’s shortcut assignment. Example: /unbind alt-m",
        "reset" => "Restore default keyboard shortcuts and turn mouse input back on.",
        "mouse on" => "Let mushr handle clicks, wheel scrolling, selection and divider dragging.",
        "mouse off" => "Return mouse selection and scrolling to your terminal.",
        _ => "",
    }
}

fn page(args: &str) -> Result<String> {
    let topic = args
        .trim()
        .trim_start_matches('/')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if topic.is_empty() {
        return Ok(GUIDE.into());
    }
    let mut entries = vec![];
    for (_, template) in registry() {
        let command = name(template);
        if command == topic
            || command
                .split_once(' ')
                .is_some_and(|(group, _)| group == topic)
        {
            let syntax = if command == "character password" {
                command
            } else {
                template
            };
            entries.push(format!("/{syntax}\n{}", description(command)));
        }
    }
    if entries.is_empty() {
        return Err("Unknown help topic. Try /help or search with /commands".into());
    }
    entries.sort();
    Ok(entries.join("\n\n"))
}

impl App {
    pub(super) fn open_manual(&mut self, args: &str) -> Result<()> {
        self.show_info("Command manual", page(args)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_covers_registry() {
        for (_, template) in registry() {
            let command = name(template);
            let group = command.split_whitespace().next().unwrap();
            assert!(
                GUIDE
                    .split_whitespace()
                    .any(|s| s.strip_prefix('/') == Some(group)),
                "{group}"
            );
            assert!(!description(command).is_empty(), "{command}");
            assert!(page(group).unwrap().contains(&format!("/{command}")));
        }
        assert!(!page("character").unwrap().contains("<password>"));
        assert!(page("pane missing").is_err());
    }
}
