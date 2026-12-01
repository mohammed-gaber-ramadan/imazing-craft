# Locked dependencies and license records

Rust is pinned to 1.98.1 (MSVC Windows x64). Exact direct versions are in Cargo.toml; the real resolved Cargo.lock is supplied with its SHA-256 in Cargo.lock.sha256. Frozen Windows tests and release builds use the existing project-local Cargo cache. No dependency version was changed during this continuation.

| Direct dependency | Role | Declared license |
|---|---|---|
| eframe / egui 0.31.1 | Native desktop UI | MIT OR Apache-2.0 |
| image 0.25.6 | PNG/JPEG thumbnail decoding, sample artwork | MIT OR Apache-2.0 |
| rfd 0.15.3 | Windows folder picker | MIT |
| serde 1.0.219 / serde_json 1.0.140 | Receipts and reports | MIT OR Apache-2.0 |
| sha2 0.10.8 | SHA-256 copy/readback checks | MIT OR Apache-2.0 |
| windows 0.62.2 | Windows WPD/COM/file APIs | MIT OR Apache-2.0 |
| tempfile 3.19.1 (tests) | Isolated synthetic fixtures | MIT OR Apache-2.0 |

The portable candidate contains `dependency-licenses.json` for 143 resolved Windows dependencies, including build/test dependencies, with versions, source identifiers, repository links, declared license expressions and copied notice paths. `third-party-licenses/` preserves available cached license/notice texts, including OFL, Ubuntu, Hack and emoji font terms. `scripts/collect-licenses.ps1` regenerates this inventory without network access.

Thirteen crate archives lack standalone license texts: clipboard-win, ecolor, eframe, egui, egui-winit, egui_glow, emath, epaint, gl_generator, khronos_api, profiling, zune-core and zune-jpeg. Their entries explicitly set `upstream_notice_review_required=true`. Declared license metadata is documented; complete upstream notice retrieval/review remains a publication gate. Do not interpret the inventory as legal clearance.

A complete cross-platform `cargo vendor --offline --locked` bundle was attempted and failed because android-activity 0.6.1 is not cached. No vendor bundle or working offline.toml is claimed. This Android-only dependency is not needed by the verified Windows target. For another build machine, fetch locked Windows dependencies first, or prepare a complete vendor bundle on a network-enabled host.

WPD is supplied by Windows. Apple Devices/USB support must be installed separately when needed under Apple's terms; neither Apple software nor device data is redistributed. Rust, MSVC and Windows SDK are build-time prerequisites. The executable uses the static CRT build setting and launched without a Rust installation in its extracted folder.

This is a local unpublished test candidate. Owner approval and completion of notice/hardware review are required before any publication.

## Optional conversion in 1.1

No Rust dependency was added. Full-resolution HEIC decoding uses the existing Windows WIC API and the user's installed codecs; JPEG encoding uses the existing MIT/Apache-2.0 image crate. Windows codec licensing is separate; no codec is redistributed. See https://learn.microsoft.com/en-us/previous-versions/windows/desktop/legacy/mt846532%28v%3Dvs.85%29 .

Video conversion invokes a local executable chosen by the user, directly with structured arguments and no shell. FFmpeg is optional, not downloaded or redistributed, and needs H.264/libx264 plus AAC support. Its applicable LGPL/GPL licence depends on the installed build and configured components; see https://ffmpeg.org/legal.html and https://ffmpeg.org/ffmpeg.html . MP4 output is lossy (CRF 20, yuv420p, AAC 192k) and may omit HDR/metadata. Originals remain intact.

Metadata format references: EXIF DateTimeOriginal/OffsetTimeOriginal; Apple MakerNote tag 0x0011 (ContentIdentifier, independently implemented from the documented tag format at https://raw.githubusercontent.com/exiftool/exiftool/master/lib/Image/ExifTool/Apple.pm); AVFoundation QuickTime content identifier at https://developer.apple.com/documentation/avfoundation/avmetadataidentifier/quicktimemetadatacontentidentifier . No ExifTool source or executable is bundled. Bounded parsers read at most 32 MiB of photo prefix or one 32 MiB movie metadata atom. Missing/unsupported metadata stays unknown; a matching filename never proves pairing.
