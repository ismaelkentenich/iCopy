<p align="center">
  <img src="docs/social/icopy-social.png" alt="iCopy: your iCloud photos, on your PC" width="100%">
</p>

# iCopy

Documentation: [User guide](docs/USER_GUIDE.md) · [Developer guide](docs/DEVELOPER_GUIDE.md) · [Changelog](CHANGELOG.md).

[![CI](https://github.com/Z1Code/iCopy/actions/workflows/ci.yml/badge.svg)](https://github.com/Z1Code/iCopy/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/Z1Code/iCopy)](https://github.com/Z1Code/iCopy/releases/latest)

**iCloud Photos backup for Windows and Mac: complete, verified, and uninterrupted.**

iCopy (internally `icopia`) is a Windows system tray app and macOS menu bar app (beta) that downloads
**all original files** from your iCloud Photos library to a folder on your PC or external drive,
verifies every file before marking it good, and automatically resumes where it left off after any
interruption. Once everything is safe—and only if you explicitly confirm—it can free up space in iCloud.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/social/panel-oscuro.png">
    <img src="docs/social/panel-claro.png" alt="iCopy on Windows: backup in progress, saved files, second copy, and library by year" width="85%">
  </picture>
</p>

## The problem

With **iCloud Photos + "Optimize iPhone Storage"**, your iPhone only keeps downsized versions; the
originals live in iCloud. Copying over USB on Windows (File Explorer, Photos app) hangs or ends up
incomplete: the iPhone tries to download each original from iCloud and convert HEIC→JPG on the fly,
and asks for permission on every connection. Meanwhile, iCloud keeps charging you for everything
accumulated.

iCopy doesn't use the cable: it talks directly to iCloud, just like the iCloud web app.

## What it does

- **All originals**: photos, videos, Live Photo videos, and edits, organized into `YYYY\YYYY-MM\` by
  capture date. Colliding filenames → suffix with the item ID (`IMG_0001 (ab12cd).HEIC`).
- **Per-file verification**: exact size, full container structure (JPEG, PNG, HEIC/MOV/MP4), and
  SHA-256 re-read from disk. Originals with atypical structure are confirmed by downloading them
  **twice** and comparing the bytes.
- **Never loses its place**: writes to `.part` and only renames after verification; resumes after power
  outages, network drops, or reboots; never duplicates. iCloud download links expire after ~15 minutes:
  iCopy renews them in batches before they expire, without re-listing the entire library.
- **Live flyout panel**: hover or click the tray icon to see a panel with the current round (progress
  bar, % and GB), total library size, speed, ETA, and current file.
- **Unattended**: starts with Windows, checks iCloud every few hours, prevents sleep while copying,
  and sends notifications (finished, errors, expired session, disk full or disconnected).
- **Second copy (optional)**: keeps everything twice, on another disk or a NAS, checked by SHA-256.
- **Recovery**: if the disk is replaced or the registry is damaged, rebuilds it from the folder and downloads
  only what is missing. Damaged files are repaired from the second copy or iCloud.
- **Albums and favorites**: saved in `iCopy-catalog.json`, next to the photos.
- **Photos tab (Windows)**: browse what is saved by month, or search by date, name, or album.
- **Free up space (optional)**: deletes from iCloud only what has already been copied and verified,
  with multiple safety layers (below).

## How it works

```mermaid
flowchart LR
    subgraph PC["Your PC (Windows)"]
        B["icopia-bandeja.exe<br/>tray icon, panel, notifications"]
        M["engine (Rust)<br/>downloads · verification · SQLite registry"]
        P["puente-icloud.exe (Python)<br/>pyicloud_ipd from icloudpd"]
        D[("Destination folder<br/>YYYY\YYYY-MM\…<br/>.icopia\registro.db")]
    end
    I[("iCloud Photos")]
    B --> M
    M <-- "JSON lines<br/>(stdin/stdout)" --> P
    P <-- "login, 2FA, list,<br/>renew links, delete" --> I
    M -- "direct HTTPS download<br/>of originals" --> I
    M --> D
```

- **Rust** handles the heavy and critical work: concurrent downloads, verification, registry (SQLite
  in WAL mode inside `<dest>\.icopia\`), resumption, and UI.
- **Python** only talks to Apple, using the `pyicloud_ipd` library from
  [icloudpd](https://github.com/icloud-photos-downloader/icloud_photos_downloader) at a pinned version,
  packaged as a single `.exe`.
- Each part moves through `pending → downloading → downloaded → verified`; failures are retried with
  exponential backoff and, if they persist, in the next round.

In the destination folder:

```
<dest>\2024\2024-07\IMG_4521.HEIC
                    IMG_4521.MOV               (Live Photo video)
                    IMG_4521 (editada).HEIC    (if edited)
<dest>\iCopy-catalog.json                      (albums, favorites, dates, and checksums)
<dest>\.icopia\registro.db, logs\, borrados.csv
```

## Safety guarantees

iCopy **never deletes anything from iCloud on its own**. "Free up space" is a separate step and:

1. Only considers items with **all** their parts verified.
2. **Re-verifies on disk** right before deleting (exists, size, SHA-256). With a second copy configured, both
   files are re-verified and anything missing from either is left in iCloud (can be turned off in Settings);
   without one, the wizard warns that the PC will hold the only copy.
3. Shows you a summary (file count, GB, date range, excluded items and why) and requires explicit
   confirmation: in the window, check the box and **hold** the button for 2 s; in the CLI, type
   **`DELETE`** (or `BORRAR`).
4. **Always keeps the last 30 days** in iCloud, by capture date and by date added (even if you pick
   specific years).
5. **Never touches the Shared Library** in iCloud, nor anything containing data that `icopia` doesn't
   yet know how to copy.
6. Deleted items go to **"Recently Deleted"**, where Apple keeps them for 30 days, and **can be
   restored**: "Restore this deletion" button upon completion or `icopia restore --last`.
7. Never deletes anything from your PC. Works in batches of 50 at a gentle pace: if Apple asks to slow
   down (HTTP 503 or `TRY_AGAIN_LATER`), it backs off and retries without marking anything as failed.
   Logs every deletion in `borrados.csv` with the deletion session ID.

## Installation

1. Download **`iCopy-Setup-X.Y.Z.exe`** from [Releases](https://github.com/Z1Code/iCopy/releases/latest) and open it.
2. Windows may show "SmartScreen: unrecognized app" because the installer does not yet have a Windows
   Authenticode signature. Click **More info → Run anyway**. Each release is signed with our own
   key and updates verify it (below).

Requirements: Windows 10 or 11 (tested on Windows 11). No administrator privileges required: installs to
`%LOCALAPPDATA%\Programs\icopia\`, adds iCopy to the Start menu, can start with Windows, and
uninstalls from *Settings → Apps* (your photos, settings, and session are preserved; the uninstaller
asks if you also want to delete settings and session).

On first launch, choose the destination folder and sign in via the iCloud window (Apple ID, password,
and the 6-digit code from your iPhone). The password is never saved; the session is stored in
`%APPDATA%\icopia\sesion\`, and settings in `%APPDATA%\icopia\config.json`.

### Updates

iCopy checks for new versions on startup and once a day on [Releases](https://github.com/Z1Code/iCopy/releases).
It downloads the installer in the background and **only uses it if its signature is valid**. By default,
it installs only when nothing is running (no copy, no pause, no "Free up space", no open windows) and
reopens itself. It never updates while deleting in iCloud. In the tray icon menu you can disable
*Auto-update* (it notifies you and you choose when: *Restart and update*) or click *Check for updates*.
Changes per version are in [CHANGELOG.md](CHANGELOG.md).

### On Mac (beta)

Requirements: macOS 13 or later on an **Apple Silicon Mac** (M1 or newer).

1. Download **`iCopy-X.Y.Z-macos-arm64.dmg`** from [Releases](https://github.com/Z1Code/iCopy/releases/latest),
   open it, and drag **iCopy** to **Applications**. The app is signed and notarized by Apple: it opens
   without "unidentified developer" warnings.
2. Open it: an icon appears in the **menu bar** (top right), not in the Dock. On first launch, choose
   the destination folder and sign in to iCloud.
3. The first time it copies to an external drive, Documents, or Desktop, macOS will ask permission for
   iCopy to access that folder: allow it.

In the menu bar icon menu you can see the backup status and access Copy now, Pause, Verify all, Open
folder, Change destination, Sign in, **Open at login**, and updates (they install automatically just
like on Windows, verifying both iCopy's signature and Apple's). "Free up iCloud space" is coming to Mac
in the next release.

Settings and session are stored in `~/Library/Application Support/icopia/`.

### From source

Requirements: [Rust](https://rustup.rs) (MSVC toolchain), Python 3.11, and Git.

```powershell
git clone https://github.com/Z1Code/iCopy.git
cd iCopy
py -3.11 -m venv puente\.venv
puente\.venv\Scripts\pip install -r puente\requirements.txt
.\instalar.ps1      # builds and installs directly
.\empaquetar.ps1    # or generates dist\iCopy-Setup-X.Y.Z.exe (requires Inno Setup 6)
```

`instalar.ps1`:

- packages the Python bridge with PyInstaller (`puente\dist\puente-icloud.exe`);
- builds release binaries `icopia.exe`, `icopia-bandeja.exe`, and `icopia-login.exe`;
- copies them to `%LOCALAPPDATA%\Programs\icopia\`;
- registers startup with Windows (`HKCU\...\Run`, value `icopia`; can be disabled from the menu);
- launches the tray app.

## Usage

**Tray icon**: hover or click to view the progress panel. Right-click:

| Menu item | What it does |
| --- | --- |
| Copy now / Pause | Starts a round or stops it (resumes where it left off) |
| Check all copies | Re-checks everything copied so far |
| Check another folder… | Checks a copy kept in another folder or drive |
| Free up iCloud space… | Opens the wizard to delete verified items from iCloud (with the guarantees above) |
| Open photos folder | Opens the destination folder |
| Change destination… | Picks another folder or drive |
| Sign in to iCloud… | Opens the sign-in window (2FA) |
| Add another iCloud account… / Sign out of iCloud | Manages your accounts |
| Start with Windows | Enables or disables automatic startup |
| Update automatically | Automatically installs new versions when nothing is running |
| Check for updates | Checks now; if one is ready, "Restart and update to X.Y.Z" |

**Free up iCloud space** (menu, or "Free up space" button in the panel when backup is up to date) opens
a five-step wizard: *Choose* (keep last 30 days, 3, 6, or 12 months, 2 or 3 years, or select capture
years, with instant summary), *Review* (re-lists iCloud and re-verifies on disk; "View photos" shows them in
the gallery, "View list" opens the plan as CSV), *Confirm*, *In progress* (pause or cancel; you can close the window and deletion continues),
and *Result* (with "Restore this deletion").

While freeing up space (from the wizard or via `icopia free`), the panel shows a second progress bar
with the current phase (querying iCloud, checking files on disk, deleting), progress, GB, and ETA; the
icon tooltip shows it too. When finished, a summary remains visible for 24 h (space freed, any failures,
and a reminder to empty "Recently Deleted"), and if the process is closed mid-way it is shown as
interrupted.

**Command line** (`icopia.exe`):

```
icopia --version                Show version
icopia dest <folder>            Set the folder where photos are saved
icopia login                    Sign in to iCloud (password + 2FA code)
icopia logout                   Sign out of the active account
icopia diagnose                 Check session and verify downloads work
icopia scan [--all | --periods SPEC]
                                List iCloud and report what is missing, without downloading
icopia copy [--periods SPEC]    Copy and verify any missing items (e.g. --periods "2026, 2025-11")
icopia status                   Summary of copied items
icopia verify [--periods SPEC | --dir <folder>]
                                Re-check everything copied so far, repairing from the second copy
icopia mirror [<folder> | --off]
                                Set the second copy (or stop using it); without arguments, update it now
icopia recover [--redownload-unproven]
                                Rebuild the registry from the folder, repair files, and copy what is missing
icopia free [--days N | --years 2011-2019,2021 | --until-year 2025]
                                Delete already copied and verified items from iCloud (asks for confirmation)
icopia restore --last | --session ID
                                Restore a deletion session from "Recently Deleted"
```

The Spanish command names from earlier versions (`copiar`, `liberar`…) still work.

The app is available in **English, Spanish, and Portuguese**. It follows your Windows language; to pick another
one, use Settings → Language (or `ICOPIA_IDIOMA=es|en|pt`). The command line is in English.
For mainland China iCloud accounts, choose `icloud.com.cn` in Settings → iCloud region.

## Development

```powershell
cargo test --manifest-path icopia\Cargo.toml          # engine, verification, deletion rules
puente\.venv\Scripts\python -m pytest puente\tests    # Python bridge
cargo run --manifest-path icopia\Cargo.toml --example panel_demo -- panel.png 1.5
```

Tests use a fake iCloud (mock bridge + local HTTP server with simulated drops): no Apple account needed.
Images in `docs/social/` are regenerated with `python docs/social/generar.py` (Pillow; sample data).
For AI agents: see [AGENTS.md](AGENTS.md).

## Limitations

- Windows only (macOS in beta).
- Requires an Apple ID with two-factor authentication (standard today).
- With **Advanced Data Protection** (ADP) enabled, you must turn on *Settings → [your name] → iCloud →
  "Access iCloud Data on the Web"* on your iPhone.
- The Photos tab uses Windows thumbnails: HEIC photos need the "HEIF Image Extensions" from the Microsoft Store
  (without them they show a placeholder; the files are fine).
- iCloud download links expire in ~15 minutes; iCopy handles this automatically, though a very slow
  connection with huge files may take several rounds.
- Uses the unofficial iCloud web API: if Apple changes it, it may stop working until `icloudpd` is
  updated.
- **Not affiliated with or endorsed by Apple.** iCloud, iPhone, and Live Photos are trademarks of Apple Inc.

## Credits

- [icloudpd / pyicloud_ipd](https://github.com/icloud-photos-downloader/icloud_photos_downloader) (MIT): iCloud authentication and API.
- Rust crates: `reqwest`, `rusqlite`, `sha2`, `tray-icon`, `tao`, `native-windows-gui`, `windows-sys`,
  `tauri-winrt-notification`, `rfd`, `serde`, `chrono`, `anyhow`, among others (see `icopia/Cargo.toml`).
- Bridge packaged with [PyInstaller](https://pyinstaller.org).

## License

[MIT](LICENSE) © 2026 Z1Code
