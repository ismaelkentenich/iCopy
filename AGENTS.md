# AGENTS.md — instructions for AI agents

Guide for coding agents (Claude Code, Codex, Copilot, Cursor…) working in this repo.
Code, comments, UI strings, and commit messages are in **English** (or Spanish/English in `i18n.rs` where both languages are required).

## What this is

iCopy (crate and binaries `icopia`): Windows tray app (and macOS menu bar app in beta) that copies
all originals from iCloud Photos to a local folder, verifies them, and—only with explicit confirmation—frees
up space in iCloud.
Full design doc: `docs/superpowers/specs/2026-11-07-icopia-design.md`. Overview: `README.md`.

## Structure

```
icopia/                 Rust crate (lib + 3 binaries)
  src/main.rs           CLI `icopia` (destino, login, diagnostico, copiar, estado, verificar, liberar, restaurar)
  src/bin/icopia-bandeja/    app: main.rs picks windows.rs (tray: menu, panel, notifications) or macos.rs
                             (menu bar: status in menu, no panel or "free up space" yet)
  src/bin/icopia-login/      sign-in: windows.rs (native controls) or macos.rs (webview with
                             recursos/web/login.html; Rust injects strings from i18n.rs)
  src/plataforma.rs          executable names, opening folders, single-instance lock (per OS)
  src/motor.rs          rounds: list, download, verify, renew expired links
  src/descarga.rs       HTTP (reqwest), .part, Range resume
  src/verificar.rs      size + container structure + SHA-256
  src/registro.rs       SQLite (WAL) at <dest>\.icopia\registro.db
  src/liberar.rs        deletion plan, batched deletion (rate-limiting/backoff for Apple), restore
  src/criterio.rs       what gets freed: keep N days (min 30) or capture years
  src/progreso_liberar.rs  deletion progress in registry (meta `liberar_progreso`) for the tray
  src/i18n.rs           Spanish and English strings (all keys in both languages)
  src/puente.rs         Python bridge client (JSON lines, stdin/stdout)
  src/actualizar.rs     updates: pick version on GitHub Releases, ed25519 signature, download, apply
  src/bandeja/hilo_actualizar.rs  thread that checks/downloads; checks if a deletion is active
  src/bandeja/          state, panel (view + GDI drawing), free-up wizard (model, drawing,
                        window; work runs in hilo_liberar on the engine thread), icon, notifications
  examples/             panel_demo, window_demo, panel_social, asistente_demo, generar_icono (renders without real data)
  tests/                integration tests with fake iCloud (tests/datos/puente_falso.py + local HTTP)
puente/                 Python bridge on top of pyicloud_ipd (icloudpd, pinned version)
  icloud_bridge.py, tests/test_bridge.py, build.ps1 (PyInstaller → dist/puente-icloud.exe)
docs/social/            README images and their generator (generar.py)
instalar.ps1            builds and installs to %LOCALAPPDATA%\Programs\icopia (development)
empaquetar.ps1          generates dist\iCopy-Setup-X.Y.Z.exe with instalador\icopy.iss (Inno Setup 6)
empaquetar-mac.sh       generates dist/iCopy.app, iCopy-X.Y.Z-macos-arm64.zip (updater) and .dmg;
                        --firmar (Developer ID from a .p12) and --notarizar (App Store Connect API)
puente/build-mac.sh     bridge with PyInstaller, signed with hardened runtime and smoke test
instalador/macos/       Info.plist (template) and bridge entitlements
instalador/             Inno Setup script (per-user, no admin)
.github/workflows/      ci.yml (clippy + tests on every push) and publicar.yml (tag vX.Y.Z → signed release)
CHANGELOG.md            changes per version (Keep a Changelog, SemVer)
```

## Commands

```powershell
# Set up the bridge (once)
py -3.11 -m venv puente\.venv
puente\.venv\Scripts\pip install -r puente\requirements.txt

cargo build --manifest-path icopia\Cargo.toml
cargo test  --manifest-path icopia\Cargo.toml
cargo clippy --manifest-path icopia\Cargo.toml --all-targets
puente\.venv\Scripts\python -m pytest puente\tests
cargo run --manifest-path icopia\Cargo.toml --example panel_demo -- panel.png 1.5   # preview panel without tray
```

- Tests do not need an Apple account: they use a mock bridge and a local HTTP server.
- To test the tray without touching the real installation, set `ICOPIA_DIR` to a temporary folder
  (replaces `%APPDATA%\icopia`) and use a fake bridge.
- **Do not run `instalar.ps1`** unless the user asks: it kills installed processes and replaces them.

## Security rules (mandatory)

1. **Never commit to the repo** Apple IDs, emails, passwords, 2FA codes, cookies or session files,
   `config.json`, `registro.db` (nor `*.db-wal`/`*.db-shm`), logs, `borrados.csv`, or anyone's photos.
   In tests, use dummy data (`yo@ejemplo.com`).
2. **Never run `icopia liberar`/`icopia restaurar`** or "Free up iCloud space…" (nor the bridge's
   `borrar`/`restaurar` commands) against a real account without explicit human confirmation at that
   moment. It deletes photos from iCloud.
