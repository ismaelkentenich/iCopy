# icopia — Design

Date: 2026-11-07 · Status: approved by the user (parts 1–3)

## Problem

iPhone with **iCloud Photos enabled + "Optimize iPhone Storage"**. Originals live only in iCloud; the phone keeps reduced versions. USB transfers on Windows (WPD/Explorer/Photos) hang because the iPhone tries to download originals from iCloud and convert HEIC→JPG on the fly, and they also prompt for permission on the iPhone on every connection. The user pays for iCloud only due to accumulation.

## Goal

A Windows tool that:
1. Downloads **all originals** from iCloud Photos to a chosen destination, organized as `YYYY\YYYY-MM\`.
2. Prioritizes **uninterrupted backup**: resumes after interruptions, never leaves half-written files, never duplicates.
3. **Verifies** every file before marking it as good.
4. In a separate step and with confirmation, **frees up space** by deleting from iCloud (and via sync from the iPhone) only what has been verified.

Does not use a USB cable → the iPhone permission prompt never appears.

## Out of scope

- USB copy (with "Optimize" enabled, the phone does not have the originals).
- Deduplicating or reorganizing old backups (any folder of previous manual backups remains untouched).
- Emptying "Recently Deleted".
- iCloud Shared Photo Library (listed, but never deleted).
- Reimplementing Apple authentication in Rust.

## Architecture

```
icopia.exe (Rust, tray app)
 ├─ registro    SQLite (WAL): assets, parts, states, SHA-256, attempts, deletion log
 ├─ descargador reqwest, N=3–4 concurrent, .part + Range resumption if supported by server
 ├─ verificador exact size + container structure + SHA-256 re-read from disk
 ├─ organizador destination path by capture date (local time), suffix on collision
 ├─ liberador   safety rules, batches of 50, CSV log
 └─ bandeja     icon + menu, notifications, login / free-space windows
        │ JSON lines (stdin/stdout)
puente-icloud.exe (Python, pinned pyicloud_ipd library from icloudpd, bundled)
   login + 2FA · list assets (id, name, date, parts with size and URL) · refresh URL · delete
```

Rust handles downloads (the heavy and critical part). Python only talks to Apple.

## Destination layout

```
<destination>\YYYY\YYYY-MM\IMG_4521.HEIC
                           IMG_4521.MOV              (Live Photo video)
                           IMG_4521 (editada).HEIC   (if edited)
<destination>\.icopia\registro.db, logs\, borrados.csv
```
Name collision from a different asset → `IMG_0001 (ab12cd).HEIC` (first 6 characters of the id).

## Part states

`pendiente → descargando → descargado → verificado` (pending → downloading → downloaded → verified); failure → retry with exponential backoff (5 s, 30 s, 2 min… max 10) → `error` (retried in the next round). An asset is **verified** only if all its parts are verified.

## Robustness

- Write to `.part`; atomic rename only after verification.
- Resume on restart from the registry; Range if the server supports it, otherwise restart the file.
- Sleep prevention while copying (`SetThreadExecutionState`).
- Free space check before each batch; pause and notify if it doesn't fit.
- Missing destination (external drive) → wait and notify.
- Expired session → pause, "sign in" icon, notification.
- Expired URL → request a new one from the bridge.

## Verification

1. Size on disk == size reported by iCloud.
2. Complete container: JPEG (SOI…EOI), PNG (IEND), HEIC/MOV/MP4 (ISO-BMFF boxes covering the entire file).
3. SHA-256 computed by re-reading from disk after `fsync`; saved for "Verify all".
Pending investigation: if Apple's own checksum can be verified, add it as a fourth layer.

## Free up space

Rules: (1) only assets with all parts verified; (2) re-verification on disk right before deletion (exists, size, SHA-256); (3) keep the last 30 days (configurable); (4) never the Shared Photo Library; (5) batches of 50, logged, resumable; (6) goes to "Recently Deleted"; (7) never deletes from the PC; CSV log. Confirmation by typing `BORRAR` after reviewing the summary (file count, GB, date range, excluded items).

## Interface

Tray icon, starts with Windows, checks iCloud every few hours. Menu: status, Copy now / Pause, Verify all, Free up space…, Open folder, Change destination…, Sign in…, Start with Windows, Quit. Icon color = status. Notifications on completion, on errors, and when the session expires.

## Testing

Unit tests (states, verifier with truncated files, name collisions, deletion rules), integration tests with a fake iCloud (mock bridge + local HTTP server with drops), and phased real test: 1 month → all → first "Free up space" on an old month.
