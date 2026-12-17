# World and character profiles

Profiles are saved in `worlds.json`. A world can be opened manually, or it can
contain character entries that select a username and optional automatic login
flow. Passwords are kept in the separate `credentials.json` file and are never
written into a world profile.

Open Worlds or Settings and choose an action. Use Tab or the Up and Down keys to move between fields. Enter names with spaces directly and select **Confirm** to apply. The examples below show command syntax. When typing slash commands, enclose names containing spaces in double quotes.

## World commands

```text
world list
world add <id> <name> <host> <port> [plain|tls]
world edit <id> name=<name> host=<host> port=<port> security=<plain|tls>
world edit <id> login=<manual|template|prompts>
world edit <id> template="connect {name} {password}"
world edit <id> username-prompt=<text> password-prompt=<text>
world delete <id>
```

World identifiers use letters, numbers, dots, underscores, and hyphens. Ports
must be between 1 and 65535. TLS connections use certificate and hostname
verification.

## Character commands

```text
character list <world-id>
character add <world-id> <id> <name> <username> [auto=true] [credential=<key>]
character edit <world-id> <id> name=<name> username=<username> auto=<on|off>
character edit <world-id> <id> credential=<key>
character password <world-id> <id> <password>
character delete <world-id> <id>
```

The password form masks its input. Saving stores the password as plaintext in
`credentials.json`. Anyone with access to that file or its backups can read it.
Enable automatic login with `auto=true` and select `login=prompts` or
`login=template` for the world. The default template is
`connect {name} {password}`. Plain TCP sends credentials without encryption.

## Settings

Each settings form accepts a target of `*` for defaults, a world ID or
`world/character`. A character inherits its world settings and each new world
inherits global defaults. Changes take effect on the next connection. The first
override copies the inherited group of logging or history settings. Use
`inherit` to return that group to its parent.

```text
settings show ares/hero
settings logging * enabled=off
settings logging ares enabled=on timestamps=on commands=off ansi=off
settings logging ares/hero directory="My logs" filename="{world}-{character}" rotation=daily
settings logging ares/hero inherit
settings history ares limit=500 persist=on
settings history ares/hero persist=off
```

Logging and persistent history start disabled. The `connection` rotation
creates a fresh log on each connection. The `daily` rotation appends to a
dated file and rolls over at midnight UTC. Without a custom directory the
client uses its own logs folder. Persistent history saves on session close.
