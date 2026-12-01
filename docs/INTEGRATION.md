# First-release WPD adapter

Stillport uses read-only Windows Portable Devices COM: GENERIC_READ sessions and STGM_READ (0) resource streams. No device write, delete, sync, backup creation or restore API is called. COM objects remain on their creating worker thread.

| Capability | Detection and behavior | Validation |
|---|---|---|
| Discovery | Windows-reported USB IDs and manufacturer; no invented details | Physical iPhone/iPad pending |
| Listing | Storage-object traversal; traversal failures reject the listing | Physical pending |
| Bytes | Read WPD_RESOURCE_DEFAULT without conversion; verify destination by SHA-256 | Unmodified device originals unverified until compared against known originals |
| Sizes | Optional WPD_OBJECT_SIZE is expected metadata; compare with received length, including zero; reject mismatches before commit | Unknown remains unknown |
| Unknown-size stream | Require normal COM EOF; reject read errors and zero-byte S_OK; retain actual length and a completeness warning | EOF cannot prove a device did not truncate its own representation |
| Thumbnail | Attempt WPD_RESOURCE_THUMBNAIL per object; missing/read/decode failure shows placeholder | No fallback to full media; physical pending |
| Live Photos | Independently exposed photo/video objects can both be exported; optional same-stem companions in same folder | Name matching is not a reliable relationship; paired display unavailable |
| Native albums | WPD album references where exposed; read-only Apple backup Photos catalog otherwise | Fixture-tested catalog parsing and matching; physical backup validation pending. Tested USB driver exposes no memberships. |
| Conversion | No conversion action | Unavailable; roadmap |
| iPad | Same adapter, no assumption of parity | Unverified until physical iPad test |

Export reports retain expected_size (null for unknown), actual bytes, completeness, hash, reason and SAMPLE flag. Unknown-size successful transfers explicitly warn that source completeness remains unverified, including on subsequent Already copied results. SHA-256 establishes copy fidelity to the Windows-exposed stream, not to a device original. An upstream iOS conversion cannot be detected from a copy hash.

An empty Windows query is inconclusive: it does not distinguish missing Apple support, locked/untrusted hardware, a bad cable, a disconnected device or other access problems. Unlock and approve Trust/Allow on the device yourself. Apple software must be installed separately.

References: [Microsoft WPD resource streams](https://learn.microsoft.com/en-us/windows/win32/api/portabledeviceapi/nf-portabledeviceapi-iportabledeviceresources-getstream), [Microsoft COM stream EOF semantics](https://learn.microsoft.com/en-us/windows/win32/api/objidl/nf-objidl-isequentialstream-read), [Windows Rust 0.62.2 bindings](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/Devices/PortableDevices/struct.IPortableDeviceResources.html).
