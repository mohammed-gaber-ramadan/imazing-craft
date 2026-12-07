# Media reliability and interface fixes — 2 December 2026

Changes are inside app/. Existing distributed packages remain unchanged.

The six attached screenshots were inspected. They show correlated JPG preview/export failures, both short and oversized USB streams, oversized error lists and a very small gallery viewport.

## Device reads

- Opened USB streams supply their current Stat size, then resource attributes, then the listing as a fallback. Preview, export and metadata inspection use the same boundary.
- Original reads are capped to the chosen transfer block. After a read failure, the next attempt uses the driver's recommended block and a fresh session. Ordinary preview cancellation does not slow subsequent reads.
- Preview and metadata copying retry from byte zero. Decoder errors do not repeatedly download the same file. Export keeps its existing three attempts, atomic save and SHA-256 destination checks.
- Incomplete, oversized, interrupted and empty stalled streams still fail. Temporary partial files are removed and cannot produce completion receipts.
- A changed transfer size is explained in the export report; device-original fidelity is not claimed.

## Interface

- Media browsing has one page scrollbar, with only the visible rows instantiated. Scrollbars stay visible and have larger drag handles.
- Larger square checkboxes, explicit radio choices and readable selected labels; vector close buttons with 36-pixel targets and an Escape hint.
- Readable, wrapped hint cards, including recovery steps in English and Arabic. Individual preview retry and batch preview retry remain available.
- Largest eight videos have grid/list thumbnail cards, sizes and navigation to the library with stale filters cleared.
- Scan errors use ten-item pages so hundreds of messages do not dominate the popup.

## Verification and limits

The build/test log is media-repair-build.log. Screenshot fixtures are in ../shots/media-repair-*.png. The screenshot-only video scenes use clearly named SAMPLE_VIDEO illustrations, not physical video evidence. Final results: formatting passed; 84 automated tests passed, 0 failed, 3 physical-device tests skipped; optimized Windows release build exited 0 without warnings; rebuild_check passed build and startup screenshot (1650×1075). Grid/list cards, visible scroll handles, close buttons, hint wrapping and compact Arabic dark layouts were visually inspected.

The exact affected files on the person's iPhone were not re-tested here. The code addresses stale metadata and driver read-size failures; those mechanisms remain hypotheses for the supplied screenshots. True device disconnects, originals unavailable on the phone, and unavailable Windows codecs cannot be made into working previews by UI changes. The app explains the recovery steps and preserves failure status rather than saving a partial file as successful.

## Primary references checked

- [Microsoft: ISequentialStream::Read](https://learn.microsoft.com/en-us/windows/win32/api/objidl/nf-objidl-isequentialstream-read): returned byte counts and end-of-stream behavior.
- [Microsoft: IStream_Size](https://learn.microsoft.com/windows/win32/api/shlwapi/nf-shlwapi-istream_size): stream size comes from IStream::Stat cbSize.
- [Apple: HEIF/HEVC USB import](https://support.apple.com/en-us/116944): USB imports may convert media; Keep Originals prevents that conversion.
