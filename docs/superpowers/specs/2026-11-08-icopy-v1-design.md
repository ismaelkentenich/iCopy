# iCopy 1.0 — macOS, cloud, installers, versioning, and updates

Date: 2026-11-08. Part of the original design (`2026-11-07-icopia-design.md`); only new additions here.

## Requests

1. macOS compatibility.
2. Real Google Drive / OneDrive integration: sign in and choose the destination folder.
3. "Sometimes it asks to sign in again when I had already done so."
4. `.exe` installer for Windows and installable app for Mac.
5. Proper versioning and automatic updates when a new version is published.
6. Other improvements.

## Decisions made

| Topic | Decision |
| --- | --- |
| Cloud | **Local copy + cloud mirror.** Local remains the primary copy; the cloud is a second verified copy. |
| Provider | **Google Drive first** (see "App registration"). OneDrive later, on the same interface. |
| Interface | **Webview on both platforms** (wry: WebView2 on Windows, WKWebView on Mac). Replaces GDI drawing. |
| Signing | Mac: **Developer ID signing + notarization** (the owner has an Apple Developer account). Windows: unsigned for now. |

## 3. Lost session (DONE)

Confirmed causes in `puente.log` and in the `pyicloud_ipd` code:

- **Transient 421.** Right after login, Apple sometimes responds with `Authentication required (421)` to the first Photos query. The bridge treated it as an expired session and the tray opened the login window. Now `sesion`, `listar`, and `refrescar` renew the session with the saved token (`authenticate()`, without password) and retry **once**, only if they haven't emitted anything yet. A rejected validation on connect is retried after 3 s before treating it as expired.
- **Partial writes.** `pyicloud_ipd` rewrites `.session` and cookies on every request by truncating them first; killing the bridge (pause, cancel, opening login, shutdown, power loss) at that exact moment left the session empty. Now it writes to a temporary file and replaces it with `os.replace`.

Minor pending item: a lock on `sesion\` so the CLI and the tray app do not use the session at the same time.

## 5. Versioning and updates

- **SemVer** with a single source of truth: `version` in `icopia/Cargo.toml`. The bridge receives the same version when packaged and returns it in a `version` command; the tray warns if they do not match.
- Visible in: tray menu (`iCopy 0.2.0`), `icopia --version`, `.exe` properties (`VERSIONINFO` generated in `build.rs`), and `Info.plist` on Mac.
- `CHANGELOG.md` (*Keep a Changelog* format, in Spanish). Tags `vX.Y.Z`.
- Version roadmap: **v0.2.0** = session fix + Windows installer + updates; **v0.3.0** = webview interface; **v0.4.0** = macOS; **v0.5.0** = Google Drive; **v1.0.0** once everything has been stable for a while.
- **CI (GitHub Actions)**: on every push, `cargo test`, `clippy -D warnings`, and `pytest` on Windows and macOS. When pushing a `v*` tag, the publish workflow builds, packages, signs, and creates the *GitHub Release* with the CHANGELOG notes.

### Automatic updates

- The tray queries `api.github.com/repos/Z1Code/iCopy/releases/latest` on startup and every 24 h (excluding pre-releases). If a newer version exists, it downloads it in the background.
- Every artifact carries its own **ed25519 signature** (`.sig`); the public key is compiled into the app and the private key lives only in a GitHub secret. Nothing is installed without a valid signature.
- **Never updates while freeing space** or in the middle of a batch; if a copy is running, it waits for the current file to finish and pauses (resumes automatically after updating).
- Default behavior: notification "iCopy 0.3.0 is ready — Restart to update" and a menu option "Update automatically" (installs automatically at the next idle moment).
- Windows: runs the new installer in silent mode, which closes the app, replaces it, and relaunches it. Mac: unpacks the new `.app`, verifies `codesign --verify`, replaces the bundle, and relaunches.

## 4. Installers

- **Windows**: Inno Setup → `iCopy-Setup-X.Y.Z.exe`. Per-user installation in `%LOCALAPPDATA%\Programs\iCopy` (no admin required, which is why updates are silent), Start Menu shortcut, start with Windows, uninstaller that closes the app and keeps photos, config, and session (with an optional checkbox to delete config and session). Migrates the current installation from `Programs\icopia`. Unsigned: SmartScreen will warn; the README explains this.
- **macOS**: `iCopy.app` (menu bar agent, `LSUIElement`) inside `iCopy-X.Y.Z-arm64.dmg` and `-x64.dmg`, signed with *Developer ID Application*, *hardened runtime*, and notarized. The PyInstaller bridge goes inside `Contents/MacOS/` and is signed as well. For CI: export the certificate to `.p12` and an App Store Connect key as GitHub secrets (can be signed on the M4 Mac in the meantime).

## 1. macOS

The core (engine, downloads, verification, registry, free-space, bridge) is already portable. What needs to be isolated with `#[cfg]` or a `plataforma/` module:

