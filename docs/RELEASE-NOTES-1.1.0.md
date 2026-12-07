# iMazing Craft 1.1.0

Windows 11 (64-bit) app for browsing and exporting the photos and videos on an iPhone or iPad connected by USB. Everything stays on your PC; nothing on the device is changed.

## Downloads

| File | What it is |
|---|---|
| `iMazingCraft-1.1.0-Setup-win-x64.exe` | Installs for your Windows user only (no administrator rights), with Start menu and desktop shortcuts and an uninstall entry in Settings > Apps. |
| `iMazingCraft-1.1.0-portable-win-x64.zip` | Extract anywhere and open `iMazingCraft.exe`. Nothing is installed. |
| `SHA256SUMS.txt` | SHA-256 checksums of both files. |

Windows needs Apple's USB support to see an iPhone or iPad: install **Apple Devices** (or iTunes) from the Microsoft Store if needed. It is not included.

## New in 1.1

- **Compatible copies (optional):** add JPG copies of HEIC photos, or MP4 copies of videos. Originals are always kept. HEIC needs Windows' HEIF codec; MP4 needs your own FFmpeg, chosen in the export dialog (never downloaded or bundled).
- **Date folders:** sort exports into year/month folders by the date the photo was taken.
- **Storage & media tools:** photo and video totals and your largest videos. Nothing is deleted.
- **Read dates & Live Photo pairs:** reads embedded capture dates and keeps both halves of a confirmed Live Photo together.
- **Compare with a PC folder:** finds items you already have on the PC, even renamed, so **Export new items** can skip them.

## Fixes and improvements

- More reliable USB previews and exports when the phone reports a different file size than its listing or rejects large reads. Retries restart from the beginning, and partial files are never marked complete.
- One page scrollbar for the whole media browser, with only visible rows loaded.
- Larger checkboxes, clear radio choices, bigger close buttons (Esc also closes), and clearer recovery hints in English and Arabic.
- Largest-videos view shows thumbnails and opens the library with old filters cleared.
- Scan errors are shown ten at a time.

## Tested

- 84 automated tests passed, 0 failed (3 tests that need a connected phone were skipped).
- The portable copy and an installed copy both start, draw their window and report version 1.1.0 on Windows 11 x64.
- Version 1.0 was tested on a real iPhone over USB: device detection, listing 543 items, previews (HEIC, JPEG, video) and a 13-file, 880 MB album export at about 35 MB/s.

## Not yet verified

- The 1.1 changes have not been re-tested on a real iPhone or iPad.
- Never tested on hardware: an iPad, several devices at once, unplugging during an export.
- FFmpeg video conversion has not been tried with a real FFmpeg.
- The iPhone's USB connection does not say which photos are in which album. Albums come from an iPhone Shortcut list or an unencrypted backup.

## Not in this version

Encrypted backups, the general backup explorer, backup creation and restore. The backup explorer is the next milestone.

Unofficial software; not affiliated with Apple or with iMazing. MIT licence; open-source components are listed in `THIRD-PARTY-NOTICES.txt`.
