# Panes and automation

Connect to a world, then use F2 → Automation. Choose **Rule scope** to edit
`global`, `world` or `character` rules. The starting scope is the most specific
one available. A character rule overrides a same-name world rule, which
overrides a global rule. Adding a rule again replaces it.

Lists and previews use the rules in effect for the connection. To change
or remove an inherited rule, choose its original scope first. Use Left and
Right in the Name field to select a saved rule. Move to **Confirm** with
Tab or Enter and press Enter to apply the change.

In **Add alias**, enter `at` for Name and `attack $*` for Template.
**Preview alias** with `at goblin` shows `attack goblin` without sending it.
Use `$1` through `$9` for quoted or single-word arguments and `$rest` for all
arguments after the first. Expansion runs once.

In **List aliases** and **List triggers**, use Up and Down to select a rule.
Editing a disabled alias keeps it disabled.

| Key | Action |
| --- | --- |
| Enter | Edit the selected rule |
| Delete | Delete it immediately |
| d | Disable it |
| e | Enable it |
| Shift+Up / Shift+Down | Move a trigger earlier or later in the matching order |

Only triggers have priorities. Higher priorities run first. Ties are resolved by trigger name.

In **Add trigger**, the default type is literal. Use Left or Right to select
regex for a regular expression. Enter patterns directly, without surrounding
quotes. For example, these fields route pages to a separate pane and ring
the terminal bell.

| Field | Value |
| --- | --- |
| Name | `pages` |
| Type | `regex` |
| Pattern | `^(.+?) pages you: (.*)$` |
| Actions | `move:Pages highlight:brightmagenta+bold bell` |

Enter at least one action. Separate multiple actions with spaces.
Other actions include `copy:Chat`, `highlight:yellow,blue`, `hide` and
`activity`. Optional settings include `priority=10`, `case=insensitive`,
`enabled=off` and `suppress=on`. Suppression stops further rule matching.
Preview trigger shows matching actions for sample text. GMCP messages match
as a package name followed by a space and the payload. When using slash commands, double backslashes
in quoted patterns to preserve a literal backslash through command parsing.

Once a trigger opens a pane, use **F2 → Panes → Dock pane** to place it
to the left, right, above or below the main output. The input stays at the
bottom across the full width. For example, to keep pages on the left and
chat on the right, run these commands after both panes have opened.

```text
/pane dock Pages left
/pane dock Chat right
```

Panes docked above the main output share one row. Panes docked below it
share a separate row above the input. For example, these commands put
Pages and Chat side by side below the main output.

```text
/pane dock Pages below
/pane dock Chat below
```

Use `above` in both commands to put the row at the top instead.
Docking reopens a hidden pane, keeps its messages and saves the
layout automatically. Use the pane name, even if you changed its title.

Use F2 → Panes to split the focused pane. Enter `v Pages` for side-by-side
panes or `h Chat` for stacked panes. F6 cycles focus. Drag a divider or enter
a proportion such as `0.6` in Resize pane. Swap panes exchanges the focused
pane with a named pane. Hiding keeps the buffer active. Remove references
from triggers before deleting a spawn.

Page Up and Page Down scroll. Ctrl+End returns to live output. F5 adds a live
view while reading older text. Save pane settings to preserve drag and split
changes. Timestamps use UTC. Reducing the scrollback limit discards the oldest lines immediately. Automation lives in `automation.json`, with layouts and view settings
under `layouts/`.
