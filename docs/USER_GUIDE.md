# iCopy user guide

iCopy backs up original iCloud Photos files to a folder you choose. The Windows app runs in the system tray; the macOS beta runs in the menu bar. The command-line program is named `icopia`.

## Install and first run

Download the installer for your platform from the project's Releases page. Windows uses `iCopy-Setup-X.Y.Z.exe`; Apple Silicon macOS uses `iCopy-X.Y.Z-macos-arm64.dmg` and requires macOS 13 or later. On Mac, drag iCopy to Applications. On Windows, installation is per user.

Choose a destination with enough free space for the original library, then sign in with your Apple ID, password, and the code displayed on your trusted device. Enter credentials only in the app. The password is not saved. The app saves a session so it can continue later. If the session expires, sign in again. For accounts with Advanced Data Protection, enable access to iCloud data on the web on your Apple device.

## Daily use

Open the tray or menu bar icon to see status. **Copy now** starts a round; **Pause** stops work so it can resume later. **Check all copies** reads backed-up files again. **Open photos folder** opens the destination. **Change destination** selects another folder. The app periodically checks for new items and can start at login.

Files are stored by capture date under `YYYY/YYYY-MM/`, and that is also their date in the file explorer. A Live Photo may have both image and video files. Edited versions may have additional files. When names collide, iCopy adds an item identifier. The `.icopia` directory in the destination holds its SQLite registry and operational files; keep it with the backup.

An interrupted download uses a `.part` file. iCopy resumes downloads and verifies size and file structure before marking a file complete. It also reads the finished file to calculate SHA-256. Some unusual formats are checked by comparing two downloads. Do not move or edit files while a copy or verification round is running.

## Command line

Run `icopia` with no arguments to see the installed version's help. English commands are shown below; several Spanish aliases are also accepted.

| Command | Purpose |
| --- | --- |
| `icopia dest <folder>` | Set the destination. |
| `icopia login` / `icopia logout` | Sign in or remove the active account's local session. |
| `icopia diagnose` | Check the session and download access. |
| `icopia scan` | List iCloud and report what is missing, without downloading. |
| `icopia copy [--periods "2026, 2025-11"]` | Copy missing originals, optionally only some years or months. |
| `icopia status` | Show backup status. |
| `icopia verify [--dir <folder>]` | Recheck files, optionally in another folder or drive. |
| `icopia mirror <folder>` / `--off` | Set the second copy on another disk or NAS, or stop using it. Without arguments, update it now. |
| `icopia recover` | Rebuild the registry from the folder, repair damaged files, and copy only what is missing. |
| `icopia free [--days N \| --years 2011-2019,2021 \| --until-year 2025]` | Review eligible items and request confirmation before removing them from iCloud. |
| `icopia restore --last \| --session ID` | Restore a release session from Recently Deleted. |

The CLI and tray app use the same configuration and registry. Avoid running simultaneous operations against the same destination.

## Free up iCloud space

This optional feature is available in the Windows wizard or through `icopia free`. The macOS menu bar beta does not yet expose it. The wizard lets you choose a retention rule, review a plan, confirm, track progress, and review results. The CLI requires typing `DELETE` (or `BORRAR`). The wizard requires a checkbox and a held confirmation button.

Only items in the personal library whose parts were copied and verified can qualify. iCopy rechecks local files immediately before removal. It always retains at least the most recent 30 days, considering both capture and addition dates. Shared Library items are excluded. Removal affects iCloud, never the local copies. Items move to Apple's Recently Deleted area; use the wizard's restore action or `icopia restore --last` if needed. Review the plan and make sure the destination remains available throughout the operation.

## Hidden photos

**Settings → Hidden photos** has two switches for the iPhone's Hidden album. **Back up hidden photos**: when off, they are not downloaded; those already on the PC stay there, because iCopy never deletes from the PC (delete them yourself if you want them gone, from the second copy too). **Include them when freeing up space**: when off, they are never deleted from iCloud. On Mac, the first one is in the menu, and the second is `"free_hidden": false` in `config.json`.

## Photos, second copy, and recovery

On Windows, the **Photos** tab shows what is saved by month, with search by date, name, or album. In **Settings → Second copy**, choose a folder on another disk or NAS to keep everything twice; by default, only items verified in both copies can then be freed from iCloud. If the disk was replaced or the registry is damaged, use **Free up space → More options → Recover the backup**. Albums and favorites are saved in `iCopy-catalog.json`, next to the photos.

## Window size

On Windows, the main window and the free-up wizard can be resized by their edges or maximized. In a small window, the contents shrink so that every button stays in sight.

## Keyboard and screen readers

On Windows, everything in the main window and the free-up wizard works without a mouse:

| Key | What it does |
|---|---|
| Tab, Shift+Tab | Next or previous item |
| Enter or Space | Press the item |
| Up, Down (on the side menu) | Change section |
| Ctrl+Tab, Ctrl+Shift+Tab | Next or previous section, from anywhere |
| Arrows (on the photos) | Move from photo to photo |
| Up, Down (on an open list) | Change the option; Enter accepts it |
| Esc | Close the open list, or hide the window |

Screen readers such as Narrator and NVDA get the name, state, and value of each item. To confirm the release of space, move to the confirmation button and hold Space for 2 seconds; a screen reader cannot press it for you, so nothing is deleted by accident. Photos from the Hidden album are only announced as "Hidden".

## Settings and recovery

The app is available in English, Spanish, and Portuguese. It follows the system language; on Windows you can choose another one in **Settings → Language**.

On Windows, settings and the iCloud session are under `%APPDATA%\icopia`; on macOS, under `~/Library/Application Support/icopia/`. The backup registry is under `<destination>/.icopia/`. Keep both the photo files and registry when moving a backup. Use `icopia verify --dir <folder>` to check a copied folder or external drive.

If copying stops, check the destination drive, free disk space, network, and sign-in status. Then select **Copy now**. iCopy retries incomplete files on a later round. If the app reports an expired session, sign in again. For mainland China accounts, set `"domain": "cn"` in the configuration if required by your account.

Updates are checked through GitHub Releases and verified before installation. The tray/menu offers a manual update check and an automatic update setting. Release history is in [CHANGELOG.md](../CHANGELOG.md).
