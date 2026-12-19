# Keyboard and mouse

Press F1 or open F2 → Settings → Keyboard shortcuts to view and edit shortcuts. Use Up and Down to select an action and Left and Right to select its Primary or Secondary key. Press Enter or click a key cell, then press the shortcut you want. A dash marks an empty cell. Use + to add another binding or Delete to clear the selected key. Clearing the primary key promotes the next binding. If an action has multiple alternate keys, Left and Right cycle through them in the Secondary column. Esc cancels or goes back. Press lowercase e during capture to assign Esc itself. When a key is already assigned, confirm before moving it to the selected action. Changes are saved automatically. Reset shortcuts restores the default bindings and enables mouse input.

| Default | Action |
|---|---|
| F1, F2, F3 | Keyboard shortcuts, menu, worlds |
| F4, F5, F6 | Search command history, toggle live/history output split, next pane |
| F7, F8, F9 | Previous connection, next connection, quick connect |
| F10, F11 | Quit with confirmation, hide the next command or toggle visibility in a password field |
| Alt+1 through Alt+9 | Switch connections |
| Up, Down | Recall previous or newer commands |
| Left, Right, Home, End | Move within input |
| Ctrl+Left, Ctrl+Right | Switch to the previous or next connection in tab order, wrapping at either end |
| Page Up, Page Down, Ctrl+End | Scroll output or return to live output |
| Ctrl+G | Select text in the focused output pane |
| Ctrl+C | Open the quit prompt. Press Ctrl+C again to confirm or Esc to cancel. |

The editor accepts function keys, navigation keys, Alt+letter or digit, and Ctrl+letter. Ctrl+H, Ctrl+I, Ctrl+J and Ctrl+M share terminal codes with Backspace, Tab and Enter. Some terminals reserve additional shortcuts. To move by word in the input editor, select the corresponding action and assign a key.

Click a connection or pane to focus it, scroll with the mouse wheel, and drag pane dividers to resize. Drag the status line above the input to resize the input area. Disable mouse input in Settings to use the terminal’s own selection and scrolling. Changes are saved in `keybindings.json` in the mushr configuration directory.

## Copy output

Drag across text in the main window or a side pane. Release the mouse to keep the selection highlighted, then press **y** or **Enter** to copy. **Esc** or **q** cancels. A click without dragging just focuses the pane.

With the keyboard, focus a pane with **F6** and press **Ctrl+G**. The cursor starts at the beginning of the bottom visible row. You can move freely before highlighting anything. Move to the first character you want, press **v** to start there, then extend the highlight and press **y**. Your command draft stays intact.

- Use **h j k l** or the arrow keys to move, and **w** or **b** to jump by word.
- **0** and **$** move to the start and end of a row. **g** and **G** jump to the beginning and end of the buffered output. **Page Up** and **Page Down** move a screen at a time.
- **V** toggles whole-row selection.

Moving past the top or bottom scrolls the pane, both before and during selection. With the mouse, hold a drag above or below the text area to keep scrolling, or use the wheel. The selection stays anchored while new messages arrive. Copying or cancelling restores the previous view. With F5 split history, Ctrl+G selects the history area and the mouse can select either half. Copying preserves displayed row breaks and removes colors and trailing padding. If no local clipboard utility is available, your terminal must allow OSC 52 clipboard writes.

## Menu navigation

