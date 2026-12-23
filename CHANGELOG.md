# Changelog

All notable changes to iCopy are documented in this file. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versioning: [SemVer](https://semver.org/).

## [Unreleased]

### Added
- **Second verified copy:** choose a folder on another disk or NAS (Settings, or `icopia mirror <folder>`) and
  everything is kept twice, checked by SHA-256. By default, freeing up iCloud then requires a verified file in
  both places. Without a second copy, the wizard warns that the PC will hold the only one.
- **Recover the backup** (Free up space → More options, or `icopia recover`): rebuilds a lost or damaged
  registry from the folder, repairs damaged files from the second copy or iCloud, and downloads only what is missing.
  Files recognized without any index are not freed from iCloud until downloaded again and compared.
- **Albums and favorites** are saved in `iCopy-catalog.json` next to the photos.
- **Photos tab (Windows):** everything saved, by month, with thumbnails, search by date, name, or album, and
  filters for favorites and videos. The wizard can show the photos about to be removed before you confirm.
- **You decide about hidden photos** (Settings → Hidden photos, or `backup_hidden` and `free_hidden` in
  `config.json`): whether they are copied to this PC, and whether freeing up space may delete them from iCloud.
  Both are on, as before. Turning the first one off does not delete the hidden photos already saved.
- **Activity:** "Only problems" shows just warnings and errors, and the log now covers previous days, not only today.
- **Keyboard and screen readers (Windows):** the whole window and the free-up wizard can be used without a mouse,
  with a visible outline on the focused item, and tell Narrator, NVDA, and similar programs what each item is, its
  state, and its value. Freeing up space still requires holding the confirmation button (hold Space): a screen
  reader cannot press it with a single command.
- **Windows that fit your screen (Windows):** the main window and the free-up wizard open inside the visible area
  of the screen, and both can be resized and maximized. In a small window, everything shrinks instead of being cut.

### Changed
- **Files carry their capture date** ("modified" and "created"), in the folder and in the second copy, so sorting
  by date in the file explorer makes sense. Files already saved get it once, after the next backup; their
  content is not touched.
- Redesigned window: white cards on a soft background, a green highlight card per tab, a gauge with how much
  of your library is on this PC, and a chart of your library by year (saved vs. only in iCloud).
- New typeface: Inter, embedded in the app (nothing is installed on your PC).
- Rewritten texts in Spanish, English, and Portuguese: shorter, friendlier, and free of technical terms.
  "Your photos are safe" is only shown when every file is copied and verified.
- The app is now fully translated into Portuguese; many texts used to appear in Spanish or English.
- The window repaints faster, so scrolling and progress updates use less CPU.

### Security
- Libraries with known vulnerabilities were updated (among them SQLite and the ones that read JSON and check
  update signatures). CI now checks them on every change and every week, and Dependabot proposes updates.

### Fixed
- **The free-up wizard was cut off on small screens** (such as 1366×768), hiding part of its bottom buttons.
- **The Windows app could freeze for good** if another window took the focus at the very moment a key was pressed.
- **Updating from 0.3.0:** edited photos and RAW+JPEG pairs would have been downloaded again and kept twice, and
  the result of the last iCloud release was lost. A registry written by 0.3.0 is now part of the tests.
- **The window no longer freezes in Activity.** Everything there is read in the background and only when it has
  changed; before, a large library was read again every 2 seconds, holding up the window each time.
- Activity painted normal lines in red or orange when they contained "failed=0" or numbers such as 503.
- Logs no longer grow forever: 60 days of daily logs are kept, and the iCloud connection log starts over at 2 MB.
- **Hidden photos** (the iPhone's Hidden album) no longer appear among the rest in the Photos tab. They have their
  own filter, shown only when there are any; when reviewing what will be freed they are counted but covered.
- **The backup no longer stops silently:** after an unexpected error iCopy says so, records it in the log
  and `fallos.log`, and starts again on its own. An interrupted deletion always needs a new review.
- **Damaged settings** (for example, after a power cut) are restored from a copy kept with every change
  (`config.bak.json`). Without a copy, the damaged file is kept and never overwritten.
- Packaging for Mac and signing of releases pointed to tools that had been renamed, and would have failed.
- Free up iCloud space: if the review expires (30 minutes without confirming), the wizard now says so and
  asks you to review again. Previously it still let you confirm and stayed on "Running" without deleting anything.

## [0.3.0] - 2026-11-10

### Added
- **iCopy for Mac (beta, Apple Silicon):** menu bar app with the same verified backup as Windows,
  native sign-in, notifications, "Open at login", and automatic updates. Packaged as an Apple-signed
  and notarized `.dmg`. "Free up iCloud space" is coming to Mac in the next release.

### Security
- Updates use a v2 signature that also covers the package filename (version and OS): an authentic old
  installer can no longer be served as a new one. Packages larger than 300 MB are rejected.

### Fixed
- If an update installer fails, iCopy stays open, resumes the backup, and notifies you (previously it
  stayed closed until the next login). The installer leaves a log for troubleshooting.
- Backup paths prepared for macOS (stored identically in the registry; existing registries remain valid).

## [0.2.0] - 2026-11-08

### Added
- Windows installer (`iCopy-Setup-0.2.0.exe`): no admin privileges required, Start menu shortcut,
  start with Windows, and uninstaller.
- Automatic updates from GitHub Releases, verified with an ed25519 signature; never runs during an
  iCloud deletion.
- Version shown in the tray icon menu, `icopia --version`, and `.exe` file properties.

### Fixed
- No longer prompts to sign in again after a transient Apple error (421) right after login.
- Session is no longer lost if the app is closed mid-save (pause, shutdown, power outage).

## [0.1.0] - 2026-11-07

First release: verified iCloud Photos backup, system tray flyout panel, and wizard to free up space.

[Unreleased]: https://github.com/Z1Code/iCopy/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/Z1Code/iCopy/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Z1Code/iCopy/releases/tag/v0.2.0
