//! Read-only Windows Portable Devices adapter. All COM objects stay on their creating worker.
//! No device write, delete, pairing bypass, backup, sync or restore API is called.
use crate::model::{kind, Device, Media, Source};
use std::{
    collections::{HashSet, VecDeque},
    io::{self, Read},
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Devices::PortableDevices::*,
        Foundation::PROPERTYKEY,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream,
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
        },
    },
};

struct Apartment;
impl Apartment {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
unsafe fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0.cast()));
    s
}
unsafe fn property(v: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<String> {
    v.GetStringValue(key)
        .ok()
        .map(|p| take_string(p))
        .filter(|s| !s.is_empty())
}
unsafe fn timestamp(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<u64> {
    use windows::Win32::System::{
        Com::StructuredStorage::{PropVariantClear, PropVariantToFileTime},
        Variant::PSTF_UTC,
    };
    let mut v = values.GetValue(key).ok()?;
    let time = PropVariantToFileTime(&v, PSTF_UTC).ok();
    let _ = PropVariantClear(&mut v);
    time.and_then(|t| {
        (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64).checked_sub(116444736000000000)
    })
    .map(|t| t / 10000000)
}
fn access_error(e: impl std::fmt::Display) -> String {
    format!("Windows could not read this device ({e}). Unlock it, accept Trust/Allow if shown, and reconnect. Check Apple Devices and the Apple USB driver. This error alone does not confirm whether it is locked or untrusted.")
}
unsafe fn connect(id: &str) -> windows::core::Result<IPortableDevice> {
    let device: IPortableDevice = CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
    let client: IPortableDeviceValues =
        CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
    client.SetStringValue(&WPD_CLIENT_NAME, windows::core::w!("Stillport"))?;
    // GENERIC_READ, never a write-capable session.
    client.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, 0x80000000)?;
    let id = wide(id);
    device.Open(PCWSTR(id.as_ptr()), &client)?;
    Ok(device)
}
pub fn devices() -> Result<Vec<Device>, String> {
    let _transport = DEVICE_STREAM_LOCK
        .lock()
        .map_err(|_| "Device transport is unavailable. Restart the app.".to_string())?;
    let _com = Apartment::new().map_err(access_error)?;
    unsafe {
        let manager: IPortableDeviceManager =
            CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)
                .map_err(access_error)?;
        manager.RefreshDeviceList().map_err(access_error)?;
        let mut count = 0;
        manager
            .GetDevices(ptr::null_mut(), &mut count)
            .map_err(access_error)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        if count > 1024 {
            return Err("Windows returned an unreasonable device count.".into());
        }
        let mut ids = vec![PWSTR::null(); count as usize];
        // Free even entries filled before an enumeration error.
        let result = manager.GetDevices(ids.as_mut_ptr(), &mut count);
        let ids: Vec<String> = ids.into_iter().map(|p| take_string(p)).collect();
        result.map_err(access_error)?;
        let mut devices = Vec::new();
        for id in ids.into_iter().filter(|s| !s.is_empty()) {
            let id_w = wide(&id);
            let p = PCWSTR(id_w.as_ptr());
            let mut name = vec![0u16; 1024];
            let mut n = name.len() as u32;
            let got_name = manager
                .GetDeviceFriendlyName(p, PWSTR(name.as_mut_ptr()), &mut n)
                .is_ok();
            let name = if got_name {
                String::from_utf16_lossy(
                    &name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())],
                )
            } else {
                "Apple portable device".into()
            };
            let mut maker = vec![0u16; 1024];
            let mut n = maker.len() as u32;
            let got_maker = manager
                .GetDeviceManufacturer(p, PWSTR(maker.as_mut_ptr()), &mut n)
                .is_ok();
            let manufacturer = if got_maker {
                String::from_utf16_lossy(
                    &maker[..maker.iter().position(|c| *c == 0).unwrap_or(maker.len())],
                )
            } else {
                String::new()
            };
            let upper = id.to_ascii_uppercase();
            if upper.contains("VID_05AC")
                || (upper.contains("USB") && manufacturer.to_ascii_lowercase().contains("apple"))
            {
                devices.push(Device {
                    id,
                    name,
                    manufacturer,
                });
            }
        }
        Ok(devices)
    }
}
pub fn media(
    device: &Device,
    cancel: &Arc<AtomicBool>,
    progress: &mut impl FnMut(super::ScanProgress),
) -> Result<Vec<Media>, String> {
    let _transport = DEVICE_STREAM_LOCK
        .lock()
        .map_err(|_| "Device transport is unavailable. Restart the app.".to_string())?;
    let _com = Apartment::new().map_err(access_error)?;
    unsafe {
        let dev = connect(&device.id).map_err(access_error)?;
        let content = dev.Content().map_err(access_error)?;
        let props = content.Properties().map_err(access_error)?;
        // Ask only for gallery metadata, not every property the USB driver exposes.
        let keys: IPortableDeviceKeyCollection =
            CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)
                .map_err(access_error)?;
        for key in [
            WPD_OBJECT_ORIGINAL_FILE_NAME,
            WPD_OBJECT_NAME,
            WPD_OBJECT_CONTENT_TYPE,
            WPD_OBJECT_PERSISTENT_UNIQUE_ID,
            WPD_OBJECT_SIZE,
            WPD_OBJECT_DATE_CREATED,
            WPD_OBJECT_DATE_MODIFIED,
            WPD_OBJECT_DATE_AUTHORED,
            WPD_OBJECT_REFERENCES,
        ] {
            keys.Add(&key).map_err(access_error)?;
        }
        let mut checked = 0;
        let mut queue = VecDeque::from([("DEVICE".to_string(), String::new(), 0usize)]);
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        let mut album_refs: Vec<(String, Vec<String>)> = Vec::new();
        while let Some((parent, folder, depth)) = queue.pop_front() {
            if cancel.load(Ordering::Relaxed) {
                let _ = content.Cancel();
                return Err("Browsing cancelled.".into());
            }
            if !seen.insert(parent.clone()) {
                continue;
            }
            if seen.len() > 100_000 || depth > 24 {
                return Err("Device tree exceeds the safe browsing limit. No complete listing is available.".into());
            }
            progress(super::ScanProgress {
                found: items.len(),
                checked,
                folders: queue.len() + 1,
                current: folder.clone(),
            });
            let pw = wide(&parent);
            let enumerator = content
                .EnumObjects(0, PCWSTR(pw.as_ptr()), None)
                .map_err(access_error)?;
            loop {
                let mut batch = [PWSTR::null(); 32];
                let mut fetched = 0;
                let hr = enumerator.Next(&mut batch, &mut fetched);
                let ids: Vec<String> = batch
                    .into_iter()
                    .map(|p| take_string(p))
                    .filter(|s| !s.is_empty())
                    .collect();
                hr.ok().map_err(access_error)?;
                if fetched == 0 {
                    break;
                }
                for object in ids {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = content.Cancel();
                        return Err("Browsing cancelled.".into());
                    }
                    checked += 1;
                    if checked % 16 == 0 {
                        progress(super::ScanProgress {
                            found: items.len(),
                            checked,
                            folders: queue.len(),
                            current: folder.clone(),
                        });
                    }
                    let ow = wide(&object);
                    let values = props
                        .GetValues(PCWSTR(ow.as_ptr()), &keys)
                        .map_err(access_error)?;
                    let name = property(&values, &WPD_OBJECT_ORIGINAL_FILE_NAME)
                        .or_else(|| property(&values, &WPD_OBJECT_NAME))
                        .unwrap_or_else(|| "Unnamed object".into());
                    let content_type = values.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).ok();
                    if [
                        Some(WPD_CONTENT_TYPE_IMAGE_ALBUM),
                        Some(WPD_CONTENT_TYPE_VIDEO_ALBUM),
                        Some(WPD_CONTENT_TYPE_MIXED_CONTENT_ALBUM),
                    ]
                    .contains(&content_type)
                    {
                        let mut refs = Vec::new();
                        if let Ok(values) = values
                            .GetIPortableDevicePropVariantCollectionValue(&WPD_OBJECT_REFERENCES)
                        {
                            let mut count = 0u32;
                            values.GetCount(&mut count).map_err(access_error)?;
                            for i in 0..count.min(100_000) {
                                let mut v=windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
                                if values.GetAt(i, &mut v).is_ok() {
                                    if let Ok(text) = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&v) {
                                        refs.push(take_string(text));
                                    }
                                    let _ = windows::Win32::System::Com::StructuredStorage::PropVariantClear(&mut v);
                                }
                            }
                        }
                        album_refs.push((name, refs));
                    } else if content_type == Some(WPD_CONTENT_TYPE_FOLDER)
                        || content_type == Some(WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT)
                    {
                        let path = if folder.is_empty() {
                            name
                        } else {
                            format!("{folder}/{name}")
                        };
                        queue.push_back((object, path, depth + 1));
                    } else if let Some(kind) = kind(&name) {
                        let persistent = property(&values, &WPD_OBJECT_PERSISTENT_UNIQUE_ID);
                        let size = values.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).ok();
                        items.push(Media {
                            key: format!(
                                "wpd:{}:{}",
                                device.id,
                                persistent.as_deref().unwrap_or(&object)
                            ),
                            source: Source::Wpd {
                                device: device.id.clone(),
                                object,
                                persistent,
                            },
                            name,
                            folder: folder.clone(),
                            size,
                            kind,
                            sample: false,
                            albums: Vec::new(),
                            modified: timestamp(&values, &WPD_OBJECT_DATE_CREATED)
                                .or_else(|| timestamp(&values, &WPD_OBJECT_DATE_MODIFIED)),
                            captured: timestamp(&values, &WPD_OBJECT_DATE_AUTHORED),
                            device_created: timestamp(&values, &WPD_OBJECT_DATE_CREATED),
                        });
                    }
                }
            }
        }
        for (name, refs) in album_refs {
            let refs: HashSet<_> = refs.into_iter().collect();
            for item in &mut items {
                if let Source::Wpd { object, .. } = &item.source {
                    if refs.contains(object) && !item.albums.contains(&name) {
                        item.albums.push(name.clone());
                    }
                }
            }
        }
        items.sort_by(|a, b| a.folder.cmp(&b.folder).then(a.name.cmp(&b.name)));
        Ok(items)
    }
}
// Apple WPD streams share a transport. Keep one reader active so background
// poster work cannot compete with an export or video preparation.
static DEVICE_STREAM_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Diagnostics: the driver's last recommended transfer size and an optional read override.
pub static LAST_OPTIMAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static READ_CHUNK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// One open, read-only WPD connection reused for consecutive files on the same device.
/// Reopening the phone for every file costs USB round trips and, under load, made
/// previews fail intermittently. PortableDeviceFTM objects are free-threaded; a parked
/// MTA thread keeps the apartment alive between callers.
struct Session {
    id: String,
    device: IPortableDevice,
    content: IPortableDeviceContent,
    resources: IPortableDeviceResources,
}
// SAFETY: created with PortableDeviceFTM (free-threaded marshaler) in the MTA, which
// `keep_mta_alive` keeps initialised for the life of the process. Use is serialised by
// DEVICE_STREAM_LOCK and the SESSION mutex.
unsafe impl Send for Session {}
static SESSION: std::sync::Mutex<Option<Session>> = std::sync::Mutex::new(None);
fn keep_mta_alive() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let _ = tx.send(());
            if ok {
                loop {
                    std::thread::park();
                }
            }
        });
        let _ = rx.recv();
    });
}
unsafe fn session(
    id: &str,
    fresh: bool,
) -> io::Result<std::sync::MutexGuard<'static, Option<Session>>> {
    keep_mta_alive();
    let mut slot = SESSION
        .lock()
        .map_err(|_| io::Error::other("Device session stopped unexpectedly. Restart the app."))?;
    if fresh || slot.as_ref().is_some_and(|s| s.id != id) {
        if let Some(old) = slot.take() {
            let _ = old.device.Close();
        }
    }
    if slot.is_none() {
        let device = connect(id).map_err(|e| io::Error::other(access_error(e)))?;
        let content = device
            .Content()
            .map_err(|e| io::Error::other(access_error(e)))?;
        let resources = content
            .Transfer()
            .map_err(|e| io::Error::other(access_error(e)))?;
        *slot = Some(Session {
            id: id.to_string(),
            device,
            content,
            resources,
        });
    }
    Ok(slot)
}
/// Forget the cached connection (after an error, a disconnect or an abandoned stream).
pub fn reset_session() {
    if let Ok(mut slot) = SESSION.lock() {
        if let Some(old) = slot.take() {
            unsafe {
                let _ = old.device.Close();
            }
        }
    }
}
/// Bytes requested per device read. Apple's driver recommends a small transfer size;
/// asking for larger blocks lets it batch USB transactions (the dominant cost of the
/// earlier 5-6 MB/s exports). IStream::Read may always return fewer bytes.
pub fn read_size(optimal: u32) -> io::Result<usize> {
    let chunk = READ_CHUNK.load(Ordering::Relaxed);
    if chunk > 0 {
        return Ok(chunk);
    }
    let optimal = crate::stream::buffer_size(optimal)?;
    let target = 4 * 1024 * 1024;
    Ok(if optimal >= target {
        optimal.min(16 * 1024 * 1024)
    } else {
        // A whole multiple of the driver's recommendation.
        (target / optimal).max(1) * optimal
    })
}
struct DeviceReader {
    stream: IStream,
    device: IPortableDevice,
    eof: bool,
    received: u64,
    expected: Option<u64>,
    buffer: Vec<u8>,
    fallback_device: Option<String>,
    failed: bool,
    buffered: usize,
    position: usize,
    // Fields drop in declaration order, so COM remains initialized until objects are released.
    _apartment: Apartment,
    _stream_guard: std::sync::MutexGuard<'static, ()>,
}
impl Drop for DeviceReader {
    fn drop(&mut self) {
        // End an early/cancelled read before the transport lock lets another transfer
        // start; the cached session is dropped too, so the next file starts clean.
        if !self.eof {
            if let Some(id) = self.fallback_device.as_ref().filter(|_| self.failed) {
                NATIVE_READS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_or_insert_with(HashSet::new)
                    .insert(id.clone());
            }
            unsafe {
                let _ = self.device.Cancel();
            }
            reset_session();
        }
    }
}
impl DeviceReader {
    fn fill(&mut self, target: *mut u8, capacity: usize) -> io::Result<usize> {
        let mut count = 0;
        let hr = unsafe {
            self.stream
                .Read(target.cast(), capacity as u32, Some(&mut count))
        };
        hr.ok().map_err(|e| {
            self.failed = true;
            reset_session();
            io::Error::other(access_error(e))
        })?;
        if count as usize > capacity {
            self.failed = true;
            return Err(io::Error::other("Invalid device byte count."));
        }
        self.received += count as u64;
        self.eof = crate::stream::complete(
            self.received,
            self.expected,
            hr == windows::Win32::Foundation::S_FALSE,
            count as usize,
        )
        .inspect_err(|_| {
            self.failed = true;
        })?;
        Ok(count as usize)
    }
}
impl Read for DeviceReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if self.position == self.buffered {
            if self.eof {
                return Ok(0);
            }
            // Large caller buffers receive device data directly, without a copy.
            if buffer.len() >= self.buffer.len() {
                let cap = buffer.len().min(self.buffer.len());
                return self.fill(buffer.as_mut_ptr(), cap);
            }
            let (ptr, cap) = (self.buffer.as_mut_ptr(), self.buffer.len());
            self.buffered = self.fill(ptr, cap)?;
            self.position = 0;
        }
        let n = buffer.len().min(self.buffered - self.position);
        buffer[..n].copy_from_slice(&self.buffer[self.position..self.position + n]);
        self.position += n;
        Ok(n)
    }
}
// Object IDs belong to the session that enumerated them. Resolve the saved PUID
// on every newly opened connection, including thumbnail and export retries.
unsafe fn current_object(
    content: &IPortableDeviceContent,
    previous: &str,
    persistent: Option<&str>,
) -> io::Result<String> {
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc, PROPVARIANT,
    };
    let persistent = persistent.ok_or_else(|| io::Error::other("The device did not supply a stable file identifier. Refresh the media listing before retrying."))?;
    let mapped = (|| -> windows::core::Result<String> {
        let values: IPortableDeviceValues =
            CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)?;
        let value = wide(persistent);
        values.SetStringValue(&WPD_OBJECT_PERSISTENT_UNIQUE_ID, PCWSTR(value.as_ptr()))?;
        let mut value = values.GetValue(&WPD_OBJECT_PERSISTENT_UNIQUE_ID)?;
        let ids: IPortableDevicePropVariantCollection = CoCreateInstance(
            &PortableDevicePropVariantCollection,
            None,
            CLSCTX_INPROC_SERVER,
        )?;
        let added = ids.Add(&value);
        let _ = PropVariantClear(&mut value);
        added?;
        let mapped = content.GetObjectIDsFromPersistentUniqueIDs(&ids)?;
        let mut value = PROPVARIANT::default();
        let result = mapped
            .GetAt(0, &mut value)
            .and_then(|_| PropVariantToStringAlloc(&value))
            .map(|p| take_string(p));
        let _ = PropVariantClear(&mut value);
        result
    })();
    // Drivers that omit the mapping command may still use stable object IDs.
    // Only reuse one after confirming its persistent identity in this session.
    let candidate = mapped
        .as_ref()
        .ok()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .unwrap_or(previous);
    let id = wide(candidate);
    let keys: IPortableDeviceKeyCollection =
        CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| io::Error::other(access_error(e)))?;
    keys.Add(&WPD_OBJECT_PERSISTENT_UNIQUE_ID)
        .map_err(|e| io::Error::other(access_error(e)))?;
    let values = content
        .Properties()
        .and_then(|p| p.GetValues(PCWSTR(id.as_ptr()), &keys))
        .map_err(|e| {
            io::Error::other(format!(
                "Cannot resolve this file in the current device session: {}",
                access_error(e)
            ))
        })?;
    if property(&values, &WPD_OBJECT_PERSISTENT_UNIQUE_ID).as_deref() != Some(persistent) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "This file changed or is no longer available in the current device session. Refresh the media listing and retry."));
    }
    Ok(candidate.to_string())
}
pub fn open(
    id: &str,
    object: &str,
    persistent: Option<&str>,
    thumbnail: bool,
) -> io::Result<Box<dyn Read>> {
    open_sized(id, object, persistent, thumbnail, None).map(|(reader, _)| reader)
}
// After a failed/abandoned original, retry using the driver's own buffer size.
static NATIVE_READS: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);
pub fn open_sized(
    id: &str,
    object: &str,
    persistent: Option<&str>,
    thumbnail: bool,
    listing: Option<u64>,
) -> io::Result<(Box<dyn Read>, Option<u64>)> {
    let stream_guard = DEVICE_STREAM_LOCK.lock().map_err(|_| {
        io::Error::other("Device reader stopped unexpectedly. Restart the app and reconnect.")
    })?;
    let apartment = Apartment::new().map_err(|e| io::Error::other(access_error(e)))?;
    // Reuse the open connection; on failure retry once on a fresh one (the phone may
    // have been relocked or replugged, or the cached session may have gone stale).
    let mut last = None;
    for fresh in [false, true] {
        let native = !thumbnail
            && NATIVE_READS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|ids| ids.contains(id));
        match unsafe { start_stream(id, object, persistent, thumbnail, fresh) } {
            Ok((stream, device, expected, optimal)) => {
                LAST_OPTIMAL.store(optimal, Ordering::Relaxed);
                let size = if native {
                    crate::stream::buffer_size(optimal)?
                } else {
                    read_size(optimal)?
                };
                let expected = crate::stream::resource_size(expected, None, listing);
                return Ok((
                    Box::new(DeviceReader {
                        stream,
                        device,
                        eof: expected == Some(0),
                        received: 0,
                        expected,
                        buffer: vec![0; size],
                        fallback_device: (!thumbnail).then(|| id.to_string()),
                        failed: false,
                        buffered: 0,
                        position: 0,
                        _apartment: apartment,
                        _stream_guard: stream_guard,
                    }),
                    expected,
                ));
            }
            Err(e) => {
                let identity = e.kind() == io::ErrorKind::NotFound;
                last = Some(e);
                if identity {
                    break;
                }
            }
        }
    }
    reset_session();
    Err(last.unwrap_or_else(|| io::Error::other("Device stream unavailable.")))
}
unsafe fn start_stream(
    id: &str,
    object: &str,
    persistent: Option<&str>,
    thumbnail: bool,
    fresh: bool,
) -> io::Result<(IStream, IPortableDevice, Option<u64>, u32)> {
    let slot = session(id, fresh)?;
    let s = slot
        .as_ref()
        .ok_or_else(|| io::Error::other("Device session unavailable."))?;
    let object = wide(&current_object(&s.content, object, persistent)?);
    let key = if thumbnail {
        WPD_RESOURCE_THUMBNAIL
    } else {
        WPD_RESOURCE_DEFAULT
    };
    let expected = s
        .resources
        .GetResourceAttributes(PCWSTR(object.as_ptr()), &key)
        .ok()
        .and_then(|v| {
            v.GetUnsignedLargeIntegerValue(&WPD_RESOURCE_ATTRIBUTE_TOTAL_SIZE)
                .ok()
        })
        .or_else(|| {
            if thumbnail {
                None
            } else {
                s.content
                    .Properties()
                    .ok()
                    .and_then(|p| p.GetValues(PCWSTR(object.as_ptr()), None).ok())
                    .and_then(|v| v.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE).ok())
            }
        });
    let mut optimal = 0;
    let mut stream = None;
    s.resources
        .GetStream(PCWSTR(object.as_ptr()), &key, 0, &mut optimal, &mut stream)
        .map_err(|e| io::Error::other(access_error(e)))?;
    let stream = stream.ok_or_else(|| io::Error::other("Windows returned no resource stream."))?;
    let mut stat = windows::Win32::System::Com::STATSTG::default();
    let stat_size = stream
        .Stat(&mut stat, windows::Win32::System::Com::STATFLAG_NONAME)
        .ok()
        .map(|_| stat.cbSize);
    let expected = crate::stream::resource_size(stat_size, expected, None);
    Ok((stream, s.device.clone(), expected, optimal))
}
/// Read up to `len` bytes starting at `offset` of a file's original resource, seeking
/// when the driver supports it. Used to fetch a video's index and first frames without
/// copying the whole file. Fails with `Unsupported` when the stream cannot seek.
pub fn read_range(
    id: &str,
    object: &str,
    persistent: Option<&str>,
    offset: u64,
    len: usize,
) -> io::Result<Vec<u8>> {
    use windows::Win32::System::Com::STREAM_SEEK_SET;
    let _guard = DEVICE_STREAM_LOCK
        .lock()
        .map_err(|_| io::Error::other("Device reader stopped unexpectedly."))?;
    let _apartment = Apartment::new().map_err(|e| io::Error::other(access_error(e)))?;
    let mut last = None;
    for fresh in [false, true] {
        let attempt = unsafe {
            start_stream(id, object, persistent, false, fresh).and_then(|(stream, device, _, _)| {
                if offset > 0 {
                    let mut position = 0u64;
                    if stream
                        .Seek(offset as i64, STREAM_SEEK_SET, Some(&mut position))
                        .is_err()
                        || position != offset
                    {
                        let _ = device.Cancel();
                        return Err(io::Error::new(
                            io::ErrorKind::Unsupported,
                            "The device stream cannot seek.",
                        ));
                    }
                }
                let mut data = vec![0u8; len];
                let mut filled = 0usize;
                while filled < len {
                    let mut count = 0u32;
                    let hr = stream.Read(
                        data[filled..].as_mut_ptr().cast(),
                        (len - filled).min(16 * 1024 * 1024) as u32,
                        Some(&mut count),
                    );
                    hr.ok().map_err(|e| io::Error::other(access_error(e)))?;
                    if count == 0 {
                        break;
                    }
                    filled += count as usize;
                }
                data.truncate(filled);
                // A partial read abandons the stream: cancel it so the next transfer starts clean.
                let _ = device.Cancel();
                Ok(data)
            })
        };
        // Start the next transfer on a clean connection after a partial read.
        reset_session();
        match attempt {
            Ok(data) => return Ok(data),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::NotFound
                ) =>
            {
                return Err(e)
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("Device stream unavailable.")))
}
