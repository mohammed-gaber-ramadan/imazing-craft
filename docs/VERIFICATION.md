# Verification — release 1.0.0 (1 December 2026, Windows 11 x64, connected iPhone)

## Build and release

- `build.cmd`: formatting, 63 automated tests (3 hardware tests are opt-in) and the optimised Windows x64 build pass with no warnings.
- `scripts\make-release.ps1` produced `iMazingCraft-1.0.0-Setup-win-x64.exe` and `iMazingCraft-1.0.0-portable-win-x64.zip` (checksums in `dist\SHA256SUMS.txt`). The extracted portable program and a setup run into a scratch folder both started, drew their window and reported version 1.0.0 in their file properties; the setup also wrote LICENSE.txt and THIRD-PARTY-NOTICES.txt.
- **Not yet run:** a real per-user install (shortcuts and Settings > Apps entry) and uninstall. It changes the user's Windows settings, so it was left for the person.

## Export speed on the physical iPhone (same USB port, cable and phone)

| Build | Files | Speed |
|---|---|---|
| Unoptimised (`cargo build`, what Play ran before) | the 13-file album (IMG_0210–IMG_0223, 880 MB) | **8.9 MB/s**, with 3–10 s stalls |
| Optimised, real window | same album | **35.1–35.8 MB/s** |
| Optimised, window minimised | same album | 35.5 MB/s |
| Optimised, with the other transfer app open | same album | 35.8 MB/s |
| Raw USB read limit (`--probe-device`) | largest video | 37 MB/s |

The slow exports the person saw came from the unoptimised program Craft Anything's Play started: SHA-256 checking and copying ran without compiler optimisation. All build profiles are now optimised, and the Play build reached 35.4 MB/s on the same album. Each saved file's read-back check also runs while the next file downloads, and Windows is kept awake during an export.

## Other observations on this iPhone

- 543 items; the driver gives no capture date but a creation date for every item, so "Date: newest" uses it and today's photos sort first.
- The driver's thumbnail stream is empty and streams cannot seek; previews come from a local copy (HEIC ≈0.35 s, JPEG ≈0.08 s, 31 MB video ≈1 s).
- No album membership is exposed over USB; albums come from an iPhone Shortcut list or an unencrypted backup.

## Remaining limits

- iPad, several devices at once, unplugging during a transfer, Live Photo pairing metadata and independent comparison with device originals remain unverified.
- Conversion, encrypted backups, backup creation and restore are not implemented.
- The release is local and unpublished.
