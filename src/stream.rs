//! Validate resource boundaries without mistaking a stalled stream for success.
/// Stream metadata is current; object/listing sizes may describe a different rendition.
pub fn resource_size(
    stat: Option<u64>,
    resource: Option<u64>,
    listing: Option<u64>,
) -> Option<u64> {
    stat.filter(|n| *n > 0)
        .or(resource.filter(|n| *n > 0))
        .or(listing)
}
use std::io;
/// Honour the driver's transfer size, including sizes smaller than a page.
pub fn buffer_size(optimal: u32) -> io::Result<usize> {
    match optimal {
        0 => Ok(64 * 1024),
        1..=16_777_216 => Ok(optimal as usize),
        _ => Err(io::Error::other(
            "The device requested an unsupported transfer buffer size.",
        )),
    }
}
pub fn complete(
    received: u64,
    expected: Option<u64>,
    clean_end: bool,
    count: usize,
) -> io::Result<bool> {
    if expected.is_some_and(|n| received > n) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Device stream exceeds the reported resource size. Refresh and retry.",
        ));
    }
    if clean_end && expected.is_some_and(|n| received < n) {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Device returned an incomplete file. Unlock, reconnect and retry.",
        ));
    }
    let done = clean_end || expected == Some(received);
    if count == 0 && !done {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "The device stopped sending before the file was complete. Unlock it, keep it awake and reconnect. Download iCloud-only originals to the device first."));
    }
    Ok(done)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opened_stream_size_wins_over_stale_resource_and_listing() {
        assert_eq!(resource_size(Some(80), Some(100), Some(120)), Some(80));
        assert_eq!(resource_size(Some(180), Some(100), Some(120)), Some(180));
        assert_eq!(resource_size(Some(0), Some(100), Some(120)), Some(100));
        assert_eq!(resource_size(None, None, Some(120)), Some(120));
        assert_eq!(resource_size(None, None, None), None);
    }
    #[test]
    fn driver_buffer_size_is_not_silently_changed() {
        assert_eq!(buffer_size(512).unwrap(), 512);
        assert_eq!(buffer_size(262144).unwrap(), 262144);
        assert_eq!(buffer_size(0).unwrap(), 65536);
        assert!(buffer_size(u32::MAX).is_err());
    }
    #[test]
    fn known_boundary_needs_no_extra_read() {
        assert!(complete(828000, Some(828000), false, 4096).unwrap());
    }
    #[test]
    fn unknown_zero_is_not_success() {
        assert!(complete(0, None, false, 0).is_err());
    }
    #[test]
    fn short_or_oversized_stream_is_rejected() {
        assert!(complete(50, Some(100), true, 50).is_err());
        assert!(complete(101, Some(100), false, 101).is_err());
        assert!(!complete(50, Some(100), false, 50).unwrap());
    }
}
#[cfg(all(test, windows))]
mod read_size_tests {
    #[test]
    fn device_reads_are_batched_into_large_blocks() {
        use crate::source::platform::read_size;
        // Whole multiples of the driver's recommendation, about 4 MB.
        assert_eq!(read_size(262_144).unwrap(), 4 * 1024 * 1024);
        assert_eq!(read_size(100_000).unwrap() % 100_000, 0);
        assert!(read_size(100_000).unwrap() >= 4_000_000);
        assert_eq!(read_size(8 * 1024 * 1024).unwrap(), 8 * 1024 * 1024);
        assert!(read_size(u32::MAX).is_err());
    }
}
#[cfg(test)]
mod mp4_tests {
    use crate::source::box_header;
    #[test]
    fn parses_quicktime_box_headers() {
        let mut b = 24u32.to_be_bytes().to_vec();
        b.extend_from_slice(b"ftyp");
        assert_eq!(box_header(&b, 1000), Some((*b"ftyp", 24)));
        // 64-bit size
        let mut big = 1u32.to_be_bytes().to_vec();
        big.extend_from_slice(b"mdat");
        big.extend_from_slice(&500u64.to_be_bytes());
        assert_eq!(box_header(&big, 1000), Some((*b"mdat", 500)));
        // Runs past the file or is garbage
        assert_eq!(box_header(&big, 100), None);
        assert_eq!(box_header(&[0, 0, 0, 4, 1, 2, 3, 4], 100), None);
        // Size 0 means "to the end of the file"
        let mut tail = 0u32.to_be_bytes().to_vec();
        tail.extend_from_slice(b"moov");
        assert_eq!(box_header(&tail, 77), Some((*b"moov", 77)));
    }
}
