# Panes and automation

Connect to a world, then use F2 → Automation. Choose **Rule scope** to edit
`global`, `world` or `character` rules. The starting scope is the most specific
one available. A character rule overrides a same-name world rule, which
overrides a global rule. Adding a rule again replaces it.

In **Add alias**, enter `at attack $*` to send `attack goblin` when you type
`at goblin`. Use `$1` through `$9` for quoted or single-word arguments and
`$rest` for all arguments after the first. Expansion runs once. Preview an
alias by entering the command as you would type it in the game.

In **Add trigger**, enter a name, `literal` or `regex`, a quoted pattern and
actions. For example, enter the following to direct private pages to a
separate pane and ring the terminal bell.

```text
pages regex "^(.+?) pages you: (.*)$" move:Pages highlight:brightmagenta+bold bell
```

Other actions include `copy:Chat`, `highlight:yellow,blue`, `hide` and
`activity`. Optional settings include `priority=10`, `case=insensitive`,
`enabled=off` and `suppress=on`. Suppression stops further rule matching.
Preview trigger shows matching actions for sample text. GMCP messages match
as a package name followed by a space and the payload. Double backslashes
in quoted patterns to preserve a literal backslash through command parsing.

Use F2 → Panes to split the focused pane. Enter `v Pages` for side-by-side
panes or `h Chat` for stacked panes. F6 cycles focus. Drag a divider or enter
a proportion such as `0.6` in Resize pane. Swap panes exchanges the focused
pane with a named pane. Hiding keeps the buffer active. Remove references
from triggers before deleting a spawn.

Page Up and Page Down scroll. Ctrl+End returns to live output. F5 adds a live
view while reading older text. Save pane settings to preserve drag and split
changes. Timestamps use UTC. Reducing the scrollback limit discards the oldest lines immediately. Automation lives in `automation.json`, with layouts and view settings
under `layouts/`.
