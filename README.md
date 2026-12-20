# mushr

A Rust terminal client for MUSH, MUD and MUX worlds. Each connection has its own command editor, history, scrollback and pane layout. The client continues reading other worlds while you browse menus or scroll back.

## Install from source

Install the current stable [Rust toolchain](https://rustup.rs/) (including Cargo) and the build tools for your platform.

- **Linux** requires a C compiler and linker, `pkg-config` and OpenSSL development headers. Choose the command for your distribution.

  **Debian / Ubuntu**

  ```sh
  sudo apt install build-essential pkg-config libssl-dev
  ```

  **Fedora / RHEL**

  ```sh
  sudo dnf install gcc pkgconf-pkg-config openssl-devel
  ```

  **Arch Linux / Manjaro**

  ```sh
  sudo pacman -S --needed base-devel openssl
  ```

  **openSUSE**

  ```sh
  sudo zypper install gcc pkg-config libopenssl-devel
  ```

  **Alpine Linux (run as root)**

  ```sh
  apk add build-base pkgconf openssl-dev
  ```

- **macOS** requires the Xcode Command Line Tools. Run `xcode-select --install` if needed.
- **Windows** with the default MSVC toolchain requires Visual Studio Build Tools with the **Desktop development with C++** workload and a Windows SDK.

From the directory containing `Cargo.toml`, run

```sh
cargo install --path .
```

## Start playing

Run `mushr` in a UTF-8 terminal with VT support.

On your first launch, the menu opens with **Worlds** selected. Press Right, then choose **Quick connect** and enter a host and port. Enter `tls` in Security for certificate-verified TLS. Leaving Security blank uses plain TCP and sends traffic and passwords unencrypted. On the command line, use `tls://host:port` or `host:port`.

Run `mushr Home` to connect to a saved world or `mushr Home.Hero` to connect as a saved character. Use names or IDs and quote spaces, as in `mushr "My World.Hero"`. Mushr restores your tabs, then focuses and connects the requested tab, opening it if needed. Other tabs follow their usual startup settings.

When you quit and start mushr again without an address, it [reopens your tabs](docs/profiles.md#reopening-worlds) and returns to the last active world. Tabs reopen **offline by default**. Type `/reconnect` to connect the active tab, or enable **Connect at Startup** on a saved world or character to open it automatically, even if its tab was closed.

## Save a world

1. Press **F3** and select **Add world**. Give the world a name, then enter your server’s host, port and security mode. For manual login, leave the login options blank.
2. Use Tab or Up and Down to move between fields. Left and Right cycle through choices. A question mark marks an optional field. Press Enter on **Confirm** or click it.
3. Open **F3** again and choose the saved world. For automatic login, follow the [profile guide](docs/profiles.md). Saved passwords are plaintext in a separate private file. Anyone who can read the file or a backup can read the passwords.

To save a transcript from the first connection, choose **F3 → Add character**, select the world and set **Log transcripts** to **on**. New characters inherit the world’s [logging settings](docs/profiles.md#logging) by default.

## Set up automation

Open **F2 → Automation** and choose **Add trigger**, **Add alias** or
**Add macro**. Select a saved world, a character or Global in the scope tree
before entering the rule. The current scope is highlighted when available.
The same tree opens for each List action. You can work on another scope
without switching connections. See [automation and rule inheritance](docs/panes.md).
In **List triggers**, **List aliases** or **List macros**, press **c** to copy
or **m** to move a rule to another world, character or Global using the tree.

## While connected

- **F4** searches commands you’ve sent to this world. With enough space, the list opens in the lower half of the main pane so you can still see incoming messages. Type to filter, use Up and Down to select a command, then press Enter to edit it or F4 again to dismiss the list.
- Drag across output or press **Ctrl+G** to navigate with the arrow keys. Press **v** to start highlighting and keep moving to extend the selection. Press **y** to copy or **Esc** to cancel.
- **F5** splits the focused pane so you can read older output while new messages arrive. Press F5 again to close the split. **Ctrl+End** returns to the newest messages.
- **F2** opens the menu. Use Up and Down to choose a category, Right or Tab to browse its actions and Enter to select. Left returns to categories and Escape goes back.

To collect pages in a separate pane, open **F2 → Automation → Add trigger**. Enter `pages` for Name, `literal` for Type, `pages you:` for Pattern and press **Enter** on Actions. Choose **Move to pane**, type `Pages`, then press **Enter**. Add **Bell**, select **Done**, then Tab to **Confirm** and press **Enter**. The next matching line opens the Pages pane. Type `/pane dock Pages left` to move it beside the main output and press **F6** to cycle between panes.

Input and main output each wrap at 80 columns by default when space allows. Set their limits independently with `/input width 100` and `/output width 120`. Single-row input scrolls horizontally. With bracketed paste, line breaks become spaces and you can review the result before sending.

Press **Escape** twice quickly to clear the current input line.

Press **F11** before entering a secret manually if the server doesn't request hidden input. Hidden commands bypass aliases, command history and outgoing transcripts. Use **F10** or **Ctrl+C** to quit with confirmation.

## Slash commands

Type **`/commands`** at startup or in the input line to search menu actions. Try `/commands pane`, select a row with the arrows and press Enter to insert it for editing. You can also type commands directly, such as `/connect home`, `/pane split v Pages` or `/theme green`.

Press **Tab** to complete a partial command. For example, type `/pane spl` and press Tab to get `/pane split`, then add `v Pages` and press Enter. Tab also completes saved world and character names for `/connect` and existing pane names for commands such as `/pane hide`.

In normal input, a leading slash reserves the line for mushr. Type `//who` to send `/who` to the world. See [slash commands and history](docs/controls.md#slash-commands) for examples and hidden-input behavior.

## Reference

- [Worlds, characters, transcripts and persistent history](docs/profiles.md)
- [Panes, triggers, aliases, macros and rule inheritance](docs/panes.md)
- [Keyboard shortcuts and mouse controls](docs/controls.md)

Mushr sends and expects UTF-8. It negotiates UTF-8 with servers that support Telnet CHARSET. If accented characters look garbled, check the world’s character encoding setting for your connection.

Telnet negotiation includes NAWS, TTYPE, ECHO, SGA, GA and EOR handling. GMCP provides room and vitals information on compatible worlds. MCCP2 decompresses incoming traffic. Configure GMCP and MCCP2 in **Worlds → Add world** or in the selected world’s edit form. Changes apply to new connections. The `/protocols` command also remains available.

Configuration lives in `~/Library/Application Support/mushr` on macOS, `$XDG_CONFIG_HOME/mushr` (default `~/.config/mushr`) on Linux and `%APPDATA%\mushr` on Windows. Close the client before editing JSON by hand. Keep credentials, logs and history private.

Use **F2 → Settings → Advanced** to [back up, import or reset your configuration](docs/controls.md#backups-and-factory-reset). Backups contain saved passwords in plaintext.

## Development

Run locally with `cargo run --locked` or build an optimized binary with `cargo build --release --locked`.

Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked -- --include-ignored`. The last command includes tests that listen on loopback. On Unix, build with `cargo build --locked` and run `python3 tests/terminal_smoke.py`, `python3 tests/sessions.py` and `python3 tests/open_sessions.py` to exercise the terminal against local mock worlds.

The application implements its own terminal interface, layout engine, Telnet state machine and automation. Platform bindings use libc and windows-sys. Unicode segmentation and width handle editing and display. The regex crate matches triggers, miniz_oxide handles zlib, and native-tls handles certificate verification. Serde derives and serde_json provide typed configuration and JSON support. The lockfile pins the dependency graph.

Released under [GPL-3.0-or-later](LICENSE). See [Contributing](CONTRIBUTING.md).
