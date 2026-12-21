# Panes and automation

Use F2 → Automation to manage rules while connected or offline. Each
**Add alias**, **Add trigger** and **Add macro** action opens the scope tree.
Select a world for shared rules, a character beneath it for individual rules,
or **Global** for every world. Press Enter to open the form. Saving returns
to Automation. Esc from the form returns to the tree to choose another scope.

**List triggers**, **List aliases** and **List macros** also open the scope
tree. Press Enter to browse the selected scope and Enter on a rule to edit it.
Esc returns to the tree, and Esc again returns to Automation. The current
scope is highlighted when available. Preview and trigger setting actions also
prompt for a scope. Your connection stays open, and saved changes apply to all
affected sessions. The `/scope` command remains available
for selecting a scope for slash commands.

A character rule overrides a same-name world rule, which
overrides a global rule. Adding a rule again replaces it.

Lists and previews use the rules in effect for the selected scope. To change
or remove an inherited rule, choose its original scope first. Use Left and
Right in the Name field to select a saved rule. Move to **Confirm** with
Tab or Enter and press Enter to apply the change.

In **Add alias**, enter `at` for Name and `attack $*` for Template.
**Preview alias** with `at goblin` shows `attack goblin` without sending it.
Use `$1` through `$9` for quoted or single-word arguments and `$rest` for all
arguments after the first. Expansion runs once.

## Keyboard macros

Use **F2 → Automation → Add macro** to bind a key to a command. Select the
world or character when prompted, then enter the key and command. The binding
is saved for that scope and is available when you connect to it. Global macros
apply across worlds. A character binding overrides a world binding on the same
key, and a world binding overrides a global binding.

For example, bind `alt-g` to `get all`. Pressing the key while connected
expands aliases and sends the command without changing your draft.
Macros take precedence over shortcuts while playing. They are inactive in
menus, copy mode and password prompts. You can also use
`/macro add alt-g "get all"` in the selected scope and
`/macro list` to inspect bindings.

## Editing rules

In **List aliases**, **List triggers** and **List macros**, use Up and Down to select a rule.
Editing a disabled alias keeps it disabled.

| Key | Action |
| --- | --- |
| Enter | Edit the selected rule |
| c | Copy the selected rule to another scope |
| m | Move the selected rule to another scope |
| Delete | Delete it immediately |
| d | Disable it |
| e | Enable it |
| Shift+Up / Shift+Down | Move a trigger earlier or later in the matching order |

To copy or move a rule, press **c** or **m** in any of the three lists, then
select a world, a character beneath it, or Global in the tree. Press Enter to
apply the transfer or Esc to cancel. A copy leaves the source rule in place.
A move removes it after saving the destination. Transfers to the same scope
or to a scope that already has a rule with the same name or macro key are
rejected. To edit an inherited rule, press Esc and select its original scope
in the tree. You can copy an inherited rule directly from the list.
To move it, first select the scope that owns it.

Only triggers have priorities. Higher priorities run first. Ties are resolved by trigger name.

In **Add trigger**, the default type is literal. Use Left or Right to select
regex for a regular expression. Enter patterns directly, without surrounding
quotes. Press **Enter** on **Actions** to open the picker. Use the arrow
keys to browse actions and read what each one does. Press Enter to add one.
For **Move to pane** or **Copy to pane**, type a name or use Up and Down to select an existing pane. New panes open
on the first match. For **Highlight match**, choose a text color and then
a background. For **Padding**, select a side, enter its size and press Enter.
Repeat for any other sides, then choose **Apply**.
Choose **Done**, then Tab to **Confirm** and press Enter to save.

To remove an action, select its current entry and press Delete. Esc backs out
of a choice or cancels the picker without changing the form.

You can also type actions directly. This example routes pages to a separate
pane and rings the terminal bell.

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

