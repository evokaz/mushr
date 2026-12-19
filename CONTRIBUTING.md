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

## Publishing a release

Update the package version in Cargo.toml and Cargo.lock and commit both files.
Push a tag matching that commit's version (for example, `v0.2.3` for `0.2.3`).
Only stable `vMAJOR.MINOR.PATCH` versions are supported. After CI passes,
GitHub Actions publishes a release with generated notes, SHA256SUMS and
eight downloads. Each architecture gets Linux DEB, RPM and AppImage files
and a standalone Windows EXE. Choose `x86_64` for Intel/AMD or `aarch64` for ARM64.

Linux builds target Ubuntu 22.04 (glibc 2.35). The AppImage bundles OpenSSL.
Make it executable with `chmod +x` and launch it from a terminal.
