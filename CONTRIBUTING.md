# Contributing

Issues and contributions are welcome. Explain the behavior being changed and include tests for protocol, persistence, or other behavior that can be tested independently. Contributions are licensed under GPL-3.0-or-later.

## Local checks

Use stable Rust with rustfmt and Clippy. From the repository root, run the same Rust checks as [CI](.github/workflows/ci.yml).

```sh
cargo fmt --check
cargo test --locked
cargo test --locked -- --ignored
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
cargo build --release --locked
```

The ignored tests need permission to listen on loopback. To run both test groups together, use `cargo test --locked -- --include-ignored`.

On Unix, run the terminal tests after the debug build. CI runs the first three scripts. The last two cover the F2 menu and automation rules.

```sh
python3 tests/terminal_smoke.py
python3 tests/sessions.py
python3 tests/open_sessions.py
python3 tests/menu_dashboard.py
python3 tests/automation_sessions.py
```

When changing user-facing behavior, update the relevant [controls](docs/controls.md), [profiles](docs/profiles.md) or [panes and automation](docs/panes.md) guide. Check the [quick start](README.md#start-playing) if a default or menu path changes.