Highlight changes only the first match in each incoming line. For example,
a literal pattern of `pages you:` with `highlight:yellow,blue` colors those
words yellow on blue and leaves the rest of the message alone. Use
`align:left`, `align:center` or `align:right` to position the whole line.
If several rules set alignment, the first one in priority order wins.
`border` draws a box around each matching message, including its wrapped
rows. The box fits the widest row with one space on either side when room
allows. Alignment positions the whole box. Copies share the formatting. For example, try
`/trigger add alerts literal WARNING highlight:brightred align:center border bell`.

Use `padding:top,right,bottom,left` to leave space outside the message and
its optional border. Top and bottom count blank rows. Right and left count
columns reserved before wrapping. Use zero for sides that need no space.
Padding is optional. The first matching rule that sets padding wins.

For example, in an 80-column pane these triggers keep incoming and outgoing
messages on opposite halves of the pane, even when they wrap.

```text
/trigger add incoming literal "pages you:" align:left border padding:0,40,0,0
/trigger add outgoing literal "You page" align:right border padding:0,0,0,40
```

Once a trigger opens a pane, use **F2 → Panes → Dock pane** to place it
to the left, right, above or below the main output. The input stays at the
bottom across the full width. For example, to keep pages on the left and
chat on the right, run these commands after both panes have opened.

```text
/pane dock Pages left
/pane dock Chat right
```

Choose **F2 → Panes → Text origin**, select the pane and choose **top** or
**bottom**. For example, `/pane origin Pages top` starts the first message
just below the pane title. The default, `bottom`, keeps the newest message
at the foot of the pane. Both keep messages in chronological order and
scroll as the pane fills. Each pane remembers its own choice.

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

Use F2 → Panes → Split pane to split the focused pane. Choose `v` for
side-by-side panes or `h` for stacked panes, then enter an optional name. F6 cycles focus. Drag a
divider or enter a proportion such as `0.6` in Resize pane. Swap panes exchanges
the focused pane with a named pane. Hiding keeps the buffer active. Remove
references from triggers before deleting a spawn. Pane commands save the layout
and view settings automatically. When a trigger opens a new pane, the layout
is saved immediately, even if scrollback persistence is off. Use Save pane
settings to save explicitly.

A separator marks the first unread line in each pane, including the main pane.
While the terminal has focus, new output in the current session counts as
read in every pane showing live output, regardless of keyboard focus.
A pane scrolled back into history still marks new lines as unread.

Output arriving in a background session or while the terminal is unfocused
is marked unread. Returning preserves the existing count and separator.
When the visible session has unread output, one continuous minute of terminal
focus clears counts and separators in all its panes. This also works when you
switch sessions without leaving the terminal. New output during that minute
doesn't restart the timer. Switching sessions or losing focus resets the timer.
Background sessions keep their unread markers.

To clear a separator sooner, click the pane, move pane focus to it, or scroll
to the latest output. The mouse wheel scrolls the pane under the pointer without
moving keyboard focus, so the next unread message gets a fresh separator.

If you use tmux, add `set -g focus-events on` to `~/.tmux.conf`. For a
running server, run `tmux set -g focus-events on`, then detach and reattach
your client. The outer terminal must support focus reporting. Without focus
events, mushr assumes the terminal has focus.

Use **F2 → Panes → Unread separator** or `/pane unread off`
to hide separators while keeping unread counts. Use `/pane unread on` to
restore them. This preference is saved with the pane layout.

Page Up and Page Down scroll the focused pane. Use `/scroll live` to return to
live output. F5 toggles a live view below the focused pane's scrollback.
F4 opens searchable command history in the lower half of the main pane when
space permits. Choose a command to recall it into the input. The history view
uses the output area on short terminals.

Under F2 → Settings → Appearance, set Input width and Output width in columns
or Input height in rows. The output width limits wrapping in the main pane.
The input width limits the editor width. Widths range from 2 to 65,535 columns
and are constrained by available space. Drag the input divider to adjust its
height. Timestamps use UTC. In an open tab, use **Settings → Scrollback settings**
or `/pane limit <lines>` to change the line limit for the active pane settings.
The same settings form controls global [scrollback recovery](profiles.md#scrollback-recovery).
Reducing the scrollback limit discards the oldest
lines immediately. Automation lives in `automation.json`, with layouts and
view settings under `layouts/`.
