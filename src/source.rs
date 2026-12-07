use crate::model::{kind, Device, Media, Source};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
#[cfg(windows)]
#[path = "wpd.rs"]
pub(crate) mod platform;
pub fn devices() -> Result<Vec<Device>, String> {
    #[cfg(windows)]
    {
        platform::devices()
    }
    #[cfg(not(windows))]
    {
        Err("USB discovery requires Windows 11.".into())
    }
}
#[derive(Clone, Default)]
pub struct ScanProgress {
    pub found: usize,
    pub checked: usize,
    pub folders: usize,
    pub current: String,
}
pub fn device_media(device: &Device, cancel: &Arc<AtomicBool>) -> Result<Vec<Media>, String> {
    device_media_progress(device, cancel, &mut |_| {})
}
pub fn device_media_progress(
    device: &Device,
    cancel: &Arc<AtomicBool>,
    progress: &mut impl FnMut(ScanProgress),
) -> Result<Vec<Media>, String> {
    #[cfg(windows)]
    {
        platform::media(device, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (device, cancel, progress);
        Err("Windows is required.".into())
    }
}
pub fn open(media: &Media) -> io::Result<Box<dyn Read>> {
    open_sized(media).map(|(reader, _)| reader)
}
/// Read the current resource size from the opened USB stream, rather than a stale listing.
/// Local files retain the listing boundary so files changed during export are rejected.
pub fn open_sized(media: &Media) -> io::Result<(Box<dyn Read>, Option<u64>)> {
    match &media.source {
        Source::Local(path) => Ok((Box::new(fs::File::open(path)?), media.size)),
        Source::Wpd {
            device,
            object,
            persistent,
        } => {
            #[cfg(windows)]
            {
                platform::open_sized(device, object, persistent.as_deref(), false, media.size)
            }
            #[cfg(not(windows))]
            {
                let _ = (device, object, persistent);
                Err(io::Error::other("Windows is required."))
            }
        }
    }
}
/// Some iPhone drivers open a thumbnail stream that never sends data (observed on
/// hardware, 1 Dec 2026: 18 of 18 files). After a few misses with no success on a
/// device, stop asking it and go straight to the local decode.
pub mod thumbs {
    use std::{collections::HashMap, sync::Mutex};
    const GIVE_UP_AFTER: u32 = 4;
    static STATS: Mutex<Option<HashMap<String, (u32, u32)>>> = Mutex::new(None);
    pub fn worth_trying(device: &str) -> bool {
        let guard = STATS.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .and_then(|m| m.get(device))
            .is_none_or(|(ok, failed)| *ok > 0 || *failed < GIVE_UP_AFTER)
    }
    pub fn record(device: &str, ok: bool) {
        let mut guard = STATS.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .get_or_insert_with(HashMap::new)
            .entry(device.to_string())
            .or_default();
        if ok {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
    }
    /// Forget a device's history (it was reconnected or the driver changed).
    #[allow(dead_code)] // Used by tests.
    pub fn forget(device: &str) {
        let mut guard = STATS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = guard.as_mut() {
            m.remove(device);
        }
    }
    #[cfg(test)]
    mod tests {
        #[test]
        fn gives_up_only_without_any_success() {
            super::forget("t1");
            for _ in 0..super::GIVE_UP_AFTER {
                assert!(super::worth_trying("t1"));
                super::record("t1", false);
            }
            assert!(!super::worth_trying("t1"));
            super::forget("t2");
            super::record("t2", true);
            for _ in 0..10 {
                super::record("t2", false);
            }
            assert!(super::worth_trying("t2"));
        }
    }
}
pub fn thumbnail(media: &Media) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 24 * 1024 * 1024;
    fn read(reader: Box<dyn Read>) -> Result<Vec<u8>, String> {
        let mut data = Vec::new();
        reader
            .take(LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() as u64 > LIMIT {
            return Err("Preview exceeds the 24 MB limit. Export the original to view it.".into());
        }
        if data.is_empty() {
            return Err("The device returned an empty thumbnail.".into());
        }
        Ok(data)
    }
    match &media.source {
        Source::Local(_) => read(open(media).map_err(|e| e.to_string())?),
        Source::Wpd {
            device,
            object,
            persistent,
        } => {
            #[cfg(windows)]
            {
                // Prefer the lightweight device resource. The preview worker owns
                // the bounded automatic-poster fallback when this resource is absent.
                if !thumbs::worth_trying(device) {
                    return Err("This device does not provide thumbnails.".into());
                }
                let result = platform::open(device, object, persistent.as_deref(), true)
                    .map_err(|e| e.to_string())
                    .and_then(read);
                thumbs::record(device, result.is_ok());
                result
            }
            #[cfg(not(windows))]
            {
                let _ = (device, object, persistent);
                Err("Windows is required.".into())
            }
        }
    }
}
#[allow(dead_code)] // Used by tests.
pub fn local_media(
    root: &Path,
    sample: bool,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<Media>, String> {
    local_media_progress(root, sample, cancel, &mut |_| {})
}
pub fn local_media_progress(
    root: &Path,
    sample: bool,
    cancel: &Arc<AtomicBool>,
    progress: &mut impl FnMut(ScanProgress),
) -> Result<Vec<Media>, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut checked = 0;
    let mut dirs = vec![root.clone()];
    let mut items = Vec::new();
    while let Some(dir) = dirs.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Browsing cancelled.".into());
        }
        progress(ScanProgress {
            found: items.len(),
            checked,
            folders: dirs.len() + 1,
            current: dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        });
        for entry in
            fs::read_dir(&dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?
        {
            if cancel.load(Ordering::Relaxed) {
                return Err("Browsing cancelled.".into());
            }
            checked += 1;
            if checked % 32 == 0 {
                progress(ScanProgress {
                    found: items.len(),
                    checked,
                    folders: dirs.len(),
                    current: dir
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                });
            }
            let entry = entry.map_err(|e| e.to_string())?;
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() {
                dirs.push(entry.path());
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(kind) = kind(&name) {
                let path = entry.path();
                let folder = dir
                    .strip_prefix(&root)
                    .unwrap_or(&dir)
                    .to_string_lossy()
                    .into_owned();
                items.push(Media {
                    key: format!("local:{}", path.display()),
                    source: Source::Local(path),
                    name,
                    folder: if folder.is_empty() {
                        "Root folder".into()
                    } else {
                        folder.clone()
                    },
                    size: Some(entry.metadata().map_err(|e| e.to_string())?.len()),
                    kind,
                    sample,
                    albums: if sample {
                        vec![folder.clone()]
                    } else {
                        Vec::new()
                    },
                    captured: None,
                    device_created: None,
                    modified: entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs()),
                });
            }
            if items.len() > 100_000 {
                return Err("More than 100,000 files. Choose a smaller folder.".into());
            }
        }
    }
    items.sort_by(|a, b| a.folder.cmp(&b.folder).then(a.name.cmp(&b.name)));
    Ok(items)
}

// Decode the actual photo when Explorer has no cached thumbnail (GIF/BMP/TIFF,
// and HEIF/RAW when their Windows codec is installed). Videos decode their first
// frame with Media Foundation, then fall back to Explorer's poster.
pub fn local_poster(media: &Media, max: u32) -> Result<eframe::egui::ColorImage, String> {
    if media.kind == crate::model::Kind::Photo {
        thumbnail(media)
            .and_then(|data| crate::ui::decode(data, max))
            .or_else(|_| windows_image(media, max))
            .or_else(|_| shell_thumbnail(media))
    } else {
        let Source::Local(path) = &media.source else {
            return Err("A local copy is required.".into());
        };
        video_frame(path, max).or_else(|e| shell_thumbnail(media).map_err(|_| e))
    }
}

/// Read part of a device file (see `wpd::read_range`).
pub fn read_range(media: &Media, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    match &media.source {
        Source::Local(path) => {
            use std::io::{Seek, SeekFrom};
            let mut f = fs::File::open(path)?;
            f.seek(SeekFrom::Start(offset))?;
            let mut data = Vec::new();
            f.take(len as u64).read_to_end(&mut data)?;
            Ok(data)
        }
        Source::Wpd {
            device,
            object,
            persistent,
        } => {
            #[cfg(windows)]
            {
                platform::read_range(device, object, persistent.as_deref(), offset, len)
            }
            #[cfg(not(windows))]
            {
                let _ = (device, object, persistent, offset, len);
                Err(io::Error::other("Windows is required."))
            }
        }
    }
}

/// Parse one QuickTime/MP4 box header: (name, total size). `remaining` is the number
/// of file bytes from this header to the end of the file (for size 0 = "to end").
pub fn box_header(bytes: &[u8], remaining: u64) -> Option<([u8; 4], u64)> {
    if bytes.len() < 8 {
        return None;
    }
    let mut size = u32::from_be_bytes(bytes[0..4].try_into().ok()?) as u64;
    let name: [u8; 4] = bytes[4..8].try_into().ok()?;
    if size == 1 {
        size = u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?);
    } else if size == 0 {
        size = remaining;
    }
    (size >= 8 && size <= remaining && name.iter().all(|c| c.is_ascii_graphic()))
        .then_some((name, size))
}
#[cfg(windows)]
pub fn video_frame(path: &Path, max: u32) -> Result<eframe::egui::ColorImage, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{core::PCWSTR, Win32::Media::MediaFoundation::*, Win32::System::Com::*};
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let result = (|| -> windows::core::Result<(usize, usize, Vec<u8>, u32)> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            struct Com;
            impl Drop for Com {
                fn drop(&mut self) {
                    unsafe {
                        let _ = MFShutdown();
                        CoUninitialize();
                    }
                }
            }
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let _com = Com;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2)?;
            let attributes = attributes.ok_or_else(windows::core::Error::empty)?;
            attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), &attributes)?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(stream, true)?;
            let rotation = reader
                .GetNativeMediaType(stream, 0)
                .and_then(|t| t.GetUINT32(&MF_MT_VIDEO_ROTATION))
                .unwrap_or(0);
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &wanted)?;
            let current = reader.GetCurrentMediaType(stream)?;
            let frame = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((frame >> 32) as usize, (frame & 0xffff_ffff) as usize);
            if width == 0 || height == 0 || width > 16384 || height > 16384 {
                return Err(windows::core::Error::empty());
            }
            let stride = current
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|s| s as i32)
                .unwrap_or(width as i32 * 4);
            for _ in 0..60 {
                let mut flags = 0u32;
                let mut sample = None;
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut data = std::ptr::null_mut();
                let mut length = 0u32;
                buffer.Lock(&mut data, None, Some(&mut length))?;
                let row = stride.unsigned_abs() as usize;
                let mut rgba = vec![0u8; width * height * 4];
                if !data.is_null() && length as usize >= row * height && row >= width * 4 {
                    let bytes = std::slice::from_raw_parts(data, length as usize);
                    for y in 0..height {
                        let src = if stride < 0 { height - 1 - y } else { y } * row;
                        for x in 0..width {
                            let p = &bytes[src + x * 4..src + x * 4 + 4];
                            let o = (y * width + x) * 4;
                            rgba[o..o + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
                        }
                    }
                    let _ = buffer.Unlock();
                    return Ok((width, height, rgba, rotation));
                }
                let _ = buffer.Unlock();
            }
            Err(windows::core::Error::empty())
        }
    })();
    let (width, height, rgba, rotation) = result.map_err(|e| {
        format!("Windows could not decode this video's first frame ({e}). Install the HEVC Video Extensions or export the original.")
    })?;
    let mut image = image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or("Invalid video frame.")?;
    image = match rotation {
        90 => image::imageops::rotate90(&image),
        180 => image::imageops::rotate180(&image),
        270 => image::imageops::rotate270(&image),
        _ => image,
    };
    let image = image::DynamicImage::ImageRgba8(image)
        .thumbnail(max, max)
        .to_rgba8();
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}
#[cfg(not(windows))]
pub fn video_frame(_: &Path, _: u32) -> Result<eframe::egui::ColorImage, String> {
    Err("Video decoding requires Windows.".into())
}

