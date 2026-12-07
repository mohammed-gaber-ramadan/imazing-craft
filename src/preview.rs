//! Single-worker preview queue. Visible requests expire each frame; selection wins.
use crate::model::Media;
use eframe::egui;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
};
#[derive(Clone)]
pub struct Request {
    pub generation: u64,
    pub frame: u64,
    pub media: Media,
    pub selected: bool,
}
#[derive(Default)]
struct Queue {
    generation: u64,
    frame: u64,
    requests: VecDeque<Request>,
    active: Option<(u64, String)>,
    originals: HashSet<String>,
    selection: Option<String>,
    closed: bool,
    paused: bool,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}
impl Queue {
    fn push(&mut self, request: Request) -> bool {
        if self.paused || request.generation != self.generation || request.frame != self.frame {
            return false;
        }
        if self.active.as_ref() == Some(&(request.generation, request.media.key.clone())) {
            return true;
        }
        self.requests.retain(|r| r.media.key != request.media.key);
        if request.selected {
            self.requests.push_front(request);
        } else if self.requests.len() < 32 {
            self.requests.push_back(request);
        } else {
            return false;
        }
        self.requests.truncate(32);
        true
    }
    fn take(&mut self) -> Option<Request> {
        if self.paused {
            return None;
        }
        self.requests
            .retain(|r| r.generation == self.generation && r.frame == self.frame);
        // Cached/device thumbnails across the visible area run before original copies.
        let index = self
            .requests
            .iter()
            .position(|r| r.selected)
            .or_else(|| {
                self.requests
                    .iter()
                    .position(|r| !self.originals.contains(&r.media.key))
            })
            .or_else(|| {
                self.requests
                    .iter()
                    .position(|r| r.media.kind == crate::model::Kind::Photo)
            })
            .unwrap_or(0);
        let request = self.requests.remove(index)?;
        self.active = Some((request.generation, request.media.key.clone()));
        self.cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        Some(request)
    }
}
pub struct Worker {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}
impl Worker {
    pub fn new(
        mut deliver: impl FnMut(u64, String, Result<egui::ColorImage, String>) + Send + 'static,
    ) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let worker = shared.clone();
        std::thread::spawn(move || loop {
            let request = {
                let (lock, ready) = &*worker;
                let mut queue = lock.lock().unwrap();
                loop {
                    if queue.closed {
                        return;
                    }
                    if let Some(r) = queue.take() {
                        let original = r.selected || queue.originals.contains(&r.media.key);
                        break (r, queue.cancel.clone(), original);
                    }
                    queue = ready.wait(queue).unwrap();
                }
            };
            let (request, cancel, original) = request;
            let result = cached_with_cancel(&request.media, &cancel, request.selected, original);
            let (lock, _) = &*worker;
            let mut queue = lock.lock().unwrap();
            queue.active = None;
            let current = !queue.closed
                && !queue.paused
                && !cancel.load(std::sync::atomic::Ordering::Relaxed)
                && queue.generation == request.generation;
            if current
                && result.is_err()
                && !original
                && matches!(request.media.source, crate::model::Source::Wpd { .. })
            {
                queue.originals.insert(request.media.key.clone());
                // Re-enqueue in the slower pass; fresh visible requests remain ahead.
                let mut deferred = request.clone();
                deferred.frame = queue.frame;
                queue.push(deferred);
                continue;
            }
            drop(queue);
            // Cache is keyed by media identity; a result can never set the selection.
            if current {
                deliver(request.generation, request.media.key, result);
            }
        });
        Self { shared }
    }
    pub fn begin_frame(&self, generation: u64, frame: u64) {
        let mut queue = self.shared.0.lock().unwrap();
        if queue.generation != generation {
            queue
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            queue.originals.clear();
            queue.selection = None;
        }
        queue.generation = generation;
        queue.frame = frame;
        queue.requests.clear();
    }
    pub fn set_selection(&self, selected: Option<&str>) {
        let mut queue = self.shared.0.lock().unwrap();
        if queue.selection.as_deref() != selected {
            if selected.is_some()
                && queue
                    .active
                    .as_ref()
                    .is_some_and(|(_, key)| Some(key.as_str()) != selected)
            {
                queue
                    .cancel
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            queue.selection = selected.map(str::to_owned);
        }
    }
    pub fn cancel_active(&self) {
        self.shared
            .0
            .lock()
            .unwrap()
            .cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    pub fn set_paused(&self, paused: bool) {
        let mut queue = self.shared.0.lock().unwrap();
        queue.paused = paused;
        if paused {
            queue.requests.clear();
            queue
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub fn request(&self, request: Request) -> bool {
        let accepted = self.shared.0.lock().unwrap().push(request);
        if accepted {
            self.shared.1.notify_one();
        }
        accepted
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let mut queue = self.shared.0.lock().unwrap();
        queue.closed = true;
        queue
            .cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        drop(queue);
        self.shared.1.notify_one();
    }
}
fn cache_path(media: &Media) -> Option<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)?
        .join("Stillport/PreviewCache-v1");
    let key = format!(
        "{}|{:?}|{:?}|{:?}",
        media.key, media.size, media.modified, media.captured
    );
    Some(root.join(format!("{:x}.png", Sha256::digest(key.as_bytes()))))
}
#[allow(dead_code)] // Used by tests.
pub(crate) fn cached(media: &Media) -> Result<egui::ColorImage, String> {
    cached_with_cancel(
        media,
        &std::sync::atomic::AtomicBool::new(false),
        true,
        true,
    )
}
fn cached_with_cancel(
    media: &Media,
    cancel: &std::sync::atomic::AtomicBool,
    selected: bool,
    allow_original: bool,
) -> Result<egui::ColorImage, String> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Preview cancelled.".into());
    }
    let path = cache_path(media);
    if let Some(path) = &path {
        if let Ok(data) = std::fs::read(path) {
            if let Ok(image) = crate::ui::decode(data, 512) {
                // Touch only this private cache to keep recently used posters.
                let _ = std::fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .and_then(|f| f.set_modified(std::time::SystemTime::now()));
                return Ok(image);
            }
        }
    }
    let image = match media.source {
        crate::model::Source::Local(_) => crate::source::local_poster(media, 512),
        crate::model::Source::Wpd { .. } => device_poster(media, cancel, selected, allow_original),
    }?;
    store(media, &image);
    Ok(image)
}
fn check(cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        Err("Preview cancelled.".to_string())
    } else {
        Ok(())
    }
}
/// A private temporary folder removed when dropped.
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self, String> {
        let folder = std::env::temp_dir().join(format!(
            "imazing-poster-{}-{}",
            std::process::id(),
            crate::export::stamp()
        ));
        std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
        Ok(Self(folder))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Device poster: the phone's own thumbnail first, then a local decode. Photos copy
/// the (small) original; videos fetch only their index and first frames when the
/// driver can seek, and copy the whole file otherwise (within limits).
pub(crate) fn device_poster(
    media: &Media,
    cancel: &std::sync::atomic::AtomicBool,
    selected: bool,
    allow_original: bool,
) -> Result<egui::ColorImage, String> {
    let thumb = crate::source::thumbnail(media).and_then(|data| decode_bytes(media, data));
    let thumb_error = match thumb {
        Ok(image) => return Ok(image),
        Err(e) => e,
    };
    if !allow_original {
        return Err(thumb_error);
    }
    check(cancel)?;
    match media.kind {
        crate::model::Kind::Photo => full_copy_poster(media, cancel, 512 * 1024 * 1024),
        crate::model::Kind::Video => {
            let limit = if selected {
                4 * 1024 * 1024 * 1024
            } else {
                400 * 1024 * 1024
            };
            partial_video_poster(media, cancel).or_else(|partial| {
                check(cancel)?;
                full_copy_poster(media, cancel, limit).map_err(|full| {
                    if media.size.is_some_and(|n| n > limit) {
                        format!("{partial} Select the video to prepare a full-size preview, or use Play.")
                    } else {
                        full
                    }
                })
            })
        }
        crate::model::Kind::Sidecar => Err("No visual preview for sidecar files.".into()),
    }
}
/// Decode thumbnail bytes; formats the built-in decoder lacks (HEIF) go through Windows.
fn decode_bytes(media: &Media, data: Vec<u8>) -> Result<egui::ColorImage, String> {
    match crate::ui::decode(data.clone(), 512) {
        Ok(image) => Ok(image),
        Err(e) => {
            let scratch = Scratch::new()?;
            let ext = if data.get(4..8) == Some(b"ftyp") {
                "heic"
            } else {
                "img"
            };
            let path = scratch.0.join(format!("thumbnail.{ext}"));
            std::fs::write(&path, &data).map_err(|e| e.to_string())?;
            crate::source::local_poster(
                &Media {
                    source: crate::model::Source::Local(path),
                    kind: crate::model::Kind::Photo,
                    ..media.clone()
                },
                512,
            )
            .map_err(|_| e)
        }
    }
}
/// Devices whose stream refused to seek (observed on an iPhone over WPD, 1 Dec 2026):
/// the partial video path can never work there, so skip straight to a full copy.
static NO_SEEK: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn device_key(media: &Media) -> Option<String> {
    match &media.source {
        crate::model::Source::Wpd { device, .. } => Some(device.clone()),
        _ => None,
    }
}
pub(crate) fn partial_video_poster(
    media: &Media,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<egui::ColorImage, String> {
    let key = device_key(media);
    if let Some(k) = &key {
        if NO_SEEK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(k)
        {
            return Err("The device stream cannot seek.".into());
        }
    }
    let result = partial_video_poster_inner(media, cancel);
    if let (Err(e), Some(k)) = (&result, key) {
        if e.contains("cannot seek") {
            let mut list = NO_SEEK.lock().unwrap_or_else(|e| e.into_inner());
            if !list.contains(&k) {
                list.push(k);
            }
        }
    }
    result
}
fn partial_video_poster_inner(
    media: &Media,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<egui::ColorImage, String> {
    use std::io::{Seek, SeekFrom, Write};
    let size = media.size.filter(|n| *n > 0).ok_or("Unknown video size.")?;
    let head = crate::source::read_range(media, 0, (2 * 1024 * 1024).min(size as usize))
        .map_err(|e| e.to_string())?;
    // Walk the top-level boxes to the index; iPhone recordings put it after the media data.
    let mut at = 0u64;
    let mut moov = None;
    for _ in 0..64 {
        check(cancel)?;
        if at + 8 > size {
            break;
        }
        let header = if at + 16 <= head.len() as u64 {
            head[at as usize..at as usize + 16].to_vec()
        } else {
            crate::source::read_range(media, at, 16).map_err(|e| e.to_string())?
        };
        let (name, length) =
            crate::source::box_header(&header, size - at).ok_or("Unrecognised video layout.")?;
        if &name == b"moov" {
            moov = Some((at, length));
            break;
        }
        at += length;
    }
    let (moov_at, moov_len) = moov.ok_or("Video index not found.")?;
    if moov_len > 96 * 1024 * 1024 {
        return Err("Video index is unusually large.".into());
    }
    check(cancel)?;
    let index = if moov_at + moov_len <= head.len() as u64 {
        head[moov_at as usize..(moov_at + moov_len) as usize].to_vec()
    } else {
        crate::source::read_range(media, moov_at, moov_len as usize).map_err(|e| e.to_string())?
    };
    if index.len() as u64 != moov_len {
        return Err("Incomplete video index.".into());
    }
    let prefix_len = size.min(24 * 1024 * 1024) as usize;
    check(cancel)?;
    let prefix = if prefix_len <= head.len() {
        head[..prefix_len].to_vec()
    } else {
        crate::source::read_range(media, 0, prefix_len).map_err(|e| e.to_string())?
    };
    check(cancel)?;
    let scratch = Scratch::new()?;
    let path = scratch.0.join(crate::export::safe_name(&media.name));
    {
        let mut file = crate::source::sparse_file(&path, size).map_err(|e| e.to_string())?;
        file.write_all(&prefix).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(moov_at))
            .and_then(|_| file.write_all(&index))
            .map_err(|e| e.to_string())?;
    }
    crate::source::video_frame(&path, 512)
}
fn full_copy_poster(
    media: &Media,
    cancel: &std::sync::atomic::AtomicBool,
    limit: u64,
) -> Result<egui::ColorImage, String> {
    use std::io::{Read, Write};
    let scratch = Scratch::new()?;
    let path = scratch.0.join(crate::export::safe_name(&media.name));
    let copy = || -> Result<(), String> {
        check(cancel)?;
        let (mut input, expected) = crate::source::open_sized(media).map_err(|e| e.to_string())?;
        let size = expected.filter(|n| *n > 0 && *n <= limit).ok_or(
            "This file is too large for an automatic preview. Use Play or export it to view it.",
        )?;
        // Each attempt truncates the private temporary file and starts at byte zero.
        let mut output = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut total = 0;
        let mut buffer = vec![0; 8 * 1024 * 1024];
        loop {
            check(cancel)?;
            let n = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > size {
                return Err("Preview exceeds its current transfer size.".into());
            }
            output.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        }
        if total != size {
            return Err("Incomplete preview copy. Unlock the device and retry.".into());
        }
        Ok(())
    };
    let first = copy();
    if first.is_err() && matches!(media.source, crate::model::Source::Wpd { .. }) {
        check(cancel)?;
        copy()?;
    } else {
        first?;
    }
    check(cancel)?;
    // A missing decoder cannot be repaired by repeatedly downloading the same file.
    crate::source::local_poster(
        &Media {
            source: crate::model::Source::Local(path),
            ..media.clone()
        },
        512,
    )
}
pub fn store(media: &Media, image: &egui::ColorImage) {
    if let Some(path) = cache_path(media) {
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_ok() {
                let rgba: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                let temp = path.with_extension("pending");
                if image::save_buffer_with_format(
                    &temp,
                    &rgba,
                    image.size[0] as u32,
                    image.size[1] as u32,
                    image::ColorType::Rgba8,
                    image::ImageFormat::Png,
                )
                .is_ok()
                {
                    let _ = std::fs::rename(&temp, &path);
                }
                let _ = std::fs::remove_file(temp);
                static WRITES: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                if WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 16 == 0 {
                    prune(parent);
                }
            }
        }
    }
}
fn prune(root: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .filter_map(|e| {
            e.metadata()
                .ok()
                .map(|m| (m.modified().ok(), m.len(), e.path()))
        })
        .collect();
    files.sort_by_key(|f| f.0);
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let mut count = files.len();
    for (_, size, path) in files {
        if total <= 1024 * 1024 * 1024 && count <= 4000 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size);
            count -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(key: &str, generation: u64, frame: u64, selected: bool) -> Request {
        Request {
            generation,
            frame,
            selected,
            media: Media {
                key: key.into(),
                source: crate::model::Source::Local(key.into()),
                name: key.into(),
                folder: String::new(),
                size: None,
                kind: crate::model::Kind::Photo,
                sample: true,
                albums: vec![],
                modified: None,
                captured: None,
                device_created: None,
            },
        }
    }
    #[test]
    fn selected_request_precedes_rows_and_old_frames_expire() {
        let mut q = Queue {
            generation: 1,
            frame: 2,
            ..Default::default()
        };
        q.push(request("row", 1, 2, false));
        q.push(request("selected", 1, 2, true));
        assert_eq!(q.take().unwrap().media.key, "selected");
        q.frame = 3;
        assert!(q.take().is_none());
        assert!(!q.push(request("old-device", 0, 3, true)));
    }
    #[test]
    fn queue_is_bounded_and_new_selection_displaces_old_work() {
        let mut q = Queue::default();
        for i in 0..100 {
            q.push(request(&i.to_string(), 0, 0, false));
        }
        assert_eq!(q.requests.len(), 32);
        q.push(request("new-selection", 0, 0, true));
        assert_eq!(q.requests.len(), 32);
        assert_eq!(q.take().unwrap().media.key, "new-selection");
    }
    #[test]
    fn gallery_worker_previews_an_unselected_local_photo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gallery.jpg");
        image::RgbImage::from_pixel(40, 30, image::Rgb([30, 120, 240]))
            .save(&path)
            .unwrap();
        let mut r = request("unselected-gallery-fixture", 1, 1, false);
        r.media.source = crate::model::Source::Local(path.clone());
        r.media.name = "gallery.jpg".into();
        r.media.size = Some(std::fs::metadata(&path).unwrap().len());
        let before = std::fs::read(&path).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = Worker::new(move |generation, key, result| {
            let _ = tx.send((generation, key, result));
        });
        worker.begin_frame(1, 1);
        assert!(worker.request(r));
        let (generation, key, image) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(generation, 1);
        assert_eq!(key, "unselected-gallery-fixture");
        assert_eq!(image.unwrap().size, [40, 30]);
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    #[test]
    fn paused_gallery_rejects_background_work_during_export() {
        let worker = Worker::new(|_, _, _| {});
        worker.begin_frame(1, 1);
        worker.set_paused(true);
        assert!(!worker.request(request("paused", 1, 1, false)));
        worker.set_paused(false);
        assert!(worker.request(request("resumed", 1, 1, false)));
    }
}
