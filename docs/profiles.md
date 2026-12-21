# World and character profiles

Profiles are saved in `worlds.json`. A world can be opened manually, or it can
contain character entries that select a username and optional automatic login
flow. Passwords are kept in the separate `credentials.json` file and are never
written into a world profile.

Open **Worlds** (F3) to browse the **Saved worlds** tree. Press Enter on a world or character to connect, or to open its tab if already connected. Press `e` to edit or Delete to delete the selected entry. Open **Settings** (F2 → Settings) for history and a summary of saved settings. Use Tab or the Up and Down keys to move between form fields. Enter names with spaces directly and select **Confirm** to apply. The examples below show command syntax. When typing slash commands, enclose names containing spaces in double quotes.

In **Add world**, only Name, Host, and Port are required. Set Login to **template** to show the Template field, or choose **prompts** to show Username prompt and Password prompt. Leaving Login blank or choosing **manual** hides all three fields. Switching modes keeps your entries until you confirm, when only the fields for the selected mode are saved. Blank fields keep their defaults, including manual login and the prompt strings `name` and `password`.

The **Saved worlds** tree shows saved worlds with their characters underneath. Worlds without characters stay visible. Type `/character list` to list all characters, or `/character list <world>` to see IDs, names, and usernames for one world.

Choose **Add character** or type `/character add`, select a saved world, then enter the character name. Leave **Username** blank to use the character name. You can also configure [logging](#logging) before you confirm. Press Escape in the form to return to the world list.

## Reopening worlds

Run `mushr Home` to connect to a saved world or `mushr Home.Hero` to connect as a saved character. Use names or IDs and quote spaces, as in `mushr "My World.Hero"`. Mushr restores your tabs, then focuses and connects the requested tab, opening it if needed. Other tabs follow their usual startup settings.

Start mushr without a server address to reopen the tabs you left open when you quit. Mushr restores their order and the active tab, including Quick connect tabs. Giving a server address on the command line opens just that address.

**Tabs reopen offline by default**, including worlds saved before this option was added. Type `/reconnect` to connect the active tab. Quick connect tabs always reopen offline.

Enable **Connect at Startup** to open a saved world or character every time you start mushr without an address. This is off by default. Each entry is independent. Enabling both a world and a character opens two tabs, one without a character and one for that character. Mushr reuses restored tabs. For example, use `/world edit Home startup=on` or `/character edit Home Alice startup=on`.

To connect a saved world only when its tabs reopen, set **Auto connect** to **on** in **Add world** or **Edit world**. You can also use `/world edit Home auto-connect=on`. The setting applies to every character on that world. **Auto login** separately controls whether a character sends credentials once connected. With both options enabled, mushr can send saved credentials at startup.

Use `/disconnect` to keep a particular tab offline until you use `/reconnect`, even with either connection option enabled. Use `/close` to remove the tab. Turn off **Connect at Startup** if you want it to stay closed on the next launch.

The local `open-sessions.json` file records profile IDs or Quick connect addresses, connection preferences and the active tab. It excludes passwords, unsent input and scrollback.

## Sending a command when idle

Set **Idle minutes** and **Send if idle** on a world or character. Both profiles start with idle sending off. For example, `/character edit Home Alice idle_minutes=10 "idle_send=look around"` sends `look around` after ten minutes without an outgoing command and repeats every ten minutes while idle. Set `idle_minutes=0` to stop. Changes apply to open sessions immediately.

Each tab uses its own profile. A world’s idle command applies only to connections opened without a character. Incoming messages leave the timer running. Mushr waits for automatic login to finish and pauses while input is hidden. It sends one literal line directly to the server, leaving your draft and command history alone. Avoid putting passwords in this field because the command is stored in `worlds.json`.

## Editing and deleting profiles

Press `e` in **Saved worlds** to edit the selected world or character, or use `/world edit` and `/character edit` to select entries through the command forms. Edit forms show the current values. **Confirm** saves only your changes. Escape discards the draft and returns to the picker. Use **Delete** in the edit form to remove that entry. The deletion prompt opens with **Cancel** selected.

## World commands

```text
world list
world add <name> <host> <port> [plain|tls] [auto-connect=on|off] [login=<manual|template|prompts>] [template=<text>] [username-prompt=<text>] [password-prompt=<text>]
world edit <world> name=<name> host=<host> port=<port> security=<plain|tls>
world edit <world> auto-connect=on|off
world edit <world> login=<manual|template|prompts>
world edit <world> template="connect {name} {password}"
world edit <world> username-prompt=<text> password-prompt=<text>
world delete <world>
```

Use Left and Right to cycle through fixed choices and saved profiles. World and character IDs are generated from names and stay the same after a rename. If an ID is taken, mushr adds a numeric suffix. Existing IDs still work. For example, use `/world add "My World" example.org 4201 tls`, then `/character add "My World" Alice Alice` and `/connect "My World" Alice`. Ports
must be between 1 and 65535. TLS connections use certificate and hostname
verification.

## Character commands

```text
character list [world]
character add <world> <name> <username> [auto=true] [credential=<key>] [logging=inherit|on|off]
character edit <world> <character> name=<name> username=<username> auto=<on|off>
character edit <world> <character> credential=<key>
character password
character delete <world> <character>
```

Use **Add character** or `/character edit` to set a password. The `/character password` shortcut also opens a masked form and discards inline arguments.

Password fields start masked. With **Password** selected, press **F11** to show or hide the value. When editing a character, press **F11** with the field empty to preview the saved password. Typing starts a masked replacement. Leaving the field hides the password again. Saving stores the password as plaintext in
`credentials.json`. Anyone with access to that file or its backups can read it.
Plain TCP sends credentials without encryption.

### Automatic character login

1. When adding or editing a character, enter a name. Leave **Username** blank to use that name at login, or enter a different server username.
2. Enable **Auto login** to allow automatic login. Use Left and Right to choose **Login method**. New characters default to manual login. **inherit** uses the world method shown in parentheses. **manual** sends nothing. Choose **template** for a single login command or **prompts** for separate username and password prompts.
3. Leave the template and prompt fields blank to use the world's values. The default template is `connect {name} {password}`. Use placeholders here and keep the password out of the template.
4. Enter the password in the masked **Password** field and confirm plaintext storage when you save. Leave it blank to keep an existing password. Saving the password generates a credential key if needed. Custom keys remain available through `credential=` in slash commands. Open the saved character entry to log in.

For example, `/character edit Home Hero auto=true login=template` selects template login for Hero alone. Character commands also accept `template=`, `username-prompt=` and `password-prompt=`. Clear an override with an empty value. Use `login=inherit` to follow the world's method again.

## Logging

In **Edit world**, set **Log transcripts** to choose the default for that world.
Logging starts off for new worlds.

In **Add character** or **Edit character**, use Left and Right on **Log transcripts**
to choose how mushr records that character’s sessions.

- **inherit** follows the world’s settings, including later changes. This is the default.
- **on** shows the world’s current settings as a starting point. Customize the directory,
  filename, rotation, timestamps, commands and color for this character.
- **off** skips transcripts for this character even when the world records them.

Select **Confirm** to save. Changes apply on the next connection. For example,
`/character add Home Alice Alice logging=on commands=off` records Alice’s first
session without including her outgoing commands.

Existing worlds that used global logging defaults keep
those settings when they move to per-world logging.

```text
world edit ares logging=on timestamps=on commands=off ansi=off
character edit ares hero logging=on ansi=on filename="{world}-{char}-{date}.html" rotation=daily
settings show ares/hero
```

For one HTML file per day, set **Filename** to `{world}-{char}-{date}.html`,
**Rotation** to **daily** and **Color** to **on**. The second command above
writes a file such as `Ares-hero-2025-01-01.html`. To restore the
world's settings later, use `/character edit ares hero logging=inherit`.

- `{world}` uses the current world name, including spaces and capitalization.
  Characters that could create a path or are invalid in filenames become underscores.
- `{char}` or `{character}` uses the saved character ID, or `manual` when
  connecting without a character.
- `{date}` uses the UTC date in `YYYY-MM-DD` format.

Choose **continuous** (`rotation=continuous`) to append across sessions.
For example, with **Color** on and **Filename** set to
`{world}-{char}.html`, each connection appends to `example-hero.html`
for the world `example` and character `hero`. Continuous rotation keeps your
extension and adds no suffix. Omit `{date}` to keep using the same file
across days. If included, it expands to the connection start date.

Daily rotation appends to the same file until midnight UTC. If you omit
`{date}`, mushr adds the date before the extension. With **connection**
rotation, `{date}` uses the connection start date and mushr adds a unique
suffix for each connection.

Leave **Directory** blank to use the client's logs folder. A leading
`~/` in a custom directory refers to your home directory.
**Timestamps** adds the local date and time to each line using the system
locale when available. HTML transcripts include trigger highlights.

**Color** selects HTML or plain text. With daily or connection
rotation, HTML uses `.html` and plain text uses `.log`.
Open a color transcript (`.html`) in a browser
to toggle colors and recorded timestamps independently.

## Connection protocols

Configure GMCP and MCCP2 negotiation in **Add world** or **Edit world**. Both are enabled by default. Changes apply to new connections. The `/protocols` command can also set preferences for a saved world or `*` for the default. World-specific settings take precedence.

```text
protocols * on on
protocols ares on off
```

## History settings

```text
settings history limit=500 persist=on
```

Open **Settings → History settings** to edit these values. History settings apply globally. Each connection keeps its own history of up to
1,000 commands by default. You can change the limit to any positive integer.
Persistence is off by default. Persistent history saves on session close.

## Scrollback recovery

Open **F2 → Settings → Scrollback settings** to edit persistence and the line limit. The limit applies to the active world or character's pane settings. The limit field is available when a tab is open. You can also use `/pane limit <lines>` in a tab. Each pane keeps up to 10,000 lines by default.

Use `/settings scrollback persist=on` to save main and named pane output between sessions. Persistence applies globally, is off by default, and takes effect for newly opened tabs. Command history and transcript logging have separate settings.

Mushr saves changed output about every five seconds and again when the tab closes. A crash can lose output since the last completed save. Reopening the same world and character restores the saved lines without running triggers again. Quick connections are grouped by host, port and TLS setting. Tabs with the same target share a file, so the last save wins.

Saved output can contain private conversations. Files are stored unencrypted under `history/scrollback-*.history` in the configuration directory. Running `/settings scrollback persist=off` disables recovery for newly opened tabs and leaves earlier files in place. Configuration backups exclude scrollback. Importing a backup or resetting to factory settings clears it.

Choose **Clear saved scrollback** in **Settings → Scrollback settings** to remove saved output for all worlds, characters and quick connections. The prompt defaults to **Cancel**. Clearing leaves open panes, command history and transcripts intact. If persistence is enabled, only output received after clearing is saved again.
