# iMazing Craft

A local Windows 11 x64 media workspace for iPhone and iPad, with an original interface inspired by modern desktop device managers.

[![Download for Windows](docs/download-for-windows.svg)](https://github.com/mohammed-gaber-ramadan/imazing-craft/releases/latest)

## Screenshots

These screenshots use sample media.

**Media library** · Browse, filter and preview photos.

![Media library in light mode with a photo grid, filters and a preview panel](docs/screenshots/media-library.png)

**Storage & media tools** · See media totals, find Live Photo pairs and compare with a PC folder.

![Storage and media tools dialog with storage totals, Live Photo controls and folder comparison](docs/screenshots/storage-and-media-tools.png)

**Arabic settings** · Right-to-left layout in dark mode.

![Arabic settings in dark mode with right-to-left navigation and appearance controls](docs/screenshots/arabic-dark-settings.png)

## Version 1.1: media tools

The existing albums, previews, English/Arabic settings, collision handling, verified exports, retries and installer remain available. Original-only exports keep the existing optimised path. Nothing is published automatically.

- **Export options:** optionally add full-resolution JPG copies of HEIC/HEIF photos or H.264/AAC MP4 copies of videos. Originals are always retained, including both confirmed Live Photo components. Compatible copies use `-compatible` names, have their own SHA-256 records and are included in the combined report. Failed conversion marks the item Failed and states where its verified original remains; Retry runs the original check again safely.
- **Date folders:** choose year/month organisation inside the chosen destination, or inside its existing album folder. Embedded camera dates take priority; added-to-device dates are a labelled fallback, and undated files go into `Unknown date`. A photo and its enabled same-stem motion/sidecar companions share a date folder. Confirmed metadata pairs share it even if filenames differ. The camera calendar month is preserved when the embedded timestamp has a zone.
- **Storage & media tools:** show known photo/video totals and the largest eight videos, or open all videos sorted by size. Totals cover accessible library files rather than total phone capacity; unknown sizes are counted separately. No deletion is provided.
- **Read dates & Live Photo pairs:** cancellable background inspection reads embedded EXIF DateTimeOriginal/OffsetTimeOriginal, Apple MakerNote content identifiers, and keyed QuickTime creation dates/content identifiers. A unique photo/video with matching identifiers is grouped into one gallery/list item. Videos remain individually visible in the Videos filter, and confirmed pairs always expand together for export. Same-stem companions remain a preservation fallback, not proof of a Live Photo.
- **Compare with a PC folder:** scans media in subfolders, skips symlinks/reparse points, and compares byte lengths plus SHA-256, including renamed files. Matches show the PC path. Export new items rechecks the source and matched PC file before reporting Already copied. Selected exports still copy to the chosen destination. A different or unreadable PC file cannot cause a skip; converted files with different bytes are not original duplicates.

Inspection uses temporary local space for one USB item at a time; large videos can take time. Cancel waits for the current Windows read to return. Results belong to the current library session and refresh clears them. Reading dates again preserves an existing PC comparison. Unmatched items are not proof that no other copy exists.

HEIC conversion uses installed Windows WIC codecs (HEIF Image Extensions, and a compatible HEVC decoder where required). No codec is downloaded or bundled. Photos above 60 megapixels fail conversion safely while retaining originals. JPEG output is quality 92, with EXIF orientation applied; originals retain metadata. Compatible copies are lossy and may omit HDR, depth, edits, metadata and Live Photo playback. Video conversion requires a separately supplied local FFmpeg executable with libx264 and AAC; choose it in the export dialog. FFmpeg is never downloaded, launched through a shell, or shipped with this app. Converted MP4 files are fully decoded for validation before the verified copier saves them; conversion and validation are cancellable.

See [upgrade verification](docs/VERIFICATION-1.1.md) and [media reliability fixes](docs/VERIFICATION-MEDIA-REPAIR.md) for tested coverage and limitations, and [release notes](docs/RELEASE-NOTES-1.1.0.md) for this release. The full backup explorer remains the next milestone.

## Browse and export

- An album-first workspace with cover mosaics, an album sidebar, grid and list views, a file inspector and large previews with keyboard navigation.
- Search by filename, storage folder or album; filter photos, videos and formats; sort by name, size or date when reported. Companion sidecar files have their own filter.
- Select using card checkboxes, or select all shown. Clicking a card inspects it; double-clicking expands it. Export an entire album with Export album.
- Settings remember English/Arabic, light/dark/system appearance, thumbnail size and companion export on this PC. Arabic labels use contextual forms and mirrored navigation.
- Visible gallery/list/album-cover items load posters automatically without selection. Missing device thumbnails fall back to one background local copy (photos up to 64 MiB, videos up to 128 MiB), then Windows poster decoding. Larger files require Play/export and codecs remain a Windows requirement. The preview queue pauses for exports; WPD resource streams are serialized. Posters use a 128 MiB / 256-entry disk cache and 64 UI textures. Temporary playback storage is capped at 2 GiB.
- Windows executables embed the original iMazing Craft icon at nine sizes (16–256 px), product metadata and a matching window/taskbar icon. Grid/list icons are drawn independently of font support.
- Transfers show the full queue, per-file bars and live outcomes, byte-weighted total progress when sizes are known, and average throughput. The final saved file is checked against the streaming SHA-256 digest without a redundant pre-rename disk pass.
- Album help has a visible return button; review, backup, export, preview and close-confirmation dialogs use centered modal cards with a dimmed backdrop, close button, Escape and scrolling.
- Exports preserve the filename and the exact format supplied by Windows. They check the reported resource size and verify saved bytes using SHA-256. Existing files are never overwritten; collisions receive numbered names. Progress, cancellation, retries and per-file results are included.

## Your actual iPhone albums

Device-provided album references are used when the Windows driver exposes them. The connected iPhone tested here exposes media storage but **no album membership**.

Choose **Albums > Load albums from backup**, then select a completed, **unencrypted backup of this same device** made by Apple Devices or iTunes. Choose the folder containing `Manifest.db`, or a folder containing an extracted `Photos.sqlite` catalog. iMazing Craft reads actual Photos album membership from that catalog and matches it to available media. Storage folders remain explicitly separate from albums. It does not manufacture albums from DCIM folders.

Catalogs are snapshots of the backup date. Unmatched/iCloud-only items are counted as unavailable; ambiguous duplicate filenames are not guessed. Unsupported or encrypted catalogs show an explanation. Backup databases and WAL/SHM sidecars are copied to a private temporary folder before SQLite opens them; the original backup is not modified. Refreshing a device keeps the loaded catalog during that session.

Sample albums contain clearly labeled generated illustrations. They do not establish device compatibility.

## Making a release

`scripts\make-release.ps1` regenerates the third-party notices, runs `build.cmd` (format check, all tests, optimised build) and writes to `dist\<version>\` (earlier versions' folders are kept):

- `iMazingCraft-<version>-Setup-win-x64.exe` — per-user setup (no administrator rights): installs to `%LOCALAPPDATA%\Programs\iMazing Craft`, adds Start menu and desktop shortcuts and a Settings > Apps uninstall entry. The setup is the program itself: any copy whose file name contains "Setup" installs; `--install` and `/S` (silent) also work, and `iMazingCraft.exe --uninstall [/S]` removes it while keeping settings and export history.
- `iMazingCraft-<version>-portable-win-x64.zip` — `iMazingCraft.exe`, README, LICENSE and THIRD-PARTY-NOTICES; runs from any folder after extraction.
- `SHA256SUMS.txt` and `README.txt`.

The script checks that the extracted portable program and a setup run into a scratch folder both start, draw their window and report the version. The version comes from `Cargo.toml`; it appears in the window title, the sidebar, Help > About, `--version` and the Windows file properties.

## Run

Use the setup or the portable ZIP above. No Rust, Python or web server is required. Apple Devices and Apple's USB driver may be needed separately. Unlock the device and approve Trust/Allow yourself. Choose Keep Originals in the device's Photos transfer settings if conversion by iOS is unwanted; download iCloud-only originals to the device before exporting.

Preferences are stored under `%LOCALAPPDATA%/Stillport/preferences.json`. Device files, catalogs and exports stay local. There are no accounts, uploads or device-changing operations. Album exports create a folder named after the album inside the selected destination. Only media and enabled companions remain in export folders; receipts, reports and export locks are stored under %LOCALAPPDATA%/Stillport/ExportHistory, grouped by destination. Reports contain private filenames. Choose an unsynced destination if other software uploads folders you use.

## Contributing

Every change follows the [development governance workflow](docs/GOVERNANCE.md): branch first, keep the same look and feel, don't break existing workflows, update the guide in English and Arabic, test the feature and the whole system, and share a final report.

## Build

Run `build.cmd` from this folder. It loads the project-local pinned Rust 1.98.1 toolchain and the installed Visual Studio x64 tools, checks formatting, runs all tests and builds the frozen Windows release. `Cargo.lock` is preserved; no dependencies were added for SQLite or fonts. Windows' SQLite engine and installed Segoe UI/Tahoma fonts are used at runtime.

Every build profile is optimised (`opt-level = 3`, also for the plain `cargo build` that Craft Anything's Play uses): unoptimised, SHA-256 verification capped real iPhone exports near 9 MB/s.

Hardware checks (read-only on the device, connected iPhone required): `scripts\device-speed.cmd` (export path with previews loading), `scripts\window-speed.cmd [report.json] [videos]` (the real window; `STILLPORT_SPEED_FOLDER=IMG_021,IMG_022` picks files by folder or name prefix), and `iMazingCraft.exe --probe-device report.json` (thumbnails, posters, read speed, dates). `STILLPORT_TIMING=1` prints per-file export step timings.

If Craft Anything cannot find Cargo, close all Craft Anything windows and reopen through `Open Craft Anything.cmd`. `scripts\clean.ps1` removes development leftovers. See [verification](docs/VERIFICATION.md) for results and remaining hardware coverage.

## Recovery and limits

Read-only WPD device discovery, listing, one JPEG preview and a photo plus companion export were tested on the connected iPhone. iPad, multi-device behavior, disconnect/reconnect, independent original-file comparison, true Live Photo relationships and full video export remain unverified. Backup membership parsing is covered by SQLite fixtures; an owner-supplied physical-device backup is still needed for end-to-end album verification.

Encrypted backup decryption, general backup browsing, backup creation and restore are not implemented. The new conversion options are described above. Licence texts for the thirteen crates that ship without one were taken from their upstream repositories (see docs/DEPENDENCIES.md).

Temporary sample/preview/catalog files are removed on exit where Windows permits. After a crash, close iMazing Craft and viewers before removing only owned `.stillport-*.part` files or temporary iMazing Craft folders. Keep source files and receipts. Damaged receipt histories block the destination and require diagnosis or a different destination.