When there are no [tabs to restore](profiles.md#reopening-worlds) and you start without an address, the menu opens with Worlds selected. Press F2 to open it again. The sidebar lists Worlds, Connections, Panes, Automation, Settings, Help and Quit. Use Up and Down to move within the focused pane. Press Right to focus the actions or Left to return to the sidebar. Tab toggles between panes. Press Enter to select an action. Escape goes back or closes the menu. F3 opens the standalone Worlds menu. In **Saved worlds**, press Enter to connect or focus an existing connection, `e` to edit, or Delete to delete the selected entry.

## Backups and factory reset

Open **F2 → Settings → Advanced**. Before importing or resetting, close other copies of mushr and export a backup if you want to keep your current setup.

- **Export configuration backup** saves worlds, characters, passwords, triggers, aliases, pane layouts, shortcuts, appearance and other settings in one JSON file. Press **Tab** in the empty path field to use `~/mushr-backup.json`, or enter a folder or filename. A folder uses `mushr-backup.json` inside it. A filename without an extension gets `.json` automatically. Check the **Save as** preview before pressing **Enter**. Existing files are protected from overwriting. **Saved passwords are in plaintext.** Keep the file private and transfer it securely.
- **Import configuration backup** loads a file from this or another device. Enter its exact path, even for an older file without an extension, and confirm to replace the current configuration. Only import backups you trust, since they can include automatic login commands and triggers. Check any custom log paths on the new device.
- **Reset to factory settings** permanently deletes all the configuration listed above and restores the defaults after confirmation.

Import and reset both close all connections and clear remembered tabs, command history and saved scrollback. Backups exclude remembered tabs, command history, saved scrollback and transcript logs. Existing transcript logs remain on disk.

## Slash commands

Type `/help` for the command manual, available even before connecting. Use `/help pane` to browse a group or `/help pane split` for one command’s syntax and examples. A leading slash also works, as in `/help /connect`. Help and read-only command results appear below live output. Keep typing in the editor to send a line or look up another topic without closing the pane. Scroll with Page Up, Page Down or the mouse wheel over the pane. Esc closes it and keeps your draft. The manual is also under F2 → Help → Command manual.

Type `/commands` from the startup Worlds screen or the command editor. Search by syntax or description, or start with a filter such as `/commands alias`. In the command editor, type a partial local command such as `/pane sp` and press Tab to complete it. If several commands match, Tab fills their shared prefix and opens the filtered command list when no more characters are common. Use Up and Down to select a result. Enter inserts the command for editing. Press Enter again to run it, or use Escape to dismiss the search.

Tab also completes arguments from your saved profiles and the active connection. If several values match, Tab fills the shared prefix. Press Tab again to browse the remaining matches. Enter inserts the selected value without running the command.

- **Worlds and characters** — Type `/connect ho` and press Tab to complete `home`. Then type `he` and press Tab to complete `hero`. Only characters saved under the selected world are offered. Press Enter after the world name to connect without a character.
- **Panes** — After creating a pane named `Page Inbox`, type `/pane hide Pag` and press Tab to insert `/pane hide "Page Inbox"`. Use `/pane reopen` to complete hidden panes. Tab also completes the pane name for `/pane dock`, `/pane move`, `/pane swap`, `/pane remove` and `/pane title`. New names and title text are yours to type.

| Task | Examples |
|---|---|
| Save and open a world | `/world add "My World" example.org 4201 tls`, `/connect "My World"`, `/connect "My World" hero` |
| Connect without saving | `/quick tls://example.org:4201` |
| Manage connections | `/connections`, `/switch 2` (second tab), `/prev`, `/next`, `/disconnect`, `/reconnect`, `/close` |
| Manage panes | `/pane split v Pages`, `/pane next`, `/pane history`, `/scroll live` |
| Automate | `/alias add at attack $*`, `/trigger add pages literal "pages you:" move:Pages bell`, `/trigger list` |
| Customize | `/theme green`, `/status`, `/input height 3`, `/bind alt-m menu`, `/mouse off` |
| Show or hide counters | `/online on`, `/idle off`, `/typed` |
| Open menus or exit | `/menu`, `/worlds`, `/settings`, `/help`, `/help connect`, `/quit` |

Command names ignore case. Arguments retain their case and need quotes around values containing spaces. Leave arguments out to open the corresponding form. For example, `/pane split` prompts for the direction and optional name. A complete slash command such as `/world delete Town` or `/quit` runs immediately. Without a target, `/world delete` and `/character delete` open a picker and ask for confirmation. Use `/world edit Town` to open a prefilled form or `/world edit` to pick a world first. Menu deletions and F10 still ask for confirmation. With automatic login enabled, connecting or reconnecting from the menu or command line sends credentials without a separate prompt. Use `/character password` to open the masked form. Press F11 in the password field to show or hide your entry. Confirming saves it as plaintext on disk. Any inline arguments to this command are discarded.

Online shows time connected, Idle shows time since the last manual submission, and Typed counts only the words currently in the editor. It updates as you type and returns to zero when you submit or clear the line. Local slash commands are excluded. Open F2 → Settings → Appearance → Status bar to toggle each counter. You can also use its slash command alone to toggle it or add `on` or `off`. Visibility is saved across restarts. Hidden input is excluded from Typed.

In normal input, only a slash in the first position starts a local command. Unknown commands stay in the editor for correction. Use `//who` to send literal `/who` without alias expansion. Hidden input (F11, `/hide`, or a password prompt) sends the entire line unchanged, including any leading slashes.

Use `/recent` to search up to 100 local commands shared across tabs until you quit. Local commands stay out of world history and outgoing transcripts. Use `/history` or F4 to search the active connection's input history. Type to filter, use Up and Down to select, and press Enter to recall a command for editing. The search appears in the lower half of the main pane when space permits. On short terminals it uses the output area. Press F4 again to dismiss the search.

In the input editor, Up recalls the previous command when the cursor is on the first displayed row. Down recalls the next command when the cursor is on the last displayed row. On other rows, the arrows move the cursor within the input. When you recall history from an unfinished draft, press Down past the newest command to restore the draft.

F5 or `/pane history` splits the focused pane into scrollback and live output. Use `/scroll live` to return to the newest output.

Each pane keeps 10,000 lines of output in scrollback by default. In an open tab, use **F2 → Settings → Scrollback settings** or `/pane limit <lines>` to change the line limit for its pane settings. To recover output after a crash, enable persistence in the same settings form or run `/settings scrollback persist=on`. Persistence is global, defaults to off, and takes effect when you open a tab. See [scrollback recovery](profiles.md#scrollback-recovery) for storage details.

Under **F2 → Settings → History settings**, **Command history limit** controls how many commands each connection remembers for recall. The default is 1,000 commands. History stays in memory unless you enable persistence. For example, `/settings history limit=1000 persist=on` saves up to 1,000 commands between sessions.

F2 → Settings → Appearance shows the current values under **Dimensions**. Press Enter to edit the selected value.

Main output wraps at word boundaries at 80 columns by default, or sooner in narrower panes. Use `/output width 100` or F2 → Settings → Appearance → Output width to change the maximum across connections. Long words split as needed. This only changes how text is displayed.

Input has its own 80-column maximum, including the prompt. Set it with `/input width 100` or F2 → Settings → Appearance → Input width. A single row scrolls horizontally. With multiple rows, input wraps at word boundaries without adding line breaks to your command.

Drag the status line above the input, use `/input height <rows>`, or open F2 → Settings → Appearance → Input height to set the input area to 1–20 terminal rows. The default is one row. Longer input wraps when multiple rows are available, and the view follows the cursor. The area shrinks automatically in small terminals. The setting is saved in `appearance.json` and applies to all connections.