| Today (Windows) | Mac |
| --- | --- |
| `disco.rs` GetDiskFreeSpaceExW | `fs2`/`statvfs` |
| `energia.rs` SetThreadExecutionState | IOPM assertion (`PreventUserIdleSystemSleep`) |
| `autoarranque.rs` HKCU\Run | LaunchAgent in `~/Library/LaunchAgents` |
| `avisos.rs` WinRT toast | `UNUserNotificationCenter` (signed app) |
| mutex `CreateMutexW` | file lock in the app directory |
| `puente-icloud.exe` | `puente-icloud` in the bundle |
| `%APPDATA%\icopia` | `~/Library/Application Support/iCopy` (via `dirs`) |

The tray uses `tray-icon` + `tao`, which already work on Mac. In the menu bar there is no *hover*: the panel opens on click.

### Webview interface

- `panel.rs` and `asistente.rs` (view models) are kept; `*_gdi.rs`, `*_ventana.rs`, `hover.rs`, and `native-windows-gui` are removed. Login, panel, and wizard move to embedded HTML/CSS/JS (`include_str!`), with no frameworks or network access, following system light/dark mode.
- Rust → page: state serialized as JSON (`window.icopy.actualizar(estado)`). Page → Rust: commands via IPC (`pausar`, `liberar`, `confirmar`, …), validated in Rust. Deletion confirmation (checkbox + hold 2 s) is timed **in Rust**, not in the page.
- Example images (`panel_demo`, `asistente_demo`) continue to be generated, now with webview captures, to review the UI without real data.
- Requires WebView2 (built into Windows 11; the installer installs it if missing on Windows 10).

## 2. Google Drive (mirror)

### App registration (why it cannot be avoided completely)

Any real integration with Google's or Microsoft's API requires **the app publisher** to register an OAuth client once. **Users never register**: they just click "Sign in with Google". Google is the option with the least friction:

- Registration is automated from here with `gcloud`.
- With the `drive.file` scope (the app only sees what it creates or what the user selects), the paid security audit is not required; brand verification is enough, which is free. Until that is done, Google shows "unverified app" and limits to 100 users.
- Microsoft requires an Azure/Entra tenant to register the app; left for later.

### How it works

- Login: OAuth for desktop apps with *loopback* + PKCE in the browser. The *refresh token* goes to the system keychain (Credential Manager / Keychain, `keyring` crate), never to `config.json`.
- Choose folder: local page with **Google Picker** (with `drive.file`, the chosen folder becomes accessible), or "Create iCopy folder". Inside, `YYYY/YYYY-MM/` is replicated.
- Upload: resumable Drive sessions in 8 MB chunks, with resumption after interruptions. Only parts already `verificado` locally are uploaded.
- Verification: the `sha256Checksum` returned by Drive is compared with the local SHA-256; if it does not match, it is deleted on Drive and re-uploaded.
- Registry: new table `nube(parte, proveedor, id_remoto, sha256, estado, intentos)` with migration.
- Free up space: when mirror is active, the criteria also require "verified in the cloud" (option enabled by default). Change in `criterio.rs` **with tests**, and existing guarantees are not weakened.
- Full quota, revoked token, or deleted folder: the mirror pauses and notifies; local copying continues.

## 6. Other proposed improvements

1. **Export diagnostics** (menu): zip with logs and state, without the Apple ID or tokens, so anyone reporting a bug can attach it.
2. **Rotate `puente.log`** (currently grows without limit).
3. **Settings window** (destination, concurrency, interval, language, cloud, updates) instead of editing `config.json`.
4. **Periodic re-verification** (monthly) against silent disk corruption.
5. **Albums and favorites**: save iCloud albums and favorites as metadata or link folders, so organization is not lost.
6. Lock on the session folder between the CLI and the tray app.

## Work order

1. v0.2.0 (released): session fix + versioning + CI + Windows installer + updates.
2. v0.3.0: **macOS beta** (platform, menu bar, webview login, bundle, signing, notarization, dmg, updater) + updater hardening. Moved ahead of the full webview interface: see the decision in `docs/superpowers/plans/2026-11-08-v0.3.0-macos.md`.
3. v0.4.0: full webview interface (panel and wizard) on both systems; "Free up space" on macOS.
4. v0.5.0: Google Drive.
5. Section 6 improvements in between, based on priority.
