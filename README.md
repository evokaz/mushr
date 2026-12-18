# mushr

A Rust terminal client for MUSH, MUD and MUX worlds. Each connection has its own command editor, history, scrollback and pane layout. The client continues reading other worlds while you browse menus or scroll back.

## Start playing

Install a current stable Rust toolchain. Linux builds also need pkg-config and OpenSSL development headers. Run `cargo run --locked` in a UTF-8 terminal with VT support, or build an optimized binary with `cargo build --release --locked`.

The menu opens with **Worlds** selected. Press Right, then choose **Quick connect** and enter a host and port. Enter `tls` in Security for certificate-verified TLS. Leaving Security blank uses plain TCP and sends traffic and passwords unencrypted. On the command line, use `tls://host:port` or `host:port`.

1. Press **F3** and select **Add world**. Fill in the name (`My World`), host (`example.org`), port (`4201`) and security (`tls`). You can also set the login mode, connection template, and username and password prompts here. Leave them blank to use manual login and the default settings. Use Left and Right to cycle choices, including saved worlds and characters. Use Tab or Up and Down to move between fields, then press Enter on **Confirm** or click it. Replace the example host and port with your server's details.
2. Open F3 again and choose the saved world. For automatic login, follow the [profile guide](docs/profiles.md). Saved passwords are plaintext in a separate private file. Anyone who can read the file or a backup can read the passwords.
3. Press **F2** for the menu. Use Up and Down to choose a category, then Right or Tab to browse its actions. Press Enter to select, Left to return to categories, and Escape to go back. Menu fields accept spaces without quotes. A question mark marks optional fields.
4. To keep pages separate, open **Automation → Add trigger** and enter `pages`, `literal`, `pages you:` and `move:Pages bell` in the four fields. The next matching line opens a pane. Use `/pane dock Pages left` to move it beside the main output, or replace `left` with `right`, `above` or `below`. Use **F6** to focus it, **F5** for live output alongside history and **Ctrl+End** to return to the newest messages.
5. Press **F4** and type to filter command history. Enter restores a command for editing. With bracketed paste, line breaks become spaces and you can review the result before sending.

Press **Escape** twice quickly to clear the current input line.

Press **F11** before entering a secret manually if the server doesn't request hidden input. Hidden commands bypass aliases, command history and outgoing transcripts. Use **F10** or **Ctrl+C** to quit with confirmation.

## Slash commands

Type **`/commands`** at startup or in the input line to search menu actions. Try `/commands pane`, select a row with the arrows and press Enter to insert it for editing. You can also type commands directly, such as `/connect home`, `/pane split v Pages` or `/theme green`.

Press **Tab** to complete a partial command. For example, type `/pane spl` and press Tab to get `/pane split`, then add `v Pages` and press Enter. Tab also completes saved world and character names for `/connect` and existing pane names for commands such as `/pane hide`.

In normal input, a leading slash reserves the line for mushr. Type `//who` to send `/who` to the world. See [slash commands and history](docs/controls.md#slash-commands) for examples and hidden-input behavior.

## Reference

- [Worlds, characters, transcripts and persistent history](docs/profiles.md)
- [Panes, triggers, aliases and rule inheritance](docs/panes.md)
- [Keyboard shortcuts and mouse controls](docs/controls.md)

Telnet negotiation includes NAWS, TTYPE, ECHO, SGA, GA and EOR handling. GMCP provides room and vitals information on compatible worlds. MCCP2 decompresses incoming traffic. In **Settings → Connection protocols**, choose a world name or `*` followed by GMCP and MCCP2 preferences, for example `home on off`. Changes apply to new connections.

Configuration lives in `~/Library/Application Support/mushr` on macOS, `$XDG_CONFIG_HOME/mushr` (default `~/.config/mushr`) on Linux and `%APPDATA%\mushr` on Windows. Close the client before editing JSON by hand. Keep credentials, logs and history private.

## Development

Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked -- --include-ignored`. The last command includes tests that listen on loopback. On Unix, build with `cargo build --locked` and run `python3 tests/terminal_smoke.py` and `python3 tests/sessions.py` to exercise the terminal against local mock worlds.

The application implements its own terminal interface, layout engine, Telnet state machine and automation. Platform bindings use libc and windows-sys. Unicode segmentation and width handle editing and display. The regex crate matches triggers, miniz_oxide handles zlib, and native-tls handles certificate verification. Serde derives and serde_json provide typed configuration and JSON support. The lockfile pins the dependency graph.

Released under [GPL-3.0-or-later](LICENSE). See [Contributing](CONTRIBUTING.md).