3. Do not touch the user's real configuration, session, or destination folder unless asked.
4. Do not weaken safety guarantees: verification before marking good, re-verification before deleting,
   explicit confirmation (`BORRAR` or checkbox + hold), keep at least 30 days, never touch Shared Library,
   never delete from the PC. Any change to `liberar.rs`, `criterio.rs`, `verificar.rs`, or bridge deletion
   requires tests.
5. New UI strings: in `i18n.rs`, in both Spanish **and** English (enforced by tests). To preview the
   wizard without the tray: `cargo run --example asistente_demo -- salida.png 1.5 oscuro anios en`.

## Where the user's Apple ID goes

**It never goes in the repo or any code file.** It is entered at runtime:

- in the sign-in window (`icopia-login.exe`, or menu *Sign in to iCloud…*), or
- via `icopia login` in the terminal.

It is saved in `%APPDATA%\icopia\config.json` (`apple_id` field, alongside `destino`, `mantener_dias`,
`concurrencia`, `intervalo_horas`). The iCloud session (cookies) is stored in `%APPDATA%\icopia\sesion\`.
The password is **never** saved.

If you are installing or setting up iCopy for someone: **ask for their Apple ID** and let them **enter
the password and the 6-digit code** shown on their iPhone themselves. Do not ask for or handle the
password or code, and never put them in scripts, environment variables, or terminal history.
If their account has Advanced Data Protection enabled, they must enable "Access iCloud Data on the Web"
on their iPhone.

## Releasing a version

The version lives **only** in `icopia/Cargo.toml`. To release `X.Y.Z`:

1. Bump `version` in `icopia/Cargo.toml`; move items from *Unreleased* into a `## [X.Y.Z] - date`
   section in `CHANGELOG.md` (the release workflow fails if it doesn't exist).
2. `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `pytest puente\tests` passing.
3. Commit, tag `vX.Y.Z` (with `-` in the name, e.g. `v0.3.0-rc.1`, it is published as a *pre-release* and
   existing installations will **not** receive it), and `git push origin vX.Y.Z`. Publishing is public and
   irreversible for anyone who already updated: **ask the user for confirmation** before pushing the tag.
4. `publicar.yml` runs tests, packages, signs (secret `ICOPY_CLAVE_FIRMA`), and creates the release with
   the `.exe` and its `.sig` / `.sig2`. Installations self-update by reading `releases/latest`.

**The private signing key** (`%USERPROFILE%\.icopy\clave-firma-actualizaciones.txt`, and the GitHub secret)
**never** goes into the repo, logs, persistent environment variables, or command output. The public key
is in `icopia/recursos/clave_actualizaciones.pub`; if it changes, existing installations stop accepting
updates. Builds from `target\` do not self-update (`ICOPIA_URL_ACTUALIZACIONES` points to a test server).

CI uses current Rust *stable*, which may be newer than local: if `clippy` fails on a new lint, fix it
(you can also check with `cargo +<version> clippy`). Integration tests see the real system language:
do not assert UI text in only one language.

## macOS

- Development happens on Windows and is built/tested on the Mac mini over SSH (`~/Projects/iCopy`,
  working branch with `git pull`). In SSH commands: `export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"`.
  Clippy on the Mac (recent Rust stable) is stricter: also test `cargo +1.98.0 clippy` on Windows.
- Relative paths are **always stored with `\`** in the registry; to touch disk, use
  `layout::en_disco(destino, rel)`. Never `destino.join(rel)`.
- Testing GUI apps over SSH: `.app` → `open -n --env VAR=… path/iCopy.app`; standalone binary → a
  temporary LaunchAgent in `/tmp` with `EnvironmentVariables`, `launchctl bootstrap gui/$(id -u) <plist>`,
  and `launchctl bootout` when done. Always use a test `ICOPIA_DIR` and the mock bridge.
- Signing: Apple Team ID **YYNWA2QYGF**. The Developer ID certificate, its key, the `.p12`, and the
  `.p8` notarization key are on the Mac in `~/icopia-firma/` (do not copy them anywhere else). To sign
  locally: `ICOPY_MAC_P12=… ICOPY_MAC_P12_PASS=… ./empaquetar-mac.sh --firmar`.
  **Never** edit the user's keychain search list manually (`security list-keychains -s`); the script
  restores it automatically.
- Updates on Mac: `actualizar::macos` replaces the bundle after verifying the v2 signature, Apple's
  signature, and the Team ID; it leaves the previous version in `.iCopy-vieja.app` (deleted on startup)
  and relaunches.

## Branches and tags

No branch may share a name with a tag (`vX.Y.Z`): Git wouldn't know which ref to push.

## Commits

- Short, imperative or descriptive commit messages (see `git log`).
- Use **your own git identity**. If you don't want to expose your email, use GitHub's *noreply*
  (`<id>+<user>@users.noreply.github.com`). Never commit with someone else's identity.
- Before each commit, review the diff for personal data (emails, paths with usernames, Apple IDs).
