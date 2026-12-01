# Verification: 1.1.0 release candidate (2 December 2026)

## Implemented and locally exercised

The upgrade adds optional compatible copies, date folders, embedded date inspection, content-based PC matching, unique-identifier Live Photo grouping and storage summaries. Existing original-only exports retain the previous optimised streaming/pipelined verification path. Receipts/settings are backward compatible; old release packages are preserved. Sample screens use generated illustrations explicitly labelled SAMPLE.

- Formatting and optimised Windows x64 debug/release builds: checked in this turn.
- Automated suite: **80 passed, 0 failed, 3 physical-device tests ignored** (83 total). Covers the original exports, album/Shortcut/backup matching, previews, settings and the new features.
- New fixtures cover EXIF dates with offsets, keyed QuickTime dates and identifiers, malformed metadata, strict unique pair membership, renamed PC copies, same-size different bytes, rechecking changed PC matches, original retention on conversion failure, cancellation, date folders/repeats, and native full-resolution JPEG conversion at 2400 x 1200. A regression also keeps both confirmed Live Photo files in the chosen folder when only one is matched on the PC. The JPEG conversion fixture is a PNG decoded through WIC, not evidence that real HEIC decoding works on this machine.
- UI checks: normal-size tools and export dialogs, and compact dark Arabic tools are screenshot-tested. A pre-existing modal height restriction was corrected so the added controls remain visible or scrollable. Main existing navigation and preview controls remain present.
- Independent Craft Anything `rebuild_check`: build passed; app screenshot passed at 1650 x 1075. No original target was supplied for visual likeness comparison. Hardware questions remain open.
- Portable packaging: `scripts/make-candidate.ps1` creates separate 1.1.0-rc1 archives and launch-checks an actual extracted ZIP. It does not remove 1.0.0 packages or publish. The setup executable is built from the same binary; real install/uninstall integration remains unverified as before.

## Physical and dependency limits

The app's own read-only WPD probe returned `No Apple device connected`; see `media-upgrade-device-probe.json`. The PnP/CIM diagnostic was permission-restricted and is not evidence of absence; the WPD result is the device evidence for this turn. Earlier 1.0 iPhone validation is historical and does not establish new-feature hardware coverage. No phone contents or Windows settings were changed.

- Real HEIC conversion, physical embedded dates/Live Photo identifiers, and real phone duplicate comparison: unverified until a suitable iPhone is connected and the result is compared with Photos and independent originals.
- Successful MP4 conversion and decode validation: unverified here because no FFmpeg executable was available on PATH. The user supplies their own local build with libx264 and AAC through the export dialog. Failure/cancellation preserves the original. FFmpeg and Windows codecs are separate optional dependencies; licensing is documented in DEPENDENCIES.md. No downloads or new Rust dependencies were added.
- iPad, multi-device, unplug/reconnect and independent original-byte fidelity remain separate hardware checks. Existing physical checks are not extrapolated.
- Metadata parsers are bounded to a 32 MiB photo prefix / movie metadata atom. Unsupported metadata stays unknown, and filenames alone never confirm Live Photos. EXIF without a zone is labelled camera time without a timezone, rather than claimed as UTC. Video creation dates use embedded keyed camera metadata; generic file modified times are not capture dates.
- Storage totals cover known sizes of accessible media, not total phone space. Copying frees no phone space. PC matching is byte-exact original matching, not perceptual/image-similarity matching or matching lossy conversions. Results belong to the current library session and cancellation/error results are partial.

## Owner acceptance before publication

1. Connect and unlock an iPhone, select it and confirm existing browse, preview, albums, original export, repeat export and retry behavior.
2. Read dates & Live Photo pairs for a known HEIC/MOV pair; compare its date and relationship with Photos. Confirm one primary card and both original files on export, including when companion fallback is off.
3. Export into date folders within an album; confirm the camera calendar month, fallback explanation and unchanged chosen parent.
4. Compare a folder containing renamed known originals, then modify one PC copy and use Export new items. Confirm changed files are copied and genuine matches show their existing PC path.
5. Enable JPG copies and supply FFmpeg for an optional MP4 copy. Check full resolution, orientation, playback, cancellation, originals, collision handling and report destinations.

The next milestone is the local backup explorer, starting with a working contacts export and expanding to messages/attachments. Encrypted backups need the user's password. Backup creation/restore remain separate, explicitly confirmed device-changing work. Nothing is published; the owner must approve publication.
