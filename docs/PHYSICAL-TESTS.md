# Physical test procedure - all pending

The preliminary Windows query was inconclusive. No discovery, driver, trust, iPhone or iPad result is established. Synthetic automated tests and generated SAMPLE illustrations are not physical-device evidence.

Record Windows build, physical model, iOS/iPadOS version, Apple Devices/driver version, cable/port, date, expected result, actual result and artifact paths. Keep device identifiers private. Never infer a successful trust handshake just from enumeration.

1. On the arranged Windows 11 x64 host, run the prepared/tested release. Connect an unlocked physical iPhone over a data-capable cable. The owner approves Trust/Allow on the device if shown. Record the discovered name/ID and any errors. If nothing appears, record inconclusive, then check cable/port and Apple support separately.
2. Select that device. List actual media and storage folders; compare a small known folder count and filenames. Record whether thumbnails are available; missing or unreadable thumbnails must be placeholders, with no full-media thumbnail fallback.
3. Choose a known photo and a known video independently available on the device. Obtain reference originals through an independently verified path, noting Photos Keep Originals settings and whether iCloud originals are downloaded. Export the two files. Check Copied results, expected sizes (or unknown), actual lengths, report and independent SHA-256 hashes (`Get-FileHash -Algorithm SHA256`). Compare with the reference originals as well as destination readback. Only matching reference bytes establish unmodified originals for that tested representation/configuration. Open both in compatible Windows applications.
4. When independently exposed, export both Live Photo components. Confirm both files individually. Matching stems alone must not show a paired Live Photo; record relationship unverified unless a future adapter reliably proves it with metadata. Verify imported Photos album membership against the same device's backup and current Photos app, accounting for the backup date. Conversion remains unavailable.
5. Disconnect during listing; a partial listing must not be presented as complete. Reconnect, unlock/approve if needed, refresh/select the device and re-list. Do not reuse stale object IDs as proof of successful reconnect.
6. Disconnect during export of a sufficiently large video. Read error or expected-size mismatch must block completion/receipt; uncommitted partial files should be removed. Already committed verified copies may remain and must be reported honestly. Reconnect and retry, checking collision protection and Export new items rechecks source/destination content.
7. Test missing sizes via synthetic fixtures: unknown does not become zero; saved copies warn that source completeness cannot be established. Test short reads, overreported/underreported sizes, read errors and empty files. A clean EOF from a faulty device cannot by itself reveal truncation when size is unknown; record that limit.
8. Repeat discovery, listing, known photo/video export and disconnect/reconnect on a physical iPad. Until this happens, keep iPad support unverified regardless of iPhone results.

| Physical check | iPhone | iPad | Actual evidence |
|---|---|---|---|
| Discovery + unlock/Trust | Pending | Unverified | None |
| Real media listing | Pending | Unverified | None |
| Known photo export and original comparison | Pending | Unverified | None |
| Known video export and original comparison | Pending | Unverified | None |
| Device thumbnail and placeholder | Pending | Unverified | None |
| Both exposed Live Photo components | Pending | Unverified | None |
| Disconnect/reconnect during browse and export | Pending | Unverified | None |

Do not change status to passed without actual execution evidence. Record iPhone results separately from iPad results; no inherited validation.

## Preview reliability, transfer speed and list view (1 Dec 2026, evening)

Changes (not yet run on the physical iPhone — it was unplugged during this turn):

- Device reads reuse one read-only WPD connection instead of reopening the phone for
  every file, retry once on a fresh connection, and request ~4 MB blocks (whole
  multiples of the driver's recommended size) instead of the driver's small default.
- Exports overlap the USB read with the disk write and SHA-256 (writer thread, 8 MB blocks).
  Verification is unchanged: size check, SHA-256 of the saved file, atomic no-overwrite commit.
- Posters: phone thumbnail first; HEIF thumbnails decode through Windows. Photos without
  one copy their original (up to 512 MB) and decode with Windows codecs. Videos fetch only
  the index (`moov`) and the first 24 MB into a sparse temporary file and decode the first
  frame with Media Foundation (rotation honoured); if the stream cannot seek they fall back
  to a full copy (400 MB for gallery tiles, 4 GB for the selected video).
- Failed posters retry automatically up to 4 times (2, 4, 8, 16 s); the poster cache keeps
  up to 4000 posters / 1 GB; on-screen textures are no longer evicted at random.
- List view is a fixed-row table (Filename, Media type, Size, Storage folder, Capture date)
  with sortable headers that fills the window; narrow windows drop Media type first.

Hardware probe (read-only): `stillport.exe --probe-device probe.json` with the phone
connected and unlocked. It records thumbnail results, the partial-video poster, read
throughput for several block sizes on the largest video, and small-file overhead.