/// Create an empty sparse file of `size` bytes (unwritten ranges take no disk space).
#[cfg(windows)]
pub fn sparse_file(path: &Path, size: u64) -> io::Result<fs::File> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE, System::Ioctl::FSCTL_SET_SPARSE, System::IO::DeviceIoControl,
    };
    let file = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(path)?;
    unsafe {
        let mut returned = 0u32;
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            None,
            0,
            None,
            0,
            Some(&mut returned),
            None,
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
    }
    file.set_len(size)?;
    Ok(file)
}
#[cfg(not(windows))]
pub fn sparse_file(path: &Path, size: u64) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(path)?;
    file.set_len(size)?;
    Ok(file)
}
#[cfg(windows)]
fn windows_image(media: &Media, max: u32) -> Result<eframe::egui::ColorImage, String> {
    windows_image_mode(media, max, false)
}
#[cfg(windows)]
fn windows_image_mode(
    media: &Media,
    max: u32,
    full: bool,
) -> Result<eframe::egui::ColorImage, String> {
    let Source::Local(path) = &media.source else {
        return Err("A local image is required.".into());
    };
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::{Foundation::GENERIC_READ, Graphics::Imaging::*, System::Com::*},
    };
    let result = (|| -> windows::core::Result<eframe::egui::ColorImage> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            struct Com;
            impl Drop for Com {
                fn drop(&mut self) {
                    unsafe {
                        CoUninitialize();
                    }
                }
            }
            let _com = Com;
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let decoder = factory.CreateDecoderFromFilename(
                PCWSTR(name.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            if width == 0 || height == 0 || width > 20000 || height > 20000 {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x80070057u32 as i32,
                )));
            }
            if full && u64::from(width) * u64::from(height) > 60_000_000 {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x8007000Eu32 as i32,
                )));
            }
            let scale = if full {
                1.0
            } else {
                (max.clamp(1, 2048) as f64 / width.max(height) as f64).min(1.)
            };
            let width = (width as f64 * scale).round().max(1.) as u32;
            let height = (height as f64 * scale).round().max(1.) as u32;
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.,
                WICBitmapPaletteTypeCustom,
            )?;
            let mut pixels = vec![0; (width * height * 4) as usize];
            converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
            Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
                [width as usize, height as usize],
                &pixels,
            ))
        }
    })();
    result.map_err(|e| format!("Windows could not decode this image ({e}). Install a compatible Windows image codec or export the file to view it."))
}
#[cfg(not(windows))]
fn windows_image(_: &Media, _: u32) -> Result<eframe::egui::ColorImage, String> {
    Err("Windows image decoder unavailable.".into())
}

