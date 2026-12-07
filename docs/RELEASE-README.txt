iMazing Craft @VERSION@ for Windows 11 (64-bit)
=================================================

Browse the photos and videos on an iPhone or iPad connected by USB and copy them to
this PC with verified, never-overwriting exports. Everything stays on this PC.

Two ways to use it
------------------
Setup:    run iMazingCraft-@VERSION@-Setup-win-x64.exe. It installs for your Windows user
          only (no administrator rights) into %LOCALAPPDATA%\Programs\iMazing Craft,
          adds Start menu and desktop shortcuts, and can be removed from Settings > Apps.
Portable: extract iMazingCraft-@VERSION@-portable-win-x64.zip anywhere (a USB stick works)
          and open iMazingCraft.exe. Nothing is installed.

Both are the same program. Settings and export history are kept in
%LOCALAPPDATA%\Stillport and are not removed by uninstalling.

Before you connect a device
---------------------------
* Windows needs Apple's USB support. If Windows doesn't show your iPhone, install
  "Apple Devices" (or iTunes) from the Microsoft Store. It is not included here.
* Unlock the iPhone and tap Trust (or Allow) when it asks.
* For original HEIC/HEVC files, set iPhone Settings > Photos > Transfer to Mac or PC
  to "Keep Originals". iCloud-only originals must be downloaded to the iPhone first.

What it does in this version
----------------------------
* Finds connected iPhones and iPads; shows only details Windows can confirm.
* Media browser with previews, search, filters, sort by date/name/size/type,
  multi-select and Select all. Storage folders are labelled as folders, not albums.
* Albums from an iPhone Shortcut album list or from an unencrypted local backup.
* Export selected / Export new items with original names and formats, collision-safe
  names, progress with speed and time left, cancel, automatic retries and a SHA-256
  check of every saved file. Each item is reported as Copied, Already copied,
  Skipped or Failed, with a reason and destination.
* Nothing on the device is ever changed.

New in 1.1: Storage & media tools shows media totals, largest videos, embedded
capture dates, confirmed Live Photo pairs, and a content-based PC duplicate scan.
Export options can organise into year/month folders and add JPG/MP4 copies while
keeping originals. HEIC decoding needs an installed Windows codec. MP4 conversion
needs your separately installed FFmpeg executable with libx264 and AAC, selected
in the export dialog. Compatible copies are lossy and can omit HDR/metadata.
Date inspection temporarily reads one phone file at a time. Cancel is available.
Only unique embedded Apple identifiers confirm a Live Photo; filenames alone do not.

Also in 1.1: more reliable USB previews and exports when the phone reports a different
file size than its listing or rejects large reads (retries restart safely from the
start; partial files are never marked complete), one page scrollbar for the media
browser, larger checkboxes and close buttons, and clearer recovery hints.

Known limits: browsing and exporting were tested on one real iPhone with version 1.0.
The 1.1 changes passed the automated tests but have not yet been re-tested on a real
iPhone or iPad, and FFmpeg video conversion has not been tried with a real FFmpeg.
See VERIFICATION-1.1.md and VERIFICATION-MEDIA-REPAIR.md in this package.
Not in this version: encrypted backups, general backup explorer, creation or restore.

Licence: MIT (LICENSE.txt). Open-source components: THIRD-PARTY-NOTICES.txt.
Unofficial software; not affiliated with Apple or with iMazing.
