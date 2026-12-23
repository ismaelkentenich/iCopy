# iCopy developer guide

## Architecture

The `icopia` Rust crate provides three binaries: the CLI, tray/menu bar app, and sign-in window. Rust owns scheduling, downloads, verification, the SQLite registry, deletion planning, and UI state. The Python bridge in `puente/` uses a pinned `pyicloud_ipd` version for Apple authentication and library operations. Rust and the bridge exchange JSON lines through standard input and output. Original file bytes download directly over HTTPS from iCloud URLs.

The main flow is: list assets, select parts, download to `.part`, verify, atomically place the final file, and record the result. Expiring download URLs are renewed in batches. Registry state allows later rounds to resume. Deletion has a separate plan and progress tracker and requires local re-verification plus explicit user confirmation.

| Area | Main files |
| --- | --- |
| CLI and configuration | `icopia/src/main.rs`, `config.rs`, `platform.rs` |
| Copy engine | `engine.rs`, `source.rs`, `download.rs`, `verify.rs`, `layout.rs` |
| Persistence | `registry.rs` and `registry/`, `audit.rs`, `logger.rs` |
| Second copy and recovery | `mirror.rs`, `catalog.rs`, `recover.rs` |
| iCloud release | `criteria.rs`, `release.rs`, `release_progress.rs` |
| UI | `icopia/src/tray/`, `icopia/src/bin/icopia-bandeja/`, `icopia/src/bin/icopia-login/` |
| Window drawing | `icopia/src/tray/panel_gdi.rs` (shell) and `panel_gdi/` (one module per tab, plus `canvas.rs` and `widgets.rs`) |
| Bridge and updates | `bridge.rs`, `puente/icloud_bridge.py`, `updater.rs` |

To change a tab, open its module in `panel_gdi/`: it holds the tab's state, positions, clicks (`*_hit`), and drawing. New clickable elements go in `Hit` (`panel_gdi.rs`), are handled in `panel_window/actions.rs`, and are added to the test `every_action_is_reachable_by_mouse`. The drawing of Settings is in `panel_gdi/settings/paint.rs`.

## Build

On Windows, install Rust with the MSVC toolchain and Python 3.11. Set up the bridge environment:

```powershell
py -3.11 -m venv puente\.venv
puente\.venv\Scripts\pip install -r puente\requirements.txt
cargo build --manifest-path icopia\Cargo.toml
```

The installer scripts package the bridge and Rust binaries. `empaquetar.ps1` creates a Windows installer with Inno Setup 6; `empaquetar-mac.sh` creates a Mac app and distribution artifacts. `instalar.ps1` replaces a local installation, so use it only when that is intended. Development builds can use a temporary `ICOPIA_DIR` to isolate configuration from a real installation.

## Source conventions

Code, comments, documentation, and commit messages use English. UI text belongs in `icopia/src/i18n.rs` in Spanish, English, and Portuguese; a missing translation does not compile. Registry relative paths use backslashes on every platform; convert with `layout::on_disk` before filesystem access. Never build a disk path by joining the destination directly with a registry relative path.

Protect the backup's safety properties: verify before marking a part good; re-verify before iCloud removal; keep at least 30 days; exclude the Shared Library; require explicit confirmation; never delete local photos. Changes to deletion, criteria, verification, or bridge deletion require focused tests. Tests use a fake bridge and local HTTP server, with no Apple account.

## Verification and previews

```powershell
cargo test --manifest-path icopia\Cargo.toml
cargo clippy --manifest-path icopia\Cargo.toml --all-targets -- -D warnings
puente\.venv\Scripts\python -m pytest puente\tests
cargo run --manifest-path icopia\Cargo.toml --example panel_demo -- panel.png 1.5
cargo run --manifest-path icopia\Cargo.toml --example wizard_demo -- wizard.png 1.5 dark years en
cargo run --manifest-path icopia\Cargo.toml --example window_demo -- out_dir 1 dark en
```

`tests/interface.rs` (Windows only, part of `cargo test`) opens the real program with dummy data and uses it through UI Automation and the keyboard: windows appear on the desktop for a few seconds. It catches what unit tests cannot, such as requests lost between the window and Windows. To check a new control there, find it by its accessible name.

Inspect example argument handling if a preview command changes. Do not use a real Apple account for development verification. Never commit configuration, sessions, registry databases, logs, deletion CSV files, photos, credentials, or signing keys.

## Releases

The version is in `icopia/Cargo.toml`; document it in `CHANGELOG.md`. CI runs on pushes. A version tag triggers signed packaging and publication. Publishing a tag affects users and requires the owner's confirmation. See [AGENTS.md](../AGENTS.md) for the complete release and platform rules.