#[cfg(windows)]
pub fn shell_thumbnail(media: &Media) -> Result<eframe::egui::ColorImage, String> {
    if matches!(media.source, Source::Wpd { .. }) {
        return Err("No device poster is available. Selected media prepare automatically within preview limits; use Play for a large video.".into());
    }
    let Source::Local(path) = &media.source else {
        unreachable!()
    };
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::{Foundation::SIZE, Graphics::Gdi::*, System::Com::*, UI::Shell::*},
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _com = Com;
        let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).map_err(|e| e.to_string())?;
        let bitmap = factory
            .GetImage(
                SIZE { cx: 512, cy: 512 },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
            .map_err(|e| e.to_string())?;
        struct Bitmap(HBITMAP);
        impl Drop for Bitmap {
            fn drop(&mut self) {
                unsafe {
                    let _ = DeleteObject(self.0.into());
                }
            }
        }
        let _bitmap = Bitmap(bitmap);
        let mut info = BITMAP::default();
        if GetObjectW(
            bitmap.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut info as *mut BITMAP).cast()),
        ) == 0
        {
            return Err("Windows thumbnail is unreadable.".into());
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
            return Err("Invalid Windows thumbnail size.".into());
        }
        let dc = CreateCompatibleDC(None);
        struct Dc(HDC);
        impl Drop for Dc {
            fn drop(&mut self) {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
        let _dc = Dc(dc);
        let mut header = BITMAPINFO::default();
        header.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        header.bmiHeader.biWidth = w;
        header.bmiHeader.biHeight = -h;
        header.bmiHeader.biPlanes = 1;
        header.bmiHeader.biBitCount = 32;
        header.bmiHeader.biCompression = BI_RGB.0;
        let mut data = vec![0u8; (w * h * 4) as usize];
        if GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(data.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        ) == 0
        {
            return Err("Cannot decode Windows thumbnail.".into());
        }
        for pixel in data.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
            [w as usize, h as usize],
            &data,
        ))
    }
}
#[cfg(not(windows))]
pub fn shell_thumbnail(_: &Media) -> Result<eframe::egui::ColorImage, String> {
    Err("Windows thumbnail unavailable.".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn windows_decoder_handles_bmp_without_an_explorer_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.bmp");
        // 2 x 1, 24-bit BMP with padded BGR pixels (red, green).
        let mut bmp = vec![0u8; 62];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&62u32.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[34..38].copy_from_slice(&8u32.to_le_bytes());
        bmp[54..60].copy_from_slice(&[0, 0, 255, 0, 255, 0]);
        fs::write(&path, &bmp).unwrap();
        let media = Media {
            key: "bmp-fixture".into(),
            source: Source::Local(path.clone()),
            name: "photo.bmp".into(),
            folder: String::new(),
            size: Some(62),
            kind: crate::model::Kind::Photo,
            sample: true,
            albums: vec![],
            modified: None,
            captured: None,
            device_created: None,
        };
        let image = windows_image(&media, 512).unwrap();
        assert_eq!(image.size, [2, 1]);
        assert_eq!(image.pixels[0].to_array(), [255, 0, 0, 255]);
        assert_eq!(image.pixels[1].to_array(), [0, 255, 0, 255]);
        assert_eq!(fs::read(path).unwrap(), bmp);
    }
}

/// Full pixels from WIC; conversion must never silently export a preview.
pub fn full_image(media: &Media) -> Result<eframe::egui::ColorImage, String> {
    #[cfg(windows)]
    {
        windows_image_mode(media, 20000, true)
    }
    #[cfg(not(windows))]
    {
        let _ = media;
        Err("Windows WIC is required for HEIC conversion.".into())
    }
}
