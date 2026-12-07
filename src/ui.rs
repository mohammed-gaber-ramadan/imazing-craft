use crate::albums::{self, Catalog};
use crate::preferences::{display, tr, Preferences, Theme};
use crate::{
    export::{self, Mode, Progress, Run, Status},
    model::{self, Device, Kind, Media},
    sample, source,
};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};
const INK: Color32 = Color32::from_rgb(28, 43, 53);
const TEAL: Color32 = Color32::from_rgb(52, 109, 235);
const LINE: Color32 = Color32::from_rgb(221, 229, 230);
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Media,
    Transfers,
    Help,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Photos,
    Videos,
    Sidecars,
}
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Name,
    NameDesc,
    Newest,
    Oldest,
    Largest,
    Smallest,
    Type,
    TypeDesc,
}
#[derive(Clone)]
enum Workspace {
    None,
    Device(Device),
    Local(PathBuf),
    Sample,
}
enum Event {
    InspectProgress(u64, String),
    Inspected(u64, crate::media_tools::Inspection),
    Albums(u64, Result<Catalog, String>),
    Library(u64, Result<Vec<Media>, String>),
    LibraryProgress(u64, source::ScanProgress),
    Thumb(u64, String, Result<egui::ColorImage, String>),
    Manifests(u64, Result<Vec<crate::manifest::Manifest>, String>),
    Backups(u64, Vec<crate::backups::Backup>),
    PreviewProgress(u64, u64, Progress),
    PreviewDone(
        u64,
        u64,
        String,
        Result<(egui::ColorImage, Option<PathBuf>), String>,
    ),
    Progress(Progress),
    Finished(Run),
}
struct TempRoot(PathBuf);
impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub(crate) fn decode(data: Vec<u8>, max: u32) -> Result<egui::ColorImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20000);
    limits.max_image_height = Some(20000);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let image=reader.decode().map_err(|_|"This format has no built-in preview. Export the original and open it in a compatible Windows app.".to_string())?;
    let image = image
        .thumbnail(max.min(image.width()), max.min(image.height()))
        .to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}
pub struct Stillport {
    preferences: Preferences,
    show_tools: bool,
    tools_list_view: bool,
    attention_page: usize,
    inspecting: bool,
    inspect_cancel: Arc<AtomicBool>,
    inspect_progress: String,
    inspection: crate::media_tools::Inspection,
    pairs: HashMap<String, String>,
    group_live: bool,
    only_unmatched: bool,
    export_options: crate::export_options::Options,
    album: String,
    album_overview: bool,
    catalog: Option<Catalog>,
    album_busy: bool,
    sort: Sort,
    list_view: bool,
    extension: String,
    fullscreen: bool,
    page: Page,
    workspace: Workspace,
    devices: Vec<Device>,
    scan: Option<Receiver<Result<Vec<Device>, String>>>,
    last_scan: Instant,
    scan_error: Option<String>,
    items: Vec<Media>,
    selected: HashSet<String>,
    search: String,
    filter: Filter,
    folder: String,
    preview: Option<String>,
    textures: HashMap<String, egui::TextureHandle>,
    thumb_errors: HashMap<String, String>,
    /// Automatic retries of failed posters: attempts so far and when the last one failed.
    thumb_failures: HashMap<String, (u8, std::time::Instant)>,
    /// Last frame each poster was wanted on screen (texture eviction keeps recent ones).
    thumb_seen: HashMap<String, u64>,
    pending: HashSet<String>,
    thumb_worker: crate::preview::Worker,
    preview_frame: u64,
    manifests: Vec<crate::manifest::Manifest>,
    manifest_review: Vec<crate::manifest::Review>,
    backup_choices: Vec<crate::backups::Backup>,
    show_backups: bool,
    export_album: Option<String>,
    preview_request: u64,
    preview_job: Option<String>,
    preview_progress: Option<Progress>,
    preview_cancel: Arc<AtomicBool>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    generation: u64,
    loading: bool,
    library_progress: source::ScanProgress,
    library_started: Instant,
    browse_cancel: Arc<AtomicBool>,
    export_cancel: Arc<AtomicBool>,
    exporting: bool,
    progress: Option<Progress>,
    last_run: Option<Run>,
    last_items: Vec<Media>,
    live_outcomes: HashMap<String, export::Outcome>,
    export_started: Instant,
    /// Hardware self-test in the real window (STILLPORT_SPEED_TEST=<report.json>).
    speed_test: Option<SpeedTest>,
    /// Recent (time, bytes copied) points for the current transfer speed.
    rate_samples: std::cell::RefCell<std::collections::VecDeque<(Instant, u64)>>,
    transfer_album: Option<String>,
    transfer_destination: Option<PathBuf>,
    help_return: Option<Page>,
    destination: Option<PathBuf>,
    notice: Option<String>,
    error: Option<String>,
    show_export: Option<Mode>,
    include_pairs: bool,
    preview_busy: bool,
    preview_attempted: HashSet<String>,
    close_after_export: bool,
    show_close: bool,
    temp: Option<TempRoot>,
    screenshot: Option<PathBuf>,
    frames: u32,
    capture_requested: bool,
    capture_error: Option<String>,
    capture_scene: Option<String>,
}
impl Stillport {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        screenshot: Option<PathBuf>,
        demo: bool,
        capture_scene: Option<String>,
    ) -> Self {
        Self::with_context(&cc.egui_ctx, screenshot, demo, capture_scene)
    }
    fn with_context(
        ctx: &egui::Context,
        screenshot: Option<PathBuf>,
        demo: bool,
        capture_scene: Option<String>,
    ) -> Self {
        let mut preferences = if screenshot.is_some()
            && !capture_scene.as_ref().is_some_and(|s| s.contains("saved"))
        {
            Preferences::default()
        } else {
            Preferences::load()
        };
        if let Some(scene) = &capture_scene {
            if scene.contains("dark") {
                preferences.theme = Theme::Dark;
            }
            if scene.contains("arabic") {
                preferences.arabic = true;
            }
        }
        crate::preferences::install_fonts(ctx);
        preferences.apply(ctx);
        let (tx, rx) = mpsc::channel();
        let result_tx = tx.clone();
        let repaint = ctx.clone();
        let thumb_worker = crate::preview::Worker::new(move |generation, key, result| {
            let _ = result_tx.send(Event::Thumb(generation, key, result));
            repaint.request_repaint();
        });
        let temp_path = std::env::temp_dir().join(format!(
            "stillport-{}-{}",
            std::process::id(),
            export::stamp()
        ));
        let temp = fs::create_dir(&temp_path).ok().map(|_| TempRoot(temp_path));
        let mut app = Self {
            show_tools: false,
            tools_list_view: false,
            attention_page: 0,
            inspecting: false,
            inspect_cancel: Arc::new(AtomicBool::new(false)),
            inspect_progress: String::new(),
            inspection: Default::default(),
            pairs: HashMap::new(),
            group_live: true,
            only_unmatched: false,
            export_options: Default::default(),
            include_pairs: preferences.companions,
            preferences,
            album: String::new(),
            album_overview: true,
            catalog: None,
            album_busy: false,
            sort: Sort::Name,
            list_view: false,
            extension: String::new(),
            fullscreen: false,
            page: Page::Media,
            workspace: Workspace::None,
            devices: Vec::new(),
            scan: None,
            last_scan: Instant::now() - Duration::from_secs(20),
            scan_error: None,
            items: Vec::new(),
            selected: HashSet::new(),
            search: String::new(),
            filter: Filter::All,
            folder: String::new(),
            preview: None,
            textures: HashMap::new(),
            thumb_errors: HashMap::new(),
            thumb_failures: HashMap::new(),
            thumb_seen: HashMap::new(),
            pending: HashSet::new(),
            thumb_worker,
            preview_frame: 0,
            manifests: Vec::new(),
            manifest_review: Vec::new(),
            backup_choices: Vec::new(),
            show_backups: false,
            export_album: None,
            preview_request: 0,
            preview_job: None,
            preview_progress: None,
            preview_cancel: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
            generation: 0,
            loading: false,
            library_progress: source::ScanProgress::default(),
            library_started: Instant::now(),
            browse_cancel: Arc::new(AtomicBool::new(false)),
            export_cancel: Arc::new(AtomicBool::new(false)),
            exporting: false,
            progress: None,
            last_run: None,
            last_items: Vec::new(),
            live_outcomes: HashMap::new(),
            export_started: Instant::now(),
            rate_samples: Default::default(),
            speed_test: std::env::var_os("STILLPORT_SPEED_TEST").map(|report| SpeedTest {
                report: report.into(),
                started: None,
                timeline: Vec::new(),
            }),
            transfer_album: None,
            transfer_destination: None,
            help_return: None,
            destination: None,
            notice: None,
            error: None,
            show_export: None,

            preview_busy: false,
            preview_attempted: HashSet::new(),
            close_after_export: false,
            show_close: false,
            temp,
            screenshot,
            frames: 0,
            capture_requested: false,
            capture_error: None,
            capture_scene,
        };
        if demo {
            app.open_workspace(Workspace::Sample);
        }
        if app
            .capture_scene
            .as_ref()
            .is_some_and(|s| s.contains("settings"))
        {
            app.page = Page::Settings;
        }
        if app
            .capture_scene
            .as_ref()
            .is_some_and(|s| s.contains("help"))
        {
            app.page = Page::Help;
        }
        app
    }
    fn open_workspace(&mut self, workspace: Workspace) {
        self.inspect_cancel.store(true, Ordering::Relaxed);
        self.inspecting = false;
        self.thumb_worker.set_paused(self.exporting);
        self.inspection = Default::default();
        self.pairs.clear();
        self.only_unmatched = false;
        self.browse_cancel.store(true, Ordering::Relaxed);
        self.browse_cancel = Arc::new(AtomicBool::new(false));
        self.generation += 1;
        let generation = self.generation;
        self.items.clear();
        self.manifests.clear();
        self.manifest_review.clear();
        self.backup_choices.clear();
        self.preview_cancel.store(true, Ordering::Relaxed);
        self.preview_request += 1;
        self.preview_busy = false;
        self.preview_progress = None;
        self.preview_job = None;
        self.export_album = None;
        self.album.clear();
        self.catalog = None;
        self.album_overview = true;
        self.extension.clear();
        self.album_busy = false;
        self.pending.clear();
        self.selected.clear();
        self.preview = None;
        self.textures.clear();
        self.thumb_errors.clear();
        self.thumb_failures.clear();
        self.thumb_seen.clear();
        self.preview_attempted.clear();
        self.folder.clear();
        self.search.clear();
        self.filter = Filter::All;
        self.error = None;
        self.notice = None;
        self.page = Page::Media;
        self.album_overview = !matches!(workspace, Workspace::Local(_));
        self.workspace = workspace.clone();
        if matches!(workspace, Workspace::None) {
            self.loading = false;
            return;
        }
        let temp = self.temp.as_ref().map(|x| x.0.join("sample"));
        let tx = self.tx.clone();
        let cancel = self.browse_cancel.clone();
        self.loading = true;
        self.library_progress = source::ScanProgress::default();
        self.library_started = Instant::now();
        std::thread::spawn(move || {
            let mut report = |p| {
                let _ = tx.send(Event::LibraryProgress(generation, p));
            };
            let result = match workspace {
                Workspace::Device(device) => {
                    source::device_media_progress(&device, &cancel, &mut report)
                }
                Workspace::Local(path) => {
                    source::local_media_progress(&path, false, &cancel, &mut report)
                }
                Workspace::Sample => match temp {
                    Some(path) => sample::create(&path).and_then(|_| {
                        source::local_media_progress(&path, true, &cancel, &mut report)
                    }),
                    None => Err("Cannot create a private sample folder.".into()),
                },
                Workspace::None => Ok(Vec::new()),
            };
            let _ = tx.send(Event::Library(generation, result));
        });
    }
    fn refresh_workspace(&mut self) {
        let catalog = self.catalog.clone();
        let manifests = self.manifests.clone();
        let album = self.album.clone();
        let overview = self.album_overview;
        self.open_workspace(self.workspace.clone());
        self.catalog = catalog;
        self.manifests = manifests;
        self.album = album;
        self.album_overview = overview;
    }
    fn refresh_devices(&mut self) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scan = Some(rx);
        self.last_scan = Instant::now();
        std::thread::spawn(move || {
            let _ = tx.send(source::devices());
        });
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.last_scan.elapsed() > Duration::from_secs(5) {
            self.refresh_devices();
        }
        if let Some(result) = self.scan.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.scan = None;
            match result {
                Ok(devices) => {
                    if let Workspace::Device(active) = &self.workspace {
                        if !devices.iter().any(|d| d.id == active.id) {
                            self.browse_cancel.store(true, Ordering::Relaxed);
                            self.export_cancel.store(true, Ordering::Relaxed);
                            self.open_workspace(Workspace::None);
                            self.error=Some("Device disconnected. Reconnect, unlock, and refresh before continuing. Check Transfers for any interrupted export.".into());
                        }
                    }
                    let capture_device = if self.screenshot.is_some()
                        && self
                            .capture_scene
                            .as_ref()
                            .is_some_and(|s| s.starts_with("device"))
                        && matches!(self.workspace, Workspace::None)
                    {
                        devices.first().cloned()
                    } else {
                        None
                    };
                    let capture_device = capture_device.or_else(|| {
                        (self.speed_test.is_some() && matches!(self.workspace, Workspace::None))
                            .then(|| devices.first().cloned())
                            .flatten()
                    });
                    self.devices = devices;
                    if let Some(d) = capture_device {
                        self.open_workspace(Workspace::Device(d));
                    }
                    self.scan_error = None;
                }
                Err(e) => self.scan_error = Some(e),
            }
        }
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::InspectProgress(g, text) => {
                    if g == self.generation {
                        self.inspect_progress = text;
                    }
                }
                Event::Inspected(g, result) => {
                    if g != self.generation {
                        continue;
                    }
                    self.inspecting = false;
                    self.thumb_worker
                        .set_paused(self.exporting || self.inspecting);
                    for m in &mut self.items {
                        if let Some(date) = result.metadata.get(&m.key).and_then(|d| d.captured) {
                            m.captured = Some(date);
                        }
                    }
                    self.pairs = crate::media_tools::confirmed_pairs(&self.items, &result.metadata);
                    let mut result = result;
                    if result.compared_folder.is_none() {
                        result.compared_folder = self.inspection.compared_folder.clone();
                        result.duplicates = self.inspection.duplicates.clone();
                    }
                    self.inspection = result;
                    self.notice = Some(format!(
                        "{} {} · {} {}",
                        self.inspection.checked,
                        tr("files inspected"),
                        self.pairs.len(),
                        tr("confirmed Live Photos")
                    ));
                }
                Event::Albums(generation, result) => {
                    if generation != self.generation {
                        continue;
                    }
                    self.album_busy = false;
                    match result {
                        Ok(catalog) => {
                            self.manifests.clear();
                            let matched = catalog.apply(&mut self.items);
                            self.selected.clear();
                            self.preview = None;
                            self.notice = Some(format!(
                                "{} {} | {} {}",
                                catalog.albums.len(),
                                tr("albums loaded"),
                                matched,
                                tr("files matched. Catalog reflects the backup date.")
                            ));
                            self.catalog = Some(catalog);
                            self.album_overview = true;
                            self.album.clear();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Event::LibraryProgress(generation, progress)
                    if generation == self.generation && self.loading =>
                {
                    self.library_progress = progress;
                }
                Event::LibraryProgress(_, _) => {}
                Event::Library(generation, result) if generation == self.generation => {
                    self.loading = false;
                    match result {
                        Ok(items) => {
                            self.items = items;
                            if let Some(c) = &self.catalog {
                                c.apply(&mut self.items);
                            }
                            if !self.manifests.is_empty() {
                                for m in &mut self.items {
                                    m.albums.clear();
                                }
                                for manifest in &self.manifests {
                                    manifest.review(&self.items).apply(&mut self.items);
                                }
                            } else if self.catalog.is_none()
                                && !matches!(self.workspace, Workspace::Sample)
                            {
                                // WPD memberships have not passed the real-device acceptance gate.
                                for m in &mut self.items {
                                    m.albums.clear();
                                }
                            }
                            if let Some(scene) = &self.capture_scene {
                                if scene.contains("tools-videos") {
                                    let fixtures: Vec<_> = self
                                        .items
                                        .iter()
                                        .take(8)
                                        .enumerate()
                                        .map(|(i, m)| {
                                            let mut video = m.clone();
                                            video.key = format!("sample-video-{i}");
                                            video.name = format!("SAMPLE_VIDEO_{:02}.MP4", i + 1);
                                            video.kind = Kind::Video;
                                            video.size = Some((180 - i as u64 * 17) * 1024 * 1024);
                                            if let Ok(image) = source::local_poster(m, 512) {
                                                self.textures.insert(
                                                    video.key.clone(),
                                                    ctx.load_texture(
                                                        &video.key,
                                                        image,
                                                        egui::TextureOptions::LINEAR,
                                                    ),
                                                );
                                            }
                                            video
                                        })
                                        .collect();
                                    self.items.extend(fixtures);
                                    self.tools_list_view = scene.contains("list");
                                }
                                if scene.contains("media") || scene.contains("list") {
                                    self.album_overview = false;
                                    self.preview = self
                                        .items
                                        .iter()
                                        .find(|m| m.kind == Kind::Photo)
                                        .map(|m| m.key.clone());
                                }
                                if scene.contains("list") {
                                    self.list_view = true;
                                }
                                if scene.contains("videos") {
                                    self.album_overview = false;
                                    self.filter = Filter::Videos;
                                    self.preview = self
                                        .items
                                        .iter()
                                        .filter(|m| m.kind == Kind::Video)
                                        .min_by_key(|m| m.size)
                                        .map(|m| m.key.clone());
                                }
                                if scene.contains("select") {
                                    if let Some(m) =
                                        self.items.iter().find(|m| m.kind == Kind::Photo)
                                    {
                                        self.selected.insert(m.key.clone());
                                    }
                                }
                                if scene.contains("large") {
                                    self.fullscreen = true;
                                }
                                if scene.contains("tools") {
                                    self.show_tools = true;
                                }
                                if scene.contains("export") {
                                    self.album_overview = false;
                                    self.selected = self
                                        .items
                                        .iter()
                                        .filter(|m| m.kind == Kind::Photo)
                                        .take(1)
                                        .map(|m| m.key.clone())
                                        .collect();
                                    self.show_export = Some(Mode::Selected);
                                }
                                if scene.contains("settings") {
                                    self.page = Page::Settings;
                                }
                                if scene.contains("help") {
                                    self.page = Page::Help;
                                }
                            }
                        }
                        Err(e) => {
                            self.error = Some(e);
                        }
                    }
                }
                Event::Library(_, _) => {}
                Event::Manifests(generation, result) => {
                    if generation != self.generation {
                        continue;
                    }
                    self.album_busy = false;
                    match result {
                        Ok(manifests) => {
                            self.manifest_review =
                                manifests.iter().map(|m| m.review(&self.items)).collect();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Event::Backups(generation, choices) => {
                    if generation != self.generation {
                        continue;
                    }
                    self.album_busy = false;
                    self.backup_choices = choices;
                    self.show_backups = true;
                }
                Event::PreviewProgress(generation, request, progress) => {
                    if generation == self.generation && request == self.preview_request {
                        self.preview_progress = Some(progress);
                    }
                }
                Event::PreviewDone(generation, request, key, result) => {
                    if generation != self.generation || request != self.preview_request {
                        continue;
                    }
                    self.preview_busy = false;
                    self.preview_job = None;
                    self.preview_progress = None;
                    if self.preview.as_ref() != Some(&key) {
                        continue;
                    }
                    match result {
                        Ok((image, path)) => {
                            if image.size != [1, 1] {
                                self.thumb_errors.remove(&key);
                                if self.textures.len() >= 64 {
                                    self.textures.retain(|k, _| k == &key);
                                }
                                self.textures.insert(
                                    key.clone(),
                                    ctx.load_texture(key, image, egui::TextureOptions::LINEAR),
                                );
                            }
                            if let Some(path) = path {
                                if let Err(e) = open_path(&path) {
                                    self.error = Some(e);
                                }
                            }
                        }
                        Err(e) => {
                            self.thumb_errors.insert(key, e);
                        }
                    }
                }
                Event::Thumb(generation, key, result) => {
                    if generation != self.generation {
                        continue;
                    }
                    self.pending.remove(&key);
                    if !self.items.iter().any(|m| m.key == key) {
                        continue;
                    }
                    match result {
                        Ok(image) => {
                            self.thumb_errors.remove(&key);
                            self.thumb_failures.remove(&key);
                            // Evict the poster that has been off screen longest, never
                            // the selection or one drawn in the last frames.
                            while self.textures.len() >= 240 {
                                let frame = self.preview_frame;
                                let Some(old) = self
                                    .textures
                                    .keys()
                                    .filter(|k| Some(*k) != self.preview.as_ref())
                                    .filter(|k| {
                                        self.thumb_seen.get(*k).copied().unwrap_or(0) + 2 < frame
                                    })
                                    .min_by_key(|k| self.thumb_seen.get(*k).copied().unwrap_or(0))
                                    .cloned()
                                else {
                                    break;
                                };
                                self.textures.remove(&old);
                            }
                            self.textures.insert(
                                key.clone(),
                                ctx.load_texture(key, image, egui::TextureOptions::LINEAR),
                            );
                        }
                        Err(e) => {
                            let entry = self
                                .thumb_failures
                                .entry(key.clone())
                                .or_insert((0, std::time::Instant::now()));
                            entry.0 = entry.0.saturating_add(1);
                            entry.1 = std::time::Instant::now();
                            self.thumb_errors.insert(key, e);
                        }
                    }
                }
                Event::Progress(p) => {
                    if let Some(outcome) = &p.outcome {
                        self.live_outcomes
                            .insert(outcome.key.clone(), outcome.clone());
                    }
                    self.progress = Some(p);
                }
                Event::Finished(run) => {
                    self.exporting = false;
                    self.thumb_worker.set_paused(false);
                    self.progress = None;
                    self.last_run = Some(run);
                    self.page = Page::Transfers;
                    if self.close_after_export {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
    }

    fn ensure_selected_preview(&mut self) {
        if self.preview_busy || self.exporting || self.inspecting {
            return;
        }
        let Some(item) = self
            .preview
            .as_ref()
            .and_then(|key| self.items.iter().find(|m| &m.key == key))
            .cloned()
        else {
            return;
        };
        self.request_thumb(&item);
    }
    fn request_thumb(&mut self, item: &Media) {
        self.thumb_seen.insert(item.key.clone(), self.preview_frame);
        if self.exporting || self.inspecting {
            return;
        }
        // A failed poster is retried automatically a few times with growing pauses:
        // most device failures are transient (the phone was busy, locked or asleep).
        if self.thumb_errors.contains_key(&item.key) && !self.textures.contains_key(&item.key) {
            if let Some((attempts, at)) = self.thumb_failures.get(&item.key) {
                if *attempts < 4 && at.elapsed() >= Duration::from_secs(2u64.pow(*attempts as u32))
                {
                    self.thumb_errors.remove(&item.key);
                }
            }
        }
        if !self.textures.contains_key(&item.key)
            && !self.thumb_errors.contains_key(&item.key)
            && self.thumb_worker.request(crate::preview::Request {
                generation: self.generation,
                frame: self.preview_frame,
                media: item.clone(),
                selected: self.preview.as_ref() == Some(&item.key),
            })
        {
            self.pending.insert(item.key.clone());
        }
    }
    fn title(&self) -> String {
        match &self.workspace {
            Workspace::None => "Your media, close to home".into(),
            Workspace::Device(d) => d.name.clone(),
            Workspace::Local(p) => p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_string_lossy()
                .into_owned(),
            Workspace::Sample => tr("The sample collection"),
        }
    }
    fn sidebar(&mut self, ctx: &egui::Context) {
        let panel = if self.preferences.arabic {
            egui::SidePanel::right("navigation")
        } else {
            egui::SidePanel::left("navigation")
        };
        panel
            .exact_width(230.)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(if ctx.style().visuals.dark_mode {
                        Color32::from_rgb(20, 28, 42)
                    } else {
                        Color32::from_rgb(235, 240, 249)
                    })
                    .inner_margin(20.),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("navigation_scroll")
                    .show(ui, |ui| {
                        ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                            ui.add_space(14.);
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(32.), egui::Sense::hover());
                                crate::branding::paint(ui, r);
                                ui.label(RichText::new(tr("iMazing Craft")).size(19.).strong());
                            });
                            ui.label(
                                RichText::new(tr("Your device. Your memories."))
                                    .size(11.)
                                    .color(muted(ui)),
                            );
                            ui.add_space(26.);
                            ui.label(
                                RichText::new(tr("LIBRARY"))
                                    .size(10.)
                                    .strong()
                                    .color(muted(ui)),
                            );
                            if nav(
                                ui,
                                &tr("Albums"),
                                self.page == Page::Media && self.album_overview,
                            )
                            .clicked()
                            {
                                self.page = Page::Media;
                                self.album_overview = true;
                                self.album.clear();
                            }
                            if nav(
                                ui,
                                &tr("All media"),
                                self.page == Page::Media
                                    && !self.album_overview
                                    && self.album.is_empty(),
                            )
                            .clicked()
                            {
                                self.page = Page::Media;
                                self.album_overview = false;
                                self.album.clear();
                                self.folder.clear();
                            }
                            if nav(ui, &tr("Transfers"), self.page == Page::Transfers).clicked() {
                                self.page = Page::Transfers;
                            }
                            ui.add_space(18.);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(tr("CONNECTED DEVICES"))
                                        .size(10.)
                                        .strong()
                                        .color(muted(ui)),
                                );
                                if ui
                                    .small_button(tr("↻"))
                                    .on_hover_text(tr("Refresh"))
                                    .clicked()
                                {
                                    self.refresh_devices();
                                }
                            });
                            if self.devices.is_empty() {
                                ui.label(
                                    RichText::new(tr(if self.scan.is_some() {
                                        "Looking for devices…"
                                    } else {
                                        "Connect an iPhone or iPad"
                                    }))
                                    .size(12.)
                                    .color(muted(ui)),
                                );
                            }
                            for d in self.devices.clone() {
                                let active =
                                    matches!(&self.workspace,Workspace::Device(a)if a.id==d.id);
                                if ui
                                    .add_enabled(
                                        !self.exporting,
                                        egui::Button::new(display(&d.name))
                                            .selected(active)
                                            .min_size(Vec2::new(ui.available_width(), 36.)),
                                    )
                                    .clicked()
                                {
                                    self.open_workspace(Workspace::Device(d));
                                }
                            }
                            ui.add_space(18.);
                            let names: BTreeSet<_> = self
                                .items
                                .iter()
                                .flat_map(|m| m.albums.iter().cloned())
                                .chain(
                                    self.catalog
                                        .iter()
                                        .flat_map(|c| c.albums.iter().map(|a| a.name.clone())),
                                )
                                .chain(self.manifests.iter().map(|m| m.name.clone()))
                                .collect();
                            if !names.is_empty() {
                                ui.label(
                                    RichText::new(tr("MY ALBUMS"))
                                        .size(10.)
                                        .strong()
                                        .color(muted(ui)),
                                );
                                egui::ScrollArea::vertical()
                                    .id_salt("album_sidebar")
                                    .max_height((ui.available_height() - 235.).max(65.))
                                    .show(ui, |ui| {
                                        for name in names {
                                            let count = self
                                                .items
                                                .iter()
                                                .filter(|m| m.albums.contains(&name))
                                                .count();
                                            if album_nav(
                                                ui,
                                                &name,
                                                count,
                                                self.album == name && !self.album_overview,
                                            )
                                            .clicked()
                                            {
                                                self.select_album(name);
                                            }
                                        }
                                    });
                            }
                            ui.add_space(14.);
                            if ui
                                .add_enabled(
                                    !self.exporting,
                                    egui::Button::new(tr("Open media folder")).frame(false),
                                )
                                .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr("Choose a local media folder"))
                                    .pick_folder()
                                {
                                    self.open_workspace(Workspace::Local(path));
                                }
                            }
                            if ui
                                .add_enabled(
                                    !self.exporting,
                                    egui::Button::new(tr("Explore sample data")).frame(false),
                                )
                                .clicked()
                            {
                                self.open_workspace(Workspace::Sample);
                            }
                            ui.add_space(18.);
                            ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                                ui.label(
                                    RichText::new(tr("Private · Local · Read only"))
                                        .size(11.)
                                        .color(muted(ui)),
                                );
                                if nav(ui, &tr("Help"), self.page == Page::Help).clicked() {
                                    self.page = Page::Help;
                                }
                                if nav(ui, &tr("Settings"), self.page == Page::Settings).clicked() {
                                    self.page = Page::Settings;
                                }
                                ui.add_space(6.);
                                ui.label(
                                    RichText::new(format!("{} {}", tr("Version"), crate::VERSION))
                                        .size(11.)
                                        .color(muted(ui)),
                                );
                            });
                        });
                    });
            });
    }
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((ui.available_width() - 190.).max(180.), 0.),
                reading_layout(self.preferences.arabic),
                |ui| {
                    ui.label(
                        RichText::new(tr(match self.page {
                            Page::Media => "DEVICE WORKSPACE",
                            Page::Transfers => "EXPORT ACTIVITY",
                            Page::Settings => "PERSONALIZE YOUR WORKSPACE",
                            Page::Help => "GET CONNECTED",
                        }))
                        .size(10.)
                        .strong()
                        .color(muted(ui)),
                    );
                    let title = match self.page {
                        Page::Media => {
                            if self.album_overview {
                                tr("Albums")
                            } else if !self.album.is_empty() {
                                display(&self.album)
                            } else {
                                tr("Media library")
                            }
                        }
                        Page::Transfers => tr("Transfers"),
                        Page::Settings => tr("Settings"),
                        Page::Help => tr("Help"),
                    };
                    ui.label(RichText::new(title).size(29.).strong());
                    if self.page == Page::Media {
                        ui.label(
                            RichText::new(display(&self.title()))
                                .size(12.)
                                .color(muted(ui)),
                        );
                    }
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr(if ui.visuals().dark_mode {
                        "Light"
                    } else {
                        "Dark"
                    }))
                    .on_hover_text(tr("Appearance"))
                    .clicked()
                {
                    self.preferences.theme = if ui.visuals().dark_mode {
                        Theme::Light
                    } else {
                        Theme::Dark
                    };
                    self.save_preferences();
                }
                ui.label(RichText::new(tr("On your PC only")).color(TEAL).size(12.));
            });
        });
        ui.add_space(16.);
        ui.separator();
        ui.add_space(12.);
        if self.page == Page::Media {
            if !self.manifests.is_empty() {
                ui.label(RichText::new(tr("iPhone Shortcut")).color(TEAL));
            } else if let Some(catalog) = &self.catalog {
                banner(ui, &tr("BACKUP ALBUM SNAPSHOT"), &format!("{}: {}\n{}: {}\n{}", tr("Source"), catalog.source.display(), tr("Backup date (UTC)"), catalog.backup_date.clone().unwrap_or_else(||tr("Unknown - metadata unavailable")), tr("Membership is from this backup; media bytes come from the current workspace. Unmatched files are excluded.")), surface(ui));
            } else if matches!(self.workspace, Workspace::Device(_)) {
                ui.label(RichText::new(tr("Storage folders are not Photos albums. Use Load albums to import an album list or backup.")).size(11.).color(muted(ui)));
            }
        }
        if self.page == Page::Media && matches!(self.workspace, Workspace::Sample) {
            banner(
                ui,
                &tr("SAMPLE DATA"),
                &tr("Generated illustrations for exploring the interface."),
                surface(ui),
            );
        }
        if let Some(e) = self.error.clone() {
            banner(
                ui,
                &tr("NEEDS ATTENTION"),
                &crate::preferences::export_message(&e),
                surface(ui),
            );
            if ui.small_button(tr("Dismiss message")).clicked() {
                self.error = None;
            }
        }
        if let Some(n) = self.notice.clone() {
            banner(ui, &tr("UPDATE"), &n, surface(ui));
            if ui.small_button(tr("Dismiss update")).clicked() {
                self.notice = None;
            }
        }
    }
    fn empty(&mut self, ui: &mut egui::Ui) {
        ui.add_space(28.);
        egui::Frame::new().fill(surface(ui)).stroke(egui::Stroke::new(1.0_f32,LINE)).corner_radius(18).inner_margin(32.).show(ui,|ui|{
            ui.horizontal(|ui|{
                let (r,_)=ui.allocate_exact_size(Vec2::new(180.,230.),egui::Sense::hover());let p=ui.painter();
                p.circle_filled(r.center(),85.,Color32::from_rgb(229,241,236));
                let phone=egui::Rect::from_center_size(r.center(),Vec2::new(85.,152.));p.rect_filled(phone,15.,INK);
                p.rect_filled(phone.shrink(6.),10.,Color32::from_rgb(194,223,212));p.rect_filled(egui::Rect::from_center_size(phone.center_top()+Vec2::new(0.,9.),Vec2::new(30.,5.)),3.,INK);
                p.line_segment([phone.center_bottom(),phone.center_bottom()+Vec2::new(0.,31.)],egui::Stroke::new(3.0_f32,TEAL));
                ui.add_space(20.);ui.allocate_ui_with_layout(Vec2::new(ui.available_width(),0.),reading_layout(self.preferences.arabic),|ui|{
                    ui.label(RichText::new(tr("Make room for more memories.")).size(25.).strong());ui.add_space(8.);
                    ui.label(tr("Connect an iPhone or iPad with a USB data cable.\nUnlock it, then accept Trust or Allow on the device."));ui.add_space(18.);
                    if primary(ui,&tr(if self.devices.is_empty(){"Look for my device"}else{"Open my device"})).clicked(){if let Some(d)=self.devices.first().cloned(){self.open_workspace(Workspace::Device(d));}else{self.refresh_devices();}}
                    ui.add_space(6.);if ui.button(tr("Explore the sample collection")).clicked(){self.open_workspace(Workspace::Sample);}
                });
            });
        });
        ui.add_space(24.);
        ui.columns(3, |cols| {
            for (ui, (n, title, body)) in cols.iter_mut().zip([
                (
                    "01",
                    "Connect & trust",
                    "Install Apple Devices if Windows needs Apple USB support.",
                ),
                (
                    "02",
                    "Browse what is available",
                    "See exposed photos, videos and clearly named storage folders.",
                ),
                (
                    "03",
                    "Keep exposed media",
                    "Export locally with verified copies and a result for every file.",
                ),
            ]) {
                ui.label(RichText::new(n).size(13.).color(TEAL).strong());
                ui.label(RichText::new(tr(title)).strong());
                ui.add(egui::Label::new(RichText::new(tr(body)).size(12.).color(muted(ui))).wrap());
            }
        });
        if let Some(error) = &self.scan_error {
            ui.add_space(20.);
            ui.label(RichText::new(error).color(Color32::from_rgb(166, 77, 52)));
        }
        ui.add_space(22.);
    }
    fn select_album(&mut self, name: String) {
        self.thumb_worker.cancel_active();
        self.album = name;
        self.folder.clear();
        self.search.clear();
        self.extension.clear();
        self.filter = Filter::All;
        self.page = Page::Media;
        self.album_overview = false;
        self.fullscreen = false;
        self.preview = self.visible().first().map(|i| self.items[*i].key.clone());
        if let Some(key) = &self.preview {
            // A background poster may have reached a smaller download limit.
            // Selection gets a fresh, prioritised request with the selected limit.
            self.thumb_errors.remove(key);
            self.preview_attempted.remove(key);
        }
    }
    fn visible(&self) -> Vec<usize> {
        let query = self.search.to_lowercase();
        let mut visible: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                (self.album.is_empty() || m.albums.contains(&self.album))
                    && (self.folder.is_empty() || m.folder == self.folder)
                    && (query.is_empty()
                        || m.name.to_lowercase().contains(&query)
                        || m.folder.to_lowercase().contains(&query)
                        || m.albums.iter().any(|a| a.to_lowercase().contains(&query)))
                    && (self.extension.is_empty()
                        || m.name
                            .rsplit('.')
                            .next()
                            .unwrap_or("")
                            .eq_ignore_ascii_case(&self.extension))
                    && match self.filter {
                        Filter::All => m.kind != Kind::Sidecar,
                        Filter::Photos => m.kind == Kind::Photo,
                        Filter::Videos => m.kind == Kind::Video,
                        Filter::Sidecars => m.kind == Kind::Sidecar,
                    }
            })
            .map(|(i, _)| i)
            .collect();
        if self.only_unmatched {
            visible.retain(|i| !self.inspection.duplicates.contains_key(&self.items[*i].key));
        }
        if self.group_live && self.filter == Filter::All {
            let photos: HashSet<_> = visible
                .iter()
                .map(|i| self.items[*i].key.as_str())
                .collect();
            let hidden: HashSet<_> = self
                .pairs
                .iter()
                .filter(|(p, _)| photos.contains(p.as_str()))
                .map(|(_, v)| v.as_str())
                .collect();
            visible.retain(|i| !hidden.contains(self.items[*i].key.as_str()));
        }
        visible.sort_by(|a, b| self.media_order(&self.items[*a], &self.items[*b]));
        visible
    }
    fn media_order(&self, a: &Media, b: &Media) -> std::cmp::Ordering {
        let order = match self.sort {
            Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Sort::NameDesc => b.name.to_lowercase().cmp(&a.name.to_lowercase()),
            Sort::Largest => optional_order(a.size, b.size, true),
            Sort::Smallest => optional_order(a.size, b.size, false),
            Sort::Newest => optional_order(a.sort_date(), b.sort_date(), true)
                .then_with(|| b.name.to_lowercase().cmp(&a.name.to_lowercase())),
            Sort::Oldest => optional_order(a.sort_date(), b.sort_date(), false)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            Sort::Type => a.kind.label().cmp(b.kind.label()),
            Sort::TypeDesc => b.kind.label().cmp(a.kind.label()),
        };
        order.then(a.key.cmp(&b.key))
    }
    fn import_albums(&mut self) {
        self.show_backups = true;
    }
    fn import_shortcuts(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .set_title(tr("Import album list from iPhone Shortcut"))
            .add_filter("iPhone album list", &["txt"])
            .pick_files()
        else {
            return;
        };
        self.album_busy = true;
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = Self::read_shortcuts(&paths);
            let _ = tx.send(Event::Manifests(generation, result));
        });
    }
    fn read_shortcuts(paths: &[PathBuf]) -> Result<Vec<crate::manifest::Manifest>, String> {
        paths
            .iter()
            .map(|p| {
                if fs::metadata(p).map_err(|e| e.to_string())?.len() > 8 * 1024 * 1024 {
                    return Err("Album list exceeds 8 MB.".into());
                }
                crate::manifest::Manifest::parse(&fs::read(p).map_err(|e| e.to_string())?)
                    .map_err(|e| format!("{}: {e}", p.display()))
            })
            .collect()
    }
    fn album_source(&self, name: &str) -> String {
        if self.manifests.iter().any(|m| m.name == name) {
            tr("iPhone Shortcut")
        } else if let Some(c) = &self.catalog {
            format!(
                "{} · {}",
                tr("Backup"),
                c.backup_date.as_deref().unwrap_or("Unknown")
            )
        } else if matches!(self.workspace, Workspace::Sample) {
            tr("Sample albums")
        } else {
            tr("Connected device")
        }
    }
    fn load_backup(&mut self, path: PathBuf) {
        self.album_busy = true;
        self.show_backups = false;
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Albums(generation, albums::load(&path)));
        });
    }
    fn accept_shortcuts(&mut self) {
        let mut used: HashSet<String> = self.manifests.iter().map(|m| m.name.clone()).collect();
        for mut review in std::mem::take(&mut self.manifest_review) {
            let base = review.manifest.name.clone();
            let mut suffix = 2;
            while used.contains(&review.manifest.name) {
                review.manifest.name = format!("{base} ({suffix})");
                suffix += 1;
            }
            used.insert(review.manifest.name.clone());
            self.manifests.push(review.manifest);
        }
        self.catalog = None;
        for item in &mut self.items {
            item.albums.clear();
        }
        for manifest in &self.manifests {
            manifest.review(&self.items).apply(&mut self.items);
        }
        self.album.clear();
        self.album_overview = true;
    }
    fn album_import_dialogs(&mut self, ctx: &egui::Context) {
        if !self.manifest_review.is_empty() {
            let mut accept = false;
            let mut cancel = false;
            let dismissed = dialog(ctx, "album_review", &tr("Review album list"), 630., |ui| {
                ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                    ui.label(tr("Each list represents one album. iMazing Craft copies matched photos and videos from your device."));
                    egui::ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                        for review in &self.manifest_review {
                            let (matched, missing, ambiguous) = review.counts();
                            ui.heading(display(&review.manifest.name));
                            ui.label(format!("{}: {matched}  ·  {}: {missing}  ·  {}: {ambiguous}",
                                tr("Matched"), tr("Not found"), tr("Ambiguous")));
                            ui.collapsing(tr("Review files"), |ui| {
                                for (record, result) in review.manifest.records.iter().zip(&review.matches) {
                                    let status = match result {
                                        crate::manifest::Match::Matched(_) => "Matched",
                                        crate::manifest::Match::MatchedByDeviceCreated(_) => "Matched by Windows file creation time",
                                        crate::manifest::Match::NotFound => "Not found",
                                        crate::manifest::Match::Ambiguous => "Ambiguous",
                                    };
                                    ui.label(format!("{}  |  {}  |  {}", display(&record.base), record.date, tr(status)));
                                }
                            });
                        }
                    });
                    ui.label(tr("When capture time is missing, a unique name and exact Windows file creation time can match. Uncertain items stay unassigned."));
                    ui.horizontal(|ui| {
                        if ui.button(tr("Cancel")).clicked() { cancel = true; }
                        if primary(ui, &tr("Use matched items")).clicked() { accept = true; }
                    });
                });
            });
            if cancel || dismissed {
                self.manifest_review.clear();
            }
            if accept {
                self.accept_shortcuts();
            }
        }
        if self.show_backups {
            let mut close = false;
            let mut browse = false;
            let mut discover = false;
            let mut load = None;
            let mut advanced = false;
            let dismissed = dialog(
                ctx,
                "backup_picker",
                &tr("Load albums from backup"),
                640.,
                |ui| {
                    ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                    ui.label(tr("Review the device and backup date before loading."));
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!self.album_busy, egui::Button::new(tr("Find local backups"))).clicked() { discover = true; }
                        if ui.add_enabled(!self.album_busy, egui::Button::new(tr("Browse"))).clicked() { browse = true; }
                        if ui.button(tr("Close")).clicked() { close = true; }
                    });
                    if self.album_busy { ui.spinner(); }
                    egui::ScrollArea::vertical().max_height(360.).show(ui, |ui| {
                        if self.backup_choices.is_empty() {
                            ui.label(tr("No backups listed. Find local backups or browse to a custom location."));
                        }
                        for backup in &self.backup_choices {
                            ui.group(|ui| {
                                ui.label(display(&backup.device));
                                ui.label(backup.identity.as_deref().unwrap_or("Unknown device identifier"));
                                ui.label(format!("{}: {}", tr("Backup date (UTC)"), backup.date.as_deref().unwrap_or("Unknown")));
                                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| { ui.monospace(backup.path.display().to_string()); });
                                let compatible = matches!(&self.workspace, Workspace::Device(d) if backup.compatible(&d.id));
                                if let Some(problem) = &backup.problem { ui.label(tr(problem)); }
                                else if !compatible { ui.label(tr("This backup belongs to a different device, or its identity cannot be verified for this connection.")); }
                                if ui.add_enabled(compatible && !self.album_busy, egui::Button::new(tr("Load selected backup"))).clicked() {
                                    load = Some(backup.path.clone());
                                }
                            });
                        }
                    });
                    ui.collapsing(tr("Advanced: extracted Photos catalog"), |ui| {
                        ui.label(tr("Only use a trusted catalog from this device. An extracted catalog has no verified device identity."));
                        if ui.button(tr("Browse Photos.sqlite")).clicked() { advanced = true; }
                    });
                });
                },
            );
            if close || dismissed {
                self.show_backups = false;
            }
            if discover || browse {
                let path = if browse {
                    rfd::FileDialog::new().pick_folder()
                } else {
                    None
                };
                if discover || path.is_some() {
                    self.album_busy = true;
                    let tx = self.tx.clone();
                    let generation = self.generation;
                    std::thread::spawn(move || {
                        let choices = path
                            .map(|p| vec![crate::backups::inspect(&p)])
                            .unwrap_or_else(crate::backups::discover);
                        let _ = tx.send(Event::Backups(generation, choices));
                    });
                }
            }
            if advanced {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Photos catalog", &["sqlite"])
                    .pick_file()
                {
                    self.load_backup(path);
                }
            }
            if let Some(path) = load {
                self.load_backup(path);
            }
        }
    }
    fn album_gallery(&mut self, ui: &mut egui::Ui) {
        let names: BTreeSet<String> = self
            .items
            .iter()
            .flat_map(|m| m.albums.iter().cloned())
            .chain(
                self.catalog
                    .iter()
                    .flat_map(|c| c.albums.iter().map(|a| a.name.clone())),
            )
            .chain(self.manifests.iter().map(|m| m.name.clone()))
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.menu_button(tr("Load albums"), |ui| {
                let enabled = !self.album_busy && !self.loading && !self.exporting;
                ui.set_min_width(260.);
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(tr("Import album list from iPhone Shortcut")),
                    )
                    .clicked()
                {
                    ui.close_menu();
                    self.import_shortcuts();
                }
                if ui
                    .add_enabled(enabled, egui::Button::new(tr("Load albums from backup")))
                    .clicked()
                {
                    ui.close_menu();
                    self.import_albums();
                }
                ui.add_enabled(false, egui::Button::new(tr("From connected device")))
                    .on_disabled_hover_text(tr(
                        "Direct album membership has not been verified on this device.",
                    ));
            });
            if ui
                .add(egui::Button::new(tr("How to load albums")).min_size(Vec2::new(170., 38.)))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.help_return = Some(self.page);
                self.page = Page::Help;
            }
            if self.album_busy {
                ui.spinner();
                ui.label(tr("Reading album membership…"));
            }
        });
        ui.add_space(12.);
        ui.label(tr("Each list represents one album. iMazing Craft copies matched photos and videos from your device."));
        if names.is_empty() {
            ui.add_space(16.);
            ui.heading(tr("Your iPhone albums belong here"));
            ui.label(tr("Load an album list from Album Details Generic, or choose a compatible backup. Storage folders are kept separate."));
            if ui
                .add_enabled(
                    !self.album_busy && !self.loading && !self.exporting,
                    egui::Button::new(
                        RichText::new(tr("Import album list from iPhone Shortcut"))
                            .color(Color32::WHITE),
                    )
                    .fill(TEAL),
                )
                .clicked()
            {
                self.import_shortcuts();
            }
            if ui.button(tr("Load albums from backup")).clicked() {
                self.import_albums();
            }
            if ui.button(tr("Browse all available media")).clicked() {
                self.album_overview = false;
            }
            return;
        }
        let names: Vec<_> = names.into_iter().collect();
        let columns = ((ui.available_width() + 16.) / 220.).floor().max(1.) as usize;
        let width = (ui.available_width() - 16. * (columns - 1) as f32) / columns as f32;
        egui::ScrollArea::vertical()
            .id_salt("album_covers")
            .show_rows(
                ui,
                width * 0.76 + 102.,
                names.len().div_ceil(columns),
                |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            for col in 0..columns {
                                let Some(name) = names.get(row * columns + col) else {
                                    break;
                                };
                                let mut members: Vec<_> = self
                                    .items
                                    .iter()
                                    .filter(|m| m.kind != Kind::Sidecar && m.albums.contains(name))
                                    .cloned()
                                    .collect();
                                members.sort_by(|a, b| self.media_order(a, b));
                                if let Some(m) = members.first() {
                                    self.request_thumb(m);
                                }
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(width, width * 0.76 + 90.),
                                    egui::Sense::click(),
                                );
                                let p = ui.painter();
                                p.rect_filled(rect, 12., surface(ui));
                                if response.hovered() {
                                    p.rect_stroke(
                                        rect,
                                        12.,
                                        egui::Stroke::new(1.5_f32, TEAL),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let cover = egui::Rect::from_min_size(
                                    rect.min + Vec2::splat(7.),
                                    Vec2::new(width - 14., width * 0.76 - 7.),
                                );
                                p.rect_filled(cover, 8., placeholder(ui));
                                if let Some(m) = members.first() {
                                    if let Some(t) = self.textures.get(&m.key) {
                                        paint_image(p, t, cover, true);
                                    } else {
                                        p.text(
                                            cover.center(),
                                            egui::Align2::CENTER_CENTER,
                                            tr(if self.thumb_errors.contains_key(&m.key) {
                                                "Preview unavailable"
                                            } else {
                                                "Loading preview…"
                                            }),
                                            egui::FontId::proportional(12.),
                                            muted(ui),
                                        );
                                    }
                                }
                                let caption = egui::Rect::from_min_max(
                                    egui::pos2(rect.left() + 12., cover.bottom() + 12.),
                                    egui::pos2(rect.right() - 12., rect.bottom() - 12.),
                                );
                                let total = self
                                    .catalog
                                    .as_ref()
                                    .and_then(|c| c.albums.iter().find(|a| a.name == *name))
                                    .map(|a| a.assets.len())
                                    .or_else(|| {
                                        self.manifests
                                            .iter()
                                            .find(|m| m.name == *name)
                                            .map(|m| m.records.len())
                                    })
                                    .unwrap_or(members.len());
                                album_caption(
                                    ui,
                                    caption,
                                    name,
                                    Some(&format!(
                                        "{} {} / {}  ·  {}",
                                        members.len(),
                                        tr("available"),
                                        total,
                                        self.album_source(name)
                                    )),
                                );
                                let response = response.on_hover_text(format!(
                                    "{}\n{} {} / {}",
                                    display(name),
                                    members.len(),
                                    tr("available"),
                                    total
                                ));
                                if response.clicked() {
                                    self.select_album(name.clone());
                                }
                            }
                        });
                    }
                },
            );
    }
    fn media(&mut self, ui: &mut egui::Ui) {
        if matches!(self.workspace, Workspace::None) {
            self.empty(ui);
            return;
        }
        if self.loading {
            egui::Frame::new().fill(surface(ui)).stroke(egui::Stroke::new(1.0_f32, border(ui)))
                .corner_radius(14).inner_margin(24.).show(ui, |ui| {
                    ui.set_width((ui.available_width() - 4.).min(640.));
                    ui.label(RichText::new(tr("Reading the available media…")).size(20.).strong());
                    ui.label(RichText::new(tr("Discovering photos and videos. Previews appear when the scan finishes.")).color(muted(ui)));
                    ui.add_space(18.);
                    // The device does not report a total: an animated bar avoids a fictitious percentage.
                    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.), egui::Sense::hover());
                    ui.painter().rect_filled(bar, 4., placeholder(ui));
                    let phase = (ui.input(|i| i.time) as f32 * 0.55).fract();
                    let length = bar.width() * 0.3;
                    let left = bar.left() - length + phase * (bar.width() + length);
                    let segment = egui::Rect::from_min_size(egui::pos2(left, bar.top()), Vec2::new(length, bar.height())).intersect(bar);
                    ui.painter().rect_filled(segment, 4., TEAL);
                    ui.add_space(12.);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{} {}", self.library_progress.found, tr("media files found"))).strong());
                        ui.label(RichText::new(format!("{} {} · {}s", self.library_progress.checked, tr("items checked"), self.library_started.elapsed().as_secs())).color(muted(ui)));
                    });
                    ui.label(RichText::new(format!("{} {}", self.library_progress.folders, tr("folders queued"))).small().color(muted(ui)));
                    if !self.library_progress.current.is_empty() {
                        ui.add(egui::Label::new(RichText::new(format!("{}: {}", tr("Scanning"), display(&self.library_progress.current))).small().color(muted(ui))).truncate()).on_hover_text(display(&self.library_progress.current));
                    }
                    ui.add_space(10.);
                    let cancelling = self.browse_cancel.load(Ordering::Relaxed);
                    if ui.add_enabled(!cancelling, egui::Button::new(tr(if cancelling { "Cancelling…" } else { "Cancel" }))).clicked() {
                        self.browse_cancel.store(true, Ordering::Relaxed);
                    }
                    if self.library_started.elapsed().as_secs() >= 12 {
                        ui.label(RichText::new(tr("Keep your device unlocked and connected while reading media.")).small().color(muted(ui)));
                    }
                });
            ui.ctx().request_repaint_after(Duration::from_millis(33));
            return;
        }
        self.media_tools_bar(ui);
        if self.album_overview {
            self.album_gallery(ui);
            return;
        }

        let active_filters = usize::from(!self.search.trim().is_empty())
            + usize::from(self.filter != Filter::All)
            + usize::from(!self.extension.is_empty())
            + usize::from(!self.folder.is_empty());
        egui::Frame::new()
            .fill(surface(ui))
            .stroke(egui::Stroke::new(1_f32, border(ui)))
            .corner_radius(10)
            .inner_margin(12.)
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 36.;
                ui.spacing_mut().button_padding = Vec2::new(12., 8.);
                ui.spacing_mut().item_spacing = Vec2::new(8., 8.);
                ui.horizontal_wrapped(|ui| {
                    for (filter, label) in [
                        (Filter::All, "All media"),
                        (Filter::Photos, "Photos"),
                        (Filter::Videos, "Videos"),
                        (Filter::Sidecars, "Sidecars"),
                    ] {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(tr(label)).color(
                                    if self.filter == filter {
                                        Color32::WHITE
                                    } else {
                                        ui.visuals().text_color()
                                    },
                                ))
                                .selected(self.filter == filter)
                                .corner_radius(7),
                            )
                            .clicked()
                        {
                            self.filter = filter;
                        }
                    }
                    ui.separator();
                    for list in [false, true] {
                        if view_button(ui, list, self.list_view == list).clicked() {
                            self.list_view = list;
                        }
                    }
                });
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [ui.available_width().min(220.), 36.],
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(tr("Search media or albums"))
                            .margin(Vec2::new(10., 8.)),
                    );
                    let label = match self.sort {
                        Sort::Name => "Name: A–Z",
                        Sort::NameDesc => "Name: Z–A",
                        Sort::Newest => "Date: newest",
                        Sort::Oldest => "Date: oldest",
                        Sort::Largest => "Size: largest first",
                        Sort::Smallest => "Size: smallest first",
                        Sort::Type => "Media type: A–Z",
                        Sort::TypeDesc => "Media type: Z–A",
                    };
                    egui::ComboBox::from_id_salt("sort")
                        .width(245.)
                        .selected_text(format!("{} · {}", tr("Sort"), tr(label)))
                        .show_ui(ui, |ui| {
                            for (sort, label) in [
                                (Sort::Name, "Name: A–Z"),
                                (Sort::NameDesc, "Name: Z–A"),
                                (Sort::Newest, "Date: newest"),
                                (Sort::Oldest, "Date: oldest"),
                                (Sort::Largest, "Size: largest first"),
                                (Sort::Smallest, "Size: smallest first"),
                                (Sort::Type, "Media type: A–Z"),
                                (Sort::TypeDesc, "Media type: Z–A"),
                            ] {
                                ui.selectable_value(&mut self.sort, sort, tr(label));
                            }
                        });
                    let extensions: BTreeSet<_> = self
                        .items
                        .iter()
                        .filter_map(|m| m.name.rsplit('.').next().map(str::to_ascii_uppercase))
                        .collect();
                    egui::ComboBox::from_id_salt("formats")
                        .width(130.)
                        .selected_text(if self.extension.is_empty() {
                            tr("All formats")
                        } else {
                            self.extension.clone()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.extension,
                                String::new(),
                                tr("All formats"),
                            );
                            for ext in extensions {
                                ui.selectable_value(&mut self.extension, ext.clone(), ext);
                            }
                        });
                    let reset = if active_filters > 0 {
                        format!("{} ({active_filters})", tr("Reset filters"))
                    } else {
                        tr("Reset filters")
                    };
                    if ui
                        .add_enabled(active_filters > 0, egui::Button::new(reset))
                        .clicked()
                    {
                        self.search.clear();
                        self.filter = Filter::All;
                        self.extension.clear();
                        self.folder.clear();
                    }
                });
                ui.add_space(8.);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let album_action = self.selected.is_empty() && !self.album.is_empty();
                    let enabled = !self.exporting
                        && (!self.selected.is_empty()
                            || (album_action
                                && self.items.iter().any(|m| m.albums.contains(&self.album))));
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(
                                RichText::new(tr(if album_action {
                                    "Export album"
                                } else {
                                    "Export selected"
                                }))
                                .color(Color32::WHITE),
                            )
                            .fill(TEAL),
                        )
                        .clicked()
                    {
                        if album_action {
                            self.selected = self
                                .items
                                .iter()
                                .filter(|m| m.albums.contains(&self.album))
                                .map(|m| m.key.clone())
                                .collect();
                            self.export_album = Some(self.album.clone());
                        } else {
                            self.export_album =
                                (!self.album.is_empty()).then(|| self.album.clone());
                        }
                        self.show_export = Some(Mode::Selected);
                    }
                    if ui
                        .add_enabled(
                            !self.exporting && !self.visible().is_empty(),
                            egui::Button::new(tr("Export new items")),
                        )
                        .clicked()
                    {
                        self.export_album = (!self.album.is_empty()).then(|| self.album.clone());
                        self.show_export = Some(Mode::New);
                    }
                    if ui
                        .add_enabled(
                            !self.exporting && !self.preview_busy,
                            egui::Button::new(tr("↻ Refresh")),
                        )
                        .clicked()
                    {
                        self.refresh_workspace();
                    }
                    if self.preview.is_some()
                        && ui.ctx().screen_rect().width() < 1100.
                        && ui.button(tr("Expand preview")).clicked()
                    {
                        self.fullscreen = true;
                    }
                    if active_filters > 0 {
                        ui.label(
                            RichText::new(format!("{} · {active_filters}", tr("Filters active")))
                                .size(12.)
                                .color(TEAL),
                        );
                    }
                });
            });
        ui.add_space(10.);
        if self.album.is_empty() {
            ui.collapsing(tr("Storage folders (not albums)"), |ui| {
                let folders: BTreeSet<_> = self.items.iter().map(|m| m.folder.clone()).collect();
                egui::ComboBox::from_id_salt("folders")
                    .selected_text(if self.folder.is_empty() {
                        tr("All storage folders")
                    } else {
                        display(&self.folder)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.folder,
                            String::new(),
                            tr("All storage folders"),
                        );
                        for f in folders {
                            ui.selectable_value(&mut self.folder, f.clone(), display(&f));
                        }
                    });
            });
        }
        let visible = self.visible();
        ui.horizontal_wrapped(|ui| {
            let mut all = !visible.is_empty()
                && visible
                    .iter()
                    .all(|i| self.selected.contains(&self.items[*i].key));
            if check_option(ui, &mut all, tr("Select all shown")).changed() {
                for i in &visible {
                    if all {
                        self.selected.insert(self.items[*i].key.clone());
                    } else {
                        self.selected.remove(&self.items[*i].key);
                    }
                }
            }
            ui.label(
                RichText::new(format!(
                    "{} {}  ·  {} {}",
                    visible.len(),
                    tr("items"),
                    self.selected.len(),
                    tr("selected")
                ))
                .size(12.)
                .color(muted(ui)),
            );
            if !self.selected.is_empty() && ui.small_button(tr("Clear selection")).clicked() {
                self.selected.clear();
            }
        });
        ui.add_space(4.);
        if visible.is_empty() {
            ui.add_space(30.);
            ui.heading(tr("No matching files"));
            ui.label(tr("Try a different search, media type or format. Album items must also be available on this device."));
        } else if self.list_view {
            self.media_table(ui, &visible);
        } else {
            let columns = ((ui.available_width() + 12.) / self.preferences.tile_size)
                .floor()
                .max(1.) as usize;
            let width = (ui.available_width() - 10. * (columns - 1) as f32) / columns as f32;
            let row_height = width * 0.72 + 64.;
            virtual_rows(
                ui,
                row_height - 10.,
                visible.len().div_ceil(columns),
                |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            for col in 0..columns {
                                let Some(i) = visible.get(row * columns + col) else {
                                    break;
                                };
                                let m = self.items[*i].clone();
                                self.request_thumb(&m);
                                let selected = self.selected.contains(&m.key);
                                let focused = self.preview.as_ref() == Some(&m.key);
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(width, row_height - 10.),
                                    egui::Sense::click(),
                                );
                                let p = ui.painter();
                                p.rect_filled(rect, 10., surface(ui));
                                p.rect_stroke(
                                    rect,
                                    10.,
                                    egui::Stroke::new(
                                        if selected || focused {
                                            2.0_f32
                                        } else {
                                            1.0_f32
                                        },
                                        if selected || focused {
                                            TEAL
                                        } else {
                                            border(ui)
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                let image_rect = egui::Rect::from_min_size(
                                    rect.min + Vec2::splat(5.),
                                    Vec2::new(width - 10., width * 0.72 - 5.),
                                );
                                p.rect_filled(image_rect, 7., placeholder(ui));
                                if let Some(t) = self.textures.get(&m.key) {
                                    paint_image(p, t, image_rect, false);
                                } else {
                                    p.text(
                                        image_rect.center() - Vec2::new(0., 10.),
                                        egui::Align2::CENTER_CENTER,
                                        if m.kind == Kind::Video {
                                            "▶"
                                        } else {
                                            m.name.rsplit('.').next().unwrap_or("PHOTO")
                                        },
                                        egui::FontId::proportional(19.),
                                        muted(ui),
                                    );
                                    p.text(
                                        image_rect.center() + Vec2::new(0., 18.),
                                        egui::Align2::CENTER_CENTER,
                                        tr(if self.thumb_errors.contains_key(&m.key) {
                                            "Preview unavailable"
                                        } else {
                                            "Loading preview…"
                                        }),
                                        egui::FontId::proportional(10.),
                                        muted(ui),
                                    );
                                }
                                if m.kind == Kind::Video {
                                    let badge = egui::Rect::from_min_size(
                                        image_rect.right_bottom() - Vec2::new(65., 25.),
                                        Vec2::new(60., 20.),
                                    );
                                    p.rect_filled(badge, 5., Color32::from_black_alpha(170));
                                    p.text(
                                        badge.center(),
                                        egui::Align2::CENTER_CENTER,
                                        tr("▶ Video"),
                                        egui::FontId::proportional(10.),
                                        Color32::WHITE,
                                    );
                                }
                                let check = egui::Rect::from_min_size(
                                    rect.min + Vec2::splat(12.),
                                    Vec2::splat(21.),
                                );
                                paint_checkbox(p, check, selected, false);
                                let name = display(&m.name);
                                let galley = p.layout_no_wrap(
                                    name,
                                    egui::FontId::proportional(13.),
                                    ui.visuals().text_color(),
                                );
                                p.with_clip_rect(egui::Rect::from_min_size(
                                    egui::pos2(rect.left() + 11., image_rect.bottom() + 7.),
                                    Vec2::new(width - 22., 20.),
                                ))
                                .galley(
                                    egui::pos2(rect.left() + 11., image_rect.bottom() + 8.),
                                    galley,
                                    ui.visuals().text_color(),
                                );
                                p.text(
                                    egui::pos2(rect.left() + 11., image_rect.bottom() + 38.),
                                    egui::Align2::LEFT_CENTER,
                                    format!(
                                        "{} · {}",
                                        self.media_kind(&m),
                                        m.size
                                            .map(model::bytes)
                                            .unwrap_or_else(|| tr("Unknown size"))
                                    ),
                                    egui::FontId::proportional(10.),
                                    muted(ui),
                                );
                                if response.clicked() {
                                    if response
                                        .interact_pointer_pos()
                                        .is_some_and(|p| check.contains(p))
                                        || ui.input(|i| i.modifiers.ctrl)
                                    {
                                        if !self.selected.remove(&m.key) {
                                            self.selected.insert(m.key.clone());
                                        }
                                    } else {
                                        self.preview = Some(m.key.clone());
                                    }
                                }
                                if response.double_clicked() {
                                    self.preview = Some(m.key.clone());
                                    self.fullscreen = true;
                                }
                                response.on_hover_text(format!(
                                    "{}\n{}\n{}",
                                    display(&m.name),
                                    display(&m.folder),
                                    tr("Click to inspect · Double-click for large preview")
                                ));
                            }
                        });
                    }
                },
            );
        }
    }
    /// Fixed-height rows with aligned columns; fills the space left in the window.
    fn media_table(&mut self, ui: &mut egui::Ui, visible: &[usize]) {
        const ROW: f32 = 58.;
        type Column = (&'static str, f32, Option<(Sort, Sort)>);
        let arabic = self.preferences.arabic;
        let total = ui.available_width();
        // Fixed columns first; optional ones drop out on narrow windows.
        let mut columns: Vec<Column> = vec![
            ("", 34., None),
            ("", 62., None),
            ("Filename", 0., Some((Sort::Name, Sort::NameDesc))),
            ("Media type", 96., Some((Sort::Type, Sort::TypeDesc))),
            ("Size", 92., Some((Sort::Smallest, Sort::Largest))),
            ("Storage folder", 170., None),
            ("Date", 180., Some((Sort::Oldest, Sort::Newest))),
        ];
        let fixed = |c: &[Column]| c.iter().map(|c| c.1).sum::<f32>();
        // Storage folders stay labelled longest; the type also shows on the thumbnail.
        for optional in ["Media type", "Date", "Storage folder"] {
            if total - fixed(&columns) < 200. {
                columns.retain(|c| c.0 != optional);
            }
        }
        let flex = (total - fixed(&columns)).max(140.);
        for c in &mut columns {
            if c.0 == "Filename" {
                c.1 = flex;
            }
        }
        // Column rectangles within a row, mirrored for right-to-left reading.
        let spans = |row: egui::Rect| -> Vec<egui::Rect> {
            let mut x = 0.;
            columns
                .iter()
                .map(|c| {
                    let (left, right) = if arabic {
                        (row.right() - x - c.1, row.right() - x)
                    } else {
                        (row.left() + x, row.left() + x + c.1)
                    };
                    x += c.1;
                    egui::Rect::from_min_max(
                        egui::pos2(left, row.top()),
                        egui::pos2(right, row.bottom()),
                    )
                })
                .collect()
        };
        let align = if arabic {
            egui::Align2::RIGHT_CENTER
        } else {
            egui::Align2::LEFT_CENTER
        };
        let text_at = |r: egui::Rect| -> egui::Pos2 {
            if arabic {
                egui::pos2(r.right() - 8., r.center().y)
            } else {
                egui::pos2(r.left() + 8., r.center().y)
            }
        };
        // Header with sortable column titles.
        let (header, _) = ui.allocate_exact_size(Vec2::new(total, 30.), egui::Sense::hover());
        ui.painter().rect_filled(header, 6., placeholder(ui));
        for (c, r) in columns.iter().zip(spans(header)) {
            if c.0.is_empty() {
                continue;
            }
            let mut label = tr(c.0);
            if let Some((asc, desc)) = c.2 {
                if self.sort == asc {
                    label.push_str(" ↑");
                } else if self.sort == desc {
                    label.push_str(" ↓");
                }
                let response =
                    ui.interact(r, ui.id().with(("table_head", c.0)), egui::Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(r.shrink(2.), 4., surface(ui));
                }
                if response.clicked() {
                    self.sort = if self.sort == asc { desc } else { asc };
                }
            }
            ui.painter()
                .with_clip_rect(r.shrink2(Vec2::new(4., 0.)))
                .text(
                    text_at(r),
                    align,
                    label,
                    egui::FontId::proportional(12.),
                    muted(ui),
                );
        }
        ui.add_space(4.);
        virtual_rows(ui, ROW, visible.len(), |ui, range| {
            for row in range {
                let m = self.items[visible[row]].clone();
                self.request_thumb(&m);
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(total, ROW), egui::Sense::click());
                let card = rect.shrink2(Vec2::new(0., 2.));
                let selected = self.selected.contains(&m.key);
                let focused = self.preview.as_ref() == Some(&m.key);
                let p = ui.painter();
                p.rect_filled(card, 8., surface(ui));
                if selected || focused || response.hovered() {
                    p.rect_stroke(
                        card,
                        8.,
                        egui::Stroke::new(
                            if selected || focused {
                                1.5_f32
                            } else {
                                1.0_f32
                            },
                            if selected || focused {
                                TEAL
                            } else {
                                border(ui)
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                let cells = spans(card);
                let check_cell = cells[0];
                let check = egui::Rect::from_center_size(check_cell.center(), Vec2::splat(20.));
                let hover_check = response
                    .hover_pos()
                    .is_some_and(|pos| check_cell.contains(pos));
                paint_checkbox(p, check, selected, hover_check);
                let thumb = egui::Rect::from_center_size(cells[1].center(), Vec2::new(54., 42.));
                p.rect_filled(thumb, 5., placeholder(ui));
                if let Some(t) = self.textures.get(&m.key) {
                    paint_image(p, t, thumb, true);
                } else {
                    p.text(
                        thumb.center(),
                        egui::Align2::CENTER_CENTER,
                        if m.kind == Kind::Video {
                            "▶"
                        } else if self.thumb_errors.contains_key(&m.key) {
                            "—"
                        } else {
                            "…"
                        },
                        egui::FontId::proportional(13.),
                        muted(ui),
                    );
                }
                for (r, c) in cells.iter().zip(columns.iter()).skip(2) {
                    let (text, strong) = match c.0 {
                        "Filename" => (display(&m.name), true),
                        "Media type" => (self.media_kind(&m), false),
                        "Size" => (
                            m.size
                                .map(model::bytes)
                                .unwrap_or_else(|| tr("Unknown size")),
                            false,
                        ),
                        "Storage folder" => (display(&m.folder), false),
                        _ => (
                            m.sort_date()
                                .map(model::date_label)
                                .unwrap_or_else(|| tr("Unknown")),
                            false,
                        ),
                    };
                    p.with_clip_rect(r.shrink2(Vec2::new(4., 0.))).text(
                        text_at(*r),
                        align,
                        text,
                        egui::FontId::proportional(if strong { 13. } else { 12. }),
                        if strong {
                            ui.visuals().text_color()
                        } else {
                            muted(ui)
                        },
                    );
                }
                if response.clicked() {
                    if response
                        .interact_pointer_pos()
                        .is_some_and(|p| check_cell.contains(p))
                        || ui.input(|i| i.modifiers.ctrl)
                    {
                        if !self.selected.remove(&m.key) {
                            self.selected.insert(m.key.clone());
                        }
                    } else {
                        self.preview = Some(m.key.clone());
                    }
                }
                if response.double_clicked() {
                    self.preview = Some(m.key.clone());
                    self.fullscreen = true;
                }
                response.on_hover_text(format!(
                    "{}\n{}\n{}",
                    display(&m.name),
                    display(&m.folder),
                    tr("Click to inspect · Double-click for large preview")
                ));
            }
        });
    }
    fn preview_panel(&mut self, ctx: &egui::Context) {
        let Some(m) = self
            .preview
            .as_ref()
            .and_then(|key| self.items.iter().find(|m| &m.key == key))
            .cloned()
        else {
            return;
        };
        let panel = if self.preferences.arabic {
            egui::SidePanel::left("inspector")
        } else {
            egui::SidePanel::right("inspector")
        };
        panel.exact_width(280.).resizable(false).frame(egui::Frame::new().fill(if ctx.style().visuals.dark_mode{Color32::from_rgb(25,33,47)}else{Color32::WHITE}).inner_margin(20.)).show(ctx,|ui|{
            ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
            ui.add_space(18.);ui.horizontal(|ui|{ui.label(RichText::new(tr("PREVIEW")).size(10.).strong().color(muted(ui)));if ui.small_button(tr("Close")).clicked(){self.preview=None;}});
            ui.add_space(12.);self.ensure_selected_preview();self.request_thumb(&m);
            let(r,response)=ui.allocate_exact_size(Vec2::new(ui.available_width(),230.),egui::Sense::click());
            ui.painter().rect_filled(r,10.,placeholder(ui));
            if let Some(t)=self.textures.get(&m.key){paint_image(ui.painter(),t,r,false);}else{ui.painter().text(r.center(),egui::Align2::CENTER_CENTER,tr(if self.pending.contains(&m.key)||self.preview_busy{"Loading preview…"}else{"Preview unavailable"}),egui::FontId::proportional(13.),muted(ui));}
            if response.clicked(){self.fullscreen=true;}
            ui.horizontal(|ui|{if ui.button(tr("←")).clicked(){self.step_preview(-1);}if ui.button(tr("Expand preview")).clicked(){self.fullscreen=true;}if ui.button(tr("→")).clicked(){self.step_preview(1);}});
            ui.add_space(8.);ui.label(RichText::new(display(&m.name)).size(18.).strong());
            ui.add_space(10.);ui.separator();ui.add_space(8.);
            egui::ScrollArea::vertical().id_salt("details_scroll").max_height((ui.available_height()-110.).max(70.)).show(ui,|ui|{
                detail(ui,&tr("Type"),&self.media_kind(&m));detail(ui,&tr("Size"),&m.size.map(model::bytes).unwrap_or_else(||tr("Unknown size")));
                detail(ui,&tr("Albums"),&if m.albums.is_empty(){tr("No album membership available")}else{display(&m.albums.join(", "))});
                detail(ui,&tr("Storage folder"),&display(&m.folder));
                if let Some(video) = self.pairs.get(&m.key) {
                    detail(ui, &tr("Live Photo"), &tr("Confirmed by matching embedded identifiers"));
                    if let Some(v) = self.items.iter().find(|i| &i.key == video) { detail(ui,&tr("Motion file"),&display(&v.name)); }
                }
                if let Some(path) = self.inspection.duplicates.get(&m.key) { detail(ui,&tr("Already on PC"),&display(&path.display().to_string())); }
                if let Some(text) = self.inspection.metadata.get(&m.key).and_then(|d| d.date_text.as_ref()) {
                    detail(ui,&tr("Embedded capture date"),text);
                } else if let Some(captured) = m.captured {
                    detail(ui,&tr("Capture date"),&model::date_label(captured));
                } else if let Some(created) = m.device_created {
                    detail(ui,&tr("Added to device"),&model::date_label(created));
                } else {
                    detail(ui,&tr("Capture date"),&tr("Unknown - metadata unavailable"));
                }
                if let Some(e)=self.thumb_errors.get(&m.key){hint(ui,"Preview needs attention", DEVICE_RECOVERY);ui.label(RichText::new(crate::preferences::export_message(e)).size(12.).color(muted(ui)));if ui.small_button(tr("Retry preview")).clicked(){self.thumb_errors.remove(&m.key);self.thumb_failures.remove(&m.key);self.preview_attempted.remove(&m.key);self.request_thumb(&m);}}
                if m.sample{ui.label(RichText::new(tr("Generated sample")).color(TEAL));}
            });
            ui.add_space(12.);
            // Selection starts preview preparation automatically.
            if ui.add_enabled(!self.preview_busy&&!self.exporting,egui::Button::new(tr(if m.kind==Kind::Video{"▶ Play"}else{"Open full-resolution copy"})).min_size(Vec2::new(ui.available_width(),38.))).clicked(){self.open_original(m.clone());}

            if m.kind == Kind::Video {
                ui.label(RichText::new(format!("{} · {}", tr("Play prepares a local copy"), m.size.map(model::bytes).unwrap_or_else(|| tr("Unknown size")))).size(11.).color(muted(ui)));
            }
            ui.label(RichText::new(tr("Opens a verified local copy in your Windows viewer. HEIC and video playback require a compatible codec.")).size(10.).color(muted(ui)));
            if self.preview_busy {
                ui.spinner();
                if let Some(p) = &self.preview_progress {
                    let fraction = p.item_size.filter(|n| *n > 0).map(|n| p.bytes as f32 / n as f32);
                    ui.add(egui::ProgressBar::new(fraction.unwrap_or(0.).clamp(0., 1.))
                        .text(format!("{} / {}", model::bytes(p.bytes), p.item_size.map(model::bytes).unwrap_or_else(|| tr("Unknown size")))));
                }
                if ui.button(tr("Cancel preview")).clicked() {
                    self.preview_cancel.store(true, Ordering::Relaxed);
                }
            }
            });
        });
    }
    fn step_preview(&mut self, delta: isize) {
        let visible = self.visible();
        if visible.is_empty() {
            return;
        }
        let current = visible
            .iter()
            .position(|i| self.preview.as_ref() == Some(&self.items[*i].key))
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(visible.len() as isize) as usize;
        self.preview = Some(self.items[visible[next]].key.clone());
    }
    fn large_preview(&mut self, ctx: &egui::Context) {
        if !self.fullscreen {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.fullscreen = false;
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            self.step_preview(1);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            self.step_preview(-1);
        }
        let Some(m) = self
            .preview
            .as_ref()
            .and_then(|k| self.items.iter().find(|m| &m.key == k))
            .cloned()
        else {
            self.fullscreen = false;
            return;
        };
        let mut open = true;
        let dismissed = dialog(ctx, "large_preview", &tr("Media preview"), 860., |ui| {
            self.request_thumb(&m);
            ui.label(RichText::new(display(&m.name)).strong().size(18.));
            let (r, _) = ui.allocate_exact_size(
                Vec2::new(
                    ui.available_width(),
                    (ctx.screen_rect().height() - 300.).clamp(180., 480.),
                ),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(r, 10., Color32::from_rgb(12, 17, 25));
            if let Some(t) = self.textures.get(&m.key) {
                paint_image(ui.painter(), t, r, false);
            } else {
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    tr("Preview unavailable"),
                    egui::FontId::proportional(16.),
                    Color32::WHITE,
                );
            }
            ui.horizontal(|ui| {
                if ui.button(tr("←")).clicked() {
                    self.step_preview(-1);
                }
                if ui.button(tr("→")).clicked() {
                    self.step_preview(1);
                }
                if ui
                    .add_enabled(
                        !self.preview_busy && !self.exporting,
                        egui::Button::new(tr(if m.kind == Kind::Video {
                            "Play video in Windows"
                        } else {
                            "Open full-resolution copy"
                        })),
                    )
                    .clicked()
                {
                    self.open_original(m.clone());
                }
                ui.label(tr("Arrow keys to navigate · Esc to close"));
            });
        });
        open &= !dismissed;
        self.fullscreen = open;
    }
    fn save_preferences(&mut self) {
        self.preferences.companions = self.include_pairs;
        if self.screenshot.is_none() {
            if let Err(e) = self.preferences.save() {
                self.error = Some(e);
            }
        }
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        let before = serde_json::to_string(&self.preferences).unwrap_or_default();
        egui::ScrollArea::vertical().show(ui,|ui|{
            settings_section(ui,"Appearance","Make iMazing Craft feel at home.",|ui|{
                ui.horizontal_wrapped(|ui|{for(theme,label)in[(Theme::Light,"Light"),(Theme::Dark,"Dark"),(Theme::System,"System")]{radio_choice(ui, &mut self.preferences.theme, theme, &tr(label));}});
                ui.add_space(16.);
                ui.label(RichText::new(tr("Media thumbnail size")).strong());
                ui.label(RichText::new(tr("Changes photo and video tile size in All media grid view. Larger tiles show more detail; smaller tiles fit more items.")).size(12.).color(muted(ui)));
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    for (size, label) in [(150., "Small"), (205., "Medium"), (300., "Large")] {
                        radio_choice(ui, &mut self.preferences.tile_size, size, &tr(label));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 100.).clamp(110., 280.);
                    ui.add(egui::Slider::new(&mut self.preferences.tile_size,150.0..=300.0).step_by(5.).suffix(" px").text(tr("Preferred width")));
                    if ui.small_button(tr("Reset")).clicked() { self.preferences.tile_size = Preferences::default().tile_size; }
                });
                let size = self.preferences.tile_size;
                ui.add_space(10.);
                ui.label(RichText::new(tr("Live size preview")).size(12.).color(muted(ui)));
                let height = (size * 0.72).round();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(size.min(ui.available_width()), height + 28.), egui::Sense::hover());
                ui.painter().rect_filled(rect, 8., placeholder(ui));
                let image = egui::Rect::from_min_max(rect.min + Vec2::splat(5.), rect.right_bottom() - Vec2::new(5., 28.));
                if let Some(texture) = self.textures.values().next() { paint_image(ui.painter(), texture, image, true); }
                else { ui.painter().text(image.center(), egui::Align2::CENTER_CENTER, tr("Photo / Video"), egui::FontId::proportional(14.), muted(ui)); }
                ui.painter().text(egui::pos2(rect.center().x, rect.bottom() - 14.), egui::Align2::CENTER_CENTER, format!("{:.0} px", size), egui::FontId::proportional(12.), muted(ui));
                ui.add_space(8.);
                ui.label(RichText::new(tr("The grid adjusts tile widths to fit your window." )).size(12.).color(muted(ui)));
                ui.label(RichText::new(tr("Applies immediately. Original files, export quality, album covers and list view stay the same.")).size(12.).color(muted(ui)));
                if ui.button(tr("View media grid")).clicked() { self.page = Page::Media; self.album_overview = false; self.list_view = false; }
            });
            settings_section(ui,"Language","Choose the language for your workspace.",|ui|{
                ui.horizontal_wrapped(|ui|{radio_choice(ui, &mut self.preferences.arabic,false,"English");radio_choice(ui, &mut self.preferences.arabic,true,&display("العربية"));});
                ui.label(RichText::new(tr("Language and appearance apply immediately and are remembered on this PC.")).size(12.).color(muted(ui)));
            });
            settings_section(ui,"Export preferences","Keep your memories together.",|ui|{
                if check_option(ui, &mut self.include_pairs,tr("Include companion photo, video and sidecar files")).changed(){self.preferences.companions=self.include_pairs;}
                ui.label(RichText::new(tr("Original filenames and formats are preserved. Existing files are never overwritten; copies are verified before completion.")).size(12.).color(muted(ui)));
            });
            settings_section(ui,"About iMazing Craft","Private by design.",|ui|{ui.label(tr("A local media workspace for iPhone and iPad. No accounts, uploads or changes to your device."));ui.label(RichText::new(tr("Physical-device compatibility remains to be verified. Albums from backups reflect the backup date.")).size(12.).color(muted(ui)));});
        });
        if before != serde_json::to_string(&self.preferences).unwrap_or_default() {
            self.save_preferences();
        }
    }
    fn open_original(&mut self, item: Media) {
        self.prepare_original(item, true);
    }
    fn prepare_original(&mut self, item: Media, open_viewer: bool) {
        if self.inspecting {
            return;
        }
        let Some(temp) = &self.temp else {
            self.error = Some("No private temporary folder is available.".into());
            return;
        };

        if self.preview_busy {
            return;
        }
        // At most 2 GiB of retained playback files, plus a single bounded copy.
        let Some(size) = item.size.filter(|n| *n <= 2 * 1024 * 1024 * 1024) else {
            self.thumb_errors.insert(
                item.key.clone(),
                tr("Export this large or unknown-size file to play it."),
            );
            return;
        };
        let mut used = 0u64;
        let mut folders = Vec::new();
        if let Ok(entries) = fs::read_dir(&temp.0) {
            for entry in entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("preview-"))
            {
                let bytes = fs::read_dir(entry.path())
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|f| f.metadata().ok())
                    .map(|m| m.len())
                    .sum::<u64>();
                used += bytes;
                folders.push((entry.path(), bytes));
            }
        }
        folders.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, bytes) in folders {
            if used.saturating_add(size) <= 2 * 1024 * 1024 * 1024 {
                break;
            }
            if fs::remove_dir_all(path).is_ok() {
                used = used.saturating_sub(bytes);
            }
        }
        if used.saturating_add(size) > 2 * 1024 * 1024 * 1024 {
            self.thumb_errors.insert(
                item.key.clone(),
                tr("Close the Windows player to free preview storage."),
            );
            return;
        }
        let dest = temp.0.join(format!("preview-{}", export::stamp()));
        if let Err(e) = fs::create_dir(&dest) {
            self.error = Some(e.to_string());
            return;
        }
        self.preview_cancel.store(true, Ordering::Relaxed);
        self.preview_cancel = Arc::new(AtomicBool::new(false));
        self.preview_request += 1;
        self.preview_busy = true;
        self.preview_attempted.insert(item.key.clone());
        self.preview_job = Some(item.key.clone());
        self.preview_progress = None;
        let request = self.preview_request;
        let generation = self.generation;
        let cancel = self.preview_cancel.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let key = item.key.clone();
            let run = export::export(
                vec![item.clone()],
                dest.clone(),
                Mode::Selected,
                cancel.clone(),
                move |p| {
                    let _ = progress_tx.send(Event::PreviewProgress(generation, request, p));
                },
            );
            let result = run.outcomes.first().ok_or_else(|| "No file was returned.".to_string())
                .and_then(|r| {
                    if cancel.load(Ordering::Relaxed) { return Err("Preview cancelled.".into()); }
                    if !matches!(r.status, Status::Copied | Status::AlreadyCopied) {
                        return Err(r.reason.clone());
                    }
                    let path = PathBuf::from(&r.destination);
                    let local = Media { source: model::Source::Local(path.clone()), ..item };
                    let image = source::local_poster(&local, 960);
                    // Playback can be supported even when Windows has no poster decoder.
                    let image = match image {
                        Ok(image) => image,
                        Err(_) if open_viewer => egui::ColorImage::new([1, 1], Color32::TRANSPARENT),
                        Err(_) => return Err("Unsupported preview format. Use a compatible Windows codec or export the original.".into()),
                    };

                    if image.size != [1,1] { crate::preview::store(&local, &image); }
                    Ok((image, if open_viewer { Some(path) } else { None }))
                });

            if !open_viewer || result.is_err() || cancel.load(Ordering::Relaxed) {
                let _ = fs::remove_dir_all(&dest);
            }
            let _ = tx.send(Event::PreviewDone(generation, request, key, result));
        });
    }
    fn export_dialog(&mut self, ctx: &egui::Context) {
        let Some(mode) = self.show_export else {
            return;
        };
        let mut close = false;
        let mut start = false;
        let dismissed = dialog(
            ctx,
            "export_options",
            &tr("Keep a copy, your way"),
            540.,
            |ui| {
                ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
            let selected:HashSet<String>=match mode{Mode::Selected=>self.selected.clone(),Mode::New=>self.visible().iter().map(|i|self.items[*i].key.clone()).collect()};
            let selected = self.expand_pairs(selected);
            let count=if self.include_pairs{model::include_companions(&self.items,&selected).len()}else{selected.len()};
            ui.label(RichText::new(tr(match mode{Mode::Selected=>"Export selected",Mode::New=>"Export new items"})).size(22.).strong());
            ui.label(format!("{count} {}",tr("files, including any enabled companions.")));
            if matches!(mode,Mode::New){ui.label(tr("Checks every shown file against this destination. Prior copies are rechecked with SHA-256, including the source stream."));}
            ui.add_space(10.);
            egui::Frame::new().fill(placeholder(ui)).inner_margin(14.).show(ui,|ui|{ui.label(RichText::new(tr("Original format · Original filename")).strong());ui.label(tr("Existing files are kept. A numbered name is used when contents differ. Stillport cannot change the format supplied by the device; choose Keep Originals on your iPhone or iPad."));});
            check_option(ui, &mut self.export_options.date_folders, tr("Organise into year and month folders"));
            if self.export_options.date_folders { ui.label(RichText::new(tr("Reads embedded dates while exporting. Falls back to the added-to-device date, then Unknown date. Album folders stay outside date folders.")).small().color(muted(ui))); }
            check_option(ui, &mut self.export_options.jpeg, tr("Also create JPG copies of HEIC photos"));
            check_option(ui, &mut self.export_options.mp4, tr("Also create compatible MP4 copies of videos"));
            if self.export_options.jpeg || self.export_options.mp4 {
                ui.label(RichText::new(tr("Originals are always kept. Compatible copies are lossy and may omit HDR, depth, edits, metadata and Live Photo playback. HEIC decoding needs a Windows codec.")).small().color(muted(ui)));
            }
            if self.export_options.mp4 {
                ui.horizontal_wrapped(|ui| { ui.label(tr("Video converter")); if let Some(p) = &self.export_options.ffmpeg { path_label(ui,p); }
                    if ui.button(tr("Choose FFmpeg…")).clicked() { self.export_options.ffmpeg = rfd::FileDialog::new().add_filter("FFmpeg", &["exe"]).pick_file(); }
                });
                ui.label(RichText::new(tr("Uses your local FFmpeg with H.264 and AAC. FFmpeg is separate and is not downloaded or bundled.")).small());
            }
            check_option(ui, &mut self.include_pairs,tr("Include same-stem photo, video and sidecar companions"));
            ui.label(RichText::new(tr("Confirmed Live Photo pairs are always exported together.")).small());
            if !self.include_pairs{ui.label(RichText::new(tr("A Live Photo may be incomplete if a companion file is omitted.")).color(Color32::from_rgb(166,77,52)));}
            ui.add_space(10.);
            if let Some(album) = &self.export_album {
                ui.label(tr("Export album")); arabic_label(ui, album); ui.label(self.album_source(album));
                ui.label(format!("{}: {}", tr("Album folder"), display(&export::safe_name(album))));
            }
            ui.label(tr("Destination folder or external drive"));
            ui.horizontal(|ui|{if let Some(path) = &self.destination { path_label(ui, path); } else { ui.label(tr("Choose a local destination…")); }if ui.button(tr("Choose…")).clicked(){if let Some(path)=rfd::FileDialog::new().set_title(tr("Choose export destination")).pick_folder(){self.destination=Some(path);}}});
            ui.add_space(10.);ui.label(RichText::new(tr("Only media and enabled companions are saved here. Export history and reports stay in the app data folder. No file is deleted from the source.")).size(11.).color(muted(ui)));
            if matches!(self.workspace,Workspace::Sample){ui.label(RichText::new(tr("You are exporting generated sample illustrations.")).strong().color(TEAL));}
            ui.add_space(12.);ui.horizontal(|ui|{if ui.button(tr("Cancel")).clicked(){close=true;}if ui.add_enabled(self.destination.is_some()&&count>0&&!self.inspecting&&(!self.export_options.mp4||self.export_options.ffmpeg.is_some()),egui::Button::new(RichText::new(tr("Start verified export")).color(Color32::WHITE)).fill(TEAL)).clicked(){start=true;}});
            });
            },
        );
        if close || dismissed {
            self.show_export = None;
            self.export_album = None;
        }
        if start {
            self.show_export = None;
            let selected: HashSet<String> = match mode {
                Mode::Selected => self.selected.clone(),
                Mode::New => self
                    .visible()
                    .iter()
                    .map(|i| self.items[*i].key.clone())
                    .collect(),
            };
            let selected = self.expand_pairs(selected);
            let items = if self.include_pairs {
                model::include_companions(&self.items, &selected)
            } else {
                self.items
                    .iter()
                    .filter(|m| selected.contains(&m.key))
                    .cloned()
                    .collect()
            };
            self.begin_export(items, mode);
        }
    }
    fn begin_export(&mut self, items: Vec<Media>, mode: Mode) {
        if self.exporting || self.inspecting {
            return;
        }
        let Some(parent) = self.destination.clone() else {
            return;
        };
        let dest = if let Some(album) = self.export_album.as_deref() {
            match export::album_destination(&parent, album) {
                Ok(folder) => folder,
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            }
        } else {
            parent
        };
        self.transfer_album = self.export_album.take();
        self.start_export(items, mode, dest);
    }
    fn start_export(&mut self, items: Vec<Media>, mode: Mode, dest: PathBuf) {
        if self.exporting || self.inspecting {
            return;
        }
        self.transfer_destination = Some(dest.clone());
        self.exporting = true;
        self.thumb_worker.set_paused(true);
        self.preview_cancel.store(true, Ordering::Relaxed);
        self.live_outcomes.clear();
        self.progress = None;
        self.export_started = Instant::now();
        self.rate_samples.borrow_mut().clear();
        self.last_items = items.clone();
        self.export_cancel = Arc::new(AtomicBool::new(false));
        self.page = Page::Transfers;
        let cancel = self.export_cancel.clone();
        let mut options = self.export_options.clone();
        options.pc_matches = self.inspection.duplicates.clone();
        options.pair_anchor = self
            .pairs
            .iter()
            .map(|(p, v)| (v.clone(), p.clone()))
            .collect();
        let scratch = self
            .temp
            .as_ref()
            .map(|t| t.0.clone())
            .unwrap_or_else(std::env::temp_dir);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let run =
                crate::export_options::run(items, dest, mode, cancel, options, scratch, move |p| {
                    let _ = progress_tx.send(Event::Progress(p));
                });
            let _ = tx.send(Event::Finished(run));
        });
    }
    fn transfers(&mut self, ui: &mut egui::Ui) {
        if self.exporting {
            egui::Frame::new().fill(surface(ui)).stroke(egui::Stroke::new(1.0_f32, border(ui))).corner_radius(14).inner_margin(20.).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(tr(if self.export_cancel.load(Ordering::Relaxed) { "Cancelling after the current read…" } else { "Bringing your files home" }));
                if let Some(album) = &self.transfer_album { arabic_label(ui, album); }
                let completed = self.live_outcomes.len();
                let active = self.progress.as_ref().filter(|p| p.outcome.is_none());
                let known = self.last_items.iter().all(|m| m.size.is_some_and(|n| n > 0));
                let total_bytes: u64 = self.last_items.iter().filter_map(|m| m.size).sum();
                let finished_bytes: u64 = self.last_items.iter().filter(|m| self.live_outcomes.contains_key(&m.key)).filter_map(|m| m.size).sum();
                let partial = active.map(|p| p.item_size.filter(|n| *n > 0).map(|n| (p.bytes as f32 / n as f32).min(0.95)).unwrap_or(0.)).unwrap_or(0.);
                let fraction = if known && total_bytes > 0 {
                    (finished_bytes as f64 + active.map(|p| p.bytes.min(p.item_size.unwrap_or(0)) as f64 * 0.95).unwrap_or(0.)) / total_bytes as f64
                } else { (completed as f64 + partial as f64) / self.last_items.len().max(1) as f64 };
                ui.label(tr("Total progress"));
                ui.add(egui::ProgressBar::new(fraction as f32).desired_width(ui.available_width()).fill(TEAL).show_percentage());
                ui.label(format!("{completed} / {} {}", self.last_items.len(), tr("files processed")));
                let copied: u64 = self.live_outcomes.values().map(|o| o.bytes).sum::<u64>() + active.map(|p| p.bytes).unwrap_or(0);
                let average = copied as f64 / self.export_started.elapsed().as_secs_f64().max(0.1);
                // Current speed over the last few seconds.
                let current = {
                    let mut samples = self.rate_samples.borrow_mut();
                    let now = Instant::now();
                    if samples.back().is_none_or(|(_, b)| *b != copied) {
                        samples.push_back((now, copied));
                    }
                    while samples.len() > 2 && samples.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(4)) {
                        samples.pop_front();
                    }
                    match (samples.front(), samples.back()) {
                        (Some((t0, b0)), Some((t1, b1))) if t1.duration_since(*t0) > Duration::from_millis(500) => {
                            b1.saturating_sub(*b0) as f64 / t1.duration_since(*t0).as_secs_f64()
                        }
                        _ => average,
                    }
                };
                let mut line = format!("{} · {}/s   ·   {} · {}/s", tr("Speed"), model::bytes(current as u64), tr("Average"), model::bytes(average as u64));
                if known && total_bytes > copied && average > 1.0 {
                    let left = ((total_bytes - copied) as f64 / current.max(average * 0.5)).round() as u64;
                    line.push_str(&format!("   ·   {} · {:02}:{:02}:{:02}", tr("Remaining"), left / 3600, left / 60 % 60, left % 60));
                }
                ui.label(line);
                ui.ctx().request_repaint_after(Duration::from_millis(250));
                if ui.add_enabled(!self.export_cancel.load(Ordering::Relaxed), egui::Button::new(tr("Cancel export"))).clicked() { self.export_cancel.store(true, Ordering::Relaxed); }
                ui.label(RichText::new(tr("Cancellation takes effect after the current Windows device read returns. Completed files remain safe.")).size(11.).color(muted(ui)));
            });
            ui.add_space(12.);
            egui::ScrollArea::vertical()
                .id_salt("live_transfers")
                .show_rows(ui, 100., self.last_items.len(), |ui, range| {
                    for index in range {
                        let item = &self.last_items[index];
                        let outcome = self.live_outcomes.get(&item.key);
                        let active = self
                            .progress
                            .as_ref()
                            .filter(|p| p.key == item.key && p.outcome.is_none());
                        let (fraction, label, color) = if let Some(outcome) = outcome {
                            (
                                if matches!(outcome.status, Status::Copied | Status::AlreadyCopied)
                                {
                                    1.
                                } else {
                                    0.
                                },
                                tr(outcome.status.label()),
                                if outcome.status == Status::Failed {
                                    Color32::from_rgb(204, 88, 72)
                                } else {
                                    TEAL
                                },
                            )
                        } else if let Some(p) = active {
                            let f = p
                                .item_size
                                .filter(|n| *n > 0)
                                .map(|n| p.bytes as f32 / n as f32)
                                .unwrap_or(0.);
                            (
                                f.min(0.95),
                                tr(if p.item_size.is_some_and(|n| p.bytes >= n) {
                                    "Verifying saved file"
                                } else {
                                    "Copying"
                                }),
                                TEAL,
                            )
                        } else {
                            (0., tr("Waiting"), muted(ui))
                        };
                        egui::Frame::new()
                            .fill(surface(ui))
                            .corner_radius(10)
                            .inner_margin(12.)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(display(&item.name)).strong());
                                    ui.label(RichText::new(label).color(color));
                                });
                                ui.add(
                                    egui::ProgressBar::new(fraction)
                                        .desired_width(ui.available_width())
                                        .fill(color),
                                );
                                let bytes = outcome
                                    .map(|o| o.bytes)
                                    .or_else(|| active.map(|p| p.bytes))
                                    .unwrap_or(0);
                                ui.label(
                                    RichText::new(format!(
                                        "{} / {}",
                                        model::bytes(bytes),
                                        item.size
                                            .map(model::bytes)
                                            .unwrap_or_else(|| tr("Unknown size"))
                                    ))
                                    .size(11.)
                                    .color(muted(ui)),
                                );
                                if let Some(o) = outcome {
                                    if o.status == Status::Failed {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(crate::preferences::export_message(
                                                    &o.reason,
                                                ))
                                                .size(11.)
                                                .color(color),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(
                                            crate::preferences::export_message(&o.reason),
                                        );
                                    }
                                }
                            });
                    }
                });
            return;
        }
        let Some(run) = self.last_run.clone() else {
            ui.add_space(50.);
            ui.heading(tr("A clear record of every copy"));
            ui.label(tr("Export selected files or new items from the media library. Results appear here, with a reason and destination for each file."));
            return;
        };
        ui.columns(4, |cols| {
            for (ui, status) in cols.iter_mut().zip([
                Status::Copied,
                Status::AlreadyCopied,
                Status::Skipped,
                Status::Failed,
            ]) {
                egui::Frame::new()
                    .fill(surface(ui))
                    .corner_radius(10)
                    .inner_margin(18.)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                run.outcomes
                                    .iter()
                                    .filter(|r| r.status == status)
                                    .count()
                                    .to_string(),
                            )
                            .size(29.)
                            .strong()
                            .color(if status == Status::Failed {
                                Color32::from_rgb(170, 73, 51)
                            } else {
                                TEAL
                            }),
                        );
                        ui.label(tr(status.label()));
                    });
            }
        });
        ui.add_space(18.);
        if let Some(warning) = &run.warning {
            banner(
                ui,
                "REPORT NOTICE",
                warning,
                Color32::from_rgb(247, 237, 210),
            );
        }
        if let Some(report) = &run.report {
            ui.label(RichText::new(tr("Report saved")).size(11.).color(muted(ui)));
            path_label(ui, report);
        }
        let failed: HashSet<_> = run
            .outcomes
            .iter()
            .filter(|o| o.status == Status::Failed || o.status == Status::Skipped)
            .map(|o| o.key.clone())
            .collect();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !failed.is_empty(),
                    egui::Button::new(tr("Retry failed / skipped")),
                )
                .clicked()
            {
                let items = self
                    .last_items
                    .iter()
                    .filter(|m| failed.contains(&m.key))
                    .cloned()
                    .collect();
                if let Some(dest) = self.transfer_destination.clone() {
                    self.start_export(items, Mode::New, dest);
                }
            }
            if let Some(dest) = &self.transfer_destination {
                if ui.button(tr("Open destination")).clicked() {
                    if let Err(e) = open_path(dest) {
                        self.error = Some(e);
                    }
                }
            }
            if ui.button(tr("Back to media")).clicked() {
                self.page = Page::Media;
            }
        });
        ui.add_space(8.);
        egui::ScrollArea::vertical().show(ui, |ui| {
            if !failed.is_empty() && matches!(self.workspace, Workspace::Device(_)) {
                hint(ui, "Restore access to unavailable media", DEVICE_RECOVERY);
            }
            for row in &run.outcomes {
                egui::Frame::new()
                    .fill(surface(ui))
                    .stroke(egui::Stroke::new(1.0_f32, LINE))
                    .corner_radius(8)
                    .inner_margin(14.)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(display(&row.name)).strong());
                            ui.label(RichText::new(tr(row.status.label())).size(12.).color(
                                if row.status == Status::Failed {
                                    Color32::from_rgb(170, 73, 51)
                                } else {
                                    TEAL
                                },
                            ));
                            if row.sample {
                                ui.label(RichText::new(tr("SAMPLE")).size(10.).color(muted(ui)));
                            }
                        });
                        ui.label(
                            RichText::new(crate::preferences::export_message(&row.reason))
                                .size(12.),
                        );
                        path_label(ui, &std::path::PathBuf::from(&row.destination));
                        if let Some(hash) = &row.sha256 {
                            ui.label(
                                RichText::new(format!("SHA-256 {hash}"))
                                    .monospace()
                                    .size(10.)
                                    .color(muted(ui)),
                            );
                        }
                    });
                ui.add_space(5.);
            }
        });
    }
    fn help(&mut self, ui: &mut egui::Ui) {
        if ui.button(tr("Back to albums")).clicked() {
            self.page = self.help_return.take().unwrap_or(Page::Media);
            self.album_overview = true;
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.preferences.arabic, "English")
                .clicked()
            {
                self.preferences.arabic = false;
                self.save_preferences();
            }
            if ui
                .selectable_label(self.preferences.arabic, display("العربية"))
                .clicked()
            {
                self.preferences.arabic = true;
                self.save_preferences();
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.group(|ui| {
                ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                    ui.heading(tr("About iMazing Craft"));
                    ui.label(
                        RichText::new(format!("{} {}", tr("Version"), crate::VERSION)).strong(),
                    );
                    ui.label(tr("Windows 11 x64 · Read-only access to iPhone and iPad media over USB · Everything stays on this PC."));
                    ui.label(tr("Apple device support: install Apple Devices (or iTunes) from the Microsoft Store if Windows does not show your iPhone."));
                });
            });
            ui.add_space(8.);
            for (title, arabic_title, body, arabic_body) in crate::guide::SECTIONS {
                let title = if self.preferences.arabic {
                    display(arabic_title)
                } else {
                    title.to_string()
                };
                ui.group(|ui| {
                    ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                        ui.heading(title);
                        if self.preferences.arabic {
                            arabic_label(ui, arabic_body);
                        } else {
                            ui.label(*body);
                        }
                    });
                });
                ui.add_space(8.);
            }
            // Keep literal filenames, paths and syntax readable in both layouts.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.monospace(crate::guide::EXAMPLE);
                ui.monospace("Family.imt-album.txt");
                ui.monospace(r"C:\Pictures\Family");
                ui.monospace(r"%LOCALAPPDATA%\Stillport\PreviewCache-v1");
            });
        });
    }
    fn capture(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_none() {
            return;
        }
        self.frames += 1;
        if (self.loading || !self.pending.is_empty()) && self.frames < 300 {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        ctx.request_repaint();
        if self.frames >= 120 && !self.capture_requested {
            self.capture_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = event {
                let path = self.screenshot.as_ref().unwrap();
                let result = (|| -> Result<(), String> {
                    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    if self
                        .capture_scene
                        .as_ref()
                        .is_some_and(|s| s.contains("saved"))
                    {
                        fs::write(
                            path.with_extension("settings.json"),
                            serde_json::to_vec_pretty(&self.preferences).unwrap(),
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    image::save_buffer_with_format(
                        path,
                        &pixels,
                        image.size[0] as u32,
                        image.size[1] as u32,
                        image::ColorType::Rgba8,
                        image::ImageFormat::Png,
                    )
                    .map_err(|e| e.to_string())
                })();
                if let Err(e) = result {
                    self.capture_error = Some(e.clone());
                    eprintln!("Screenshot failed: {e}");
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.frames > 1200 {
            self.capture_error = Some("Renderer did not return a screenshot event.".into());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
struct SpeedTest {
    report: PathBuf,
    started: Option<(Instant, u64, PathBuf)>,
    timeline: Vec<(u128, u64)>,
}
impl Stillport {
    /// Export the largest videos and some photos through the real window, record the
    /// bytes copied over time, write a report and close. Reads the device only.
    fn run_speed_test(&mut self, ctx: &egui::Context) {
        let Some(test) = self.speed_test.as_mut() else {
            return;
        };
        if test.started.is_none() {
            if !matches!(self.workspace, Workspace::Device(_))
                || self.loading
                || self.items.is_empty()
            {
                return;
            }
            let mut videos: Vec<Media> = self
                .items
                .iter()
                .filter(|m| m.kind == Kind::Video)
                .cloned()
                .collect();
            videos.sort_by_key(|m| std::cmp::Reverse(m.size));
            let count: usize = std::env::var("STILLPORT_SPEED_VIDEOS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(4);
            videos.truncate(count);
            videos.extend(
                self.items
                    .iter()
                    .filter(|m| m.kind == Kind::Photo)
                    .take(10)
                    .cloned(),
            );
            if let Ok(folder) = std::env::var("STILLPORT_SPEED_FOLDER") {
                videos = self
                    .items
                    .iter()
                    .filter(|m| {
                        folder
                            .split(',')
                            .any(|f| m.folder.contains(f) || m.name.starts_with(f))
                    })
                    .take(24)
                    .cloned()
                    .collect();
            }
            let bytes = videos.iter().filter_map(|m| m.size).sum();
            let dir = std::env::temp_dir().join(format!("stillport-speed-{}", std::process::id()));
            if fs::create_dir_all(&dir).is_err() {
                return;
            }
            self.destination = Some(dir.clone());
            test.started = Some((Instant::now(), bytes, dir));
            self.begin_export(videos, Mode::Selected);
            return;
        }
        let (t0, bytes, _) = test.started.as_ref().unwrap();
        let copied: u64 = self.live_outcomes.values().map(|o| o.bytes).sum::<u64>()
            + self
                .progress
                .as_ref()
                .filter(|p| p.outcome.is_none())
                .map(|p| p.bytes)
                .unwrap_or(0);
        test.timeline.push((t0.elapsed().as_millis(), copied));
        if self.exporting {
            ctx.request_repaint();
            return;
        }
        let ms = t0.elapsed().as_millis();
        let per_second: Vec<String> = test
            .timeline
            .chunk_by(|a, b| a.0 / 1000 == b.0 / 1000)
            .map(|c| {
                format!(
                    "{}s:{:.1}",
                    c[0].0 / 1000,
                    c.last().unwrap().1.saturating_sub(c[0].1) as f64 / 1e6
                )
            })
            .collect();
        let run = self.last_run.as_ref();
        let report = serde_json::json!({
            "ms": ms, "bytes": bytes, "mb_s": *bytes as f64 / 1e6 / (ms.max(1) as f64 / 1000.),
            "outcomes": run.map(|r| r.outcomes.iter().map(|o| format!("{} {:?} {} {}", o.name, o.status, o.bytes, o.reason.chars().take(60).collect::<String>())).collect::<Vec<_>>()),
            "finished_ms": test.timeline.windows(2).filter(|w| w[1].1 != w[0].1).count(),
            "mb_per_second": per_second,
        });
        let _ = fs::write(
            &test.report,
            serde_json::to_vec_pretty(&report).unwrap_or_default(),
        );
        if let Some((_, _, dir)) = &test.started {
            let _ = fs::remove_dir_all(dir);
        }
        self.speed_test = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
impl eframe::App for Stillport {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.preferences.apply(ctx);
        self.preview_frame += 1;
        self.thumb_worker
            .begin_frame(self.generation, self.preview_frame);
        self.pending.clear();
        if self.preview_busy && self.preview_job.as_ref() != self.preview.as_ref() {
            // Keep one original-copy worker until it acknowledges cancellation.
            self.preview_cancel.store(true, Ordering::Relaxed);
            if let Some(key) = &self.preview_job {
                self.preview_attempted.remove(key);
            }
        }
        self.poll(ctx);
        self.run_speed_test(ctx);
        self.thumb_worker.set_selection(self.preview.as_deref());
        self.ensure_selected_preview();
        ctx.request_repaint_after(Duration::from_millis(100));
        if ctx.input(|i| i.viewport().close_requested()) {
            self.inspect_cancel.store(true, Ordering::Relaxed);
        }
        if ctx.input(|i| i.viewport().close_requested()) && (self.exporting || self.preview_busy) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.show_close = true;
        }
        self.sidebar(ctx);
        if self.page == Page::Media && self.preview.is_some() && ctx.screen_rect().width() >= 1100.
        {
            self.preview_panel(ctx);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(26.),
            )
            .show(ctx, |ui| {
                ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                    if self.page == Page::Media && !self.album_overview {
                        egui::ScrollArea::vertical()
                            .id_salt((
                                "media_page",
                                self.generation,
                                self.album.clone(),
                                self.list_view,
                            ))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                self.header(ui);
                                self.media(ui);
                            });
                    } else {
                        self.header(ui);
                        match self.page {
                            Page::Media => self.media(ui),
                            Page::Transfers => self.transfers(ui),
                            Page::Help => self.help(ui),
                            Page::Settings => self.settings(ui),
                        }
                    }
                });
            });
        self.large_preview(ctx);
        self.export_dialog(ctx);
        self.tools_dialog(ctx);
        self.album_import_dialogs(ctx);
        if self.show_close {
            let dismissed = dialog(
                ctx,
                "operation_running",
                &tr("A file operation is running"),
                470.,
                |ui| {
                    ui.label(tr(
                        "Keep iMazing Craft open until the current file operation finishes.",
                    ));
                    if self.exporting && ui.button(tr("Cancel export, then close")).clicked() {
                        self.export_cancel.store(true, Ordering::Relaxed);
                        self.close_after_export = true;
                        self.show_close = false;
                    }
                    if ui.button(tr("Keep open")).clicked() {
                        self.show_close = false;
                    }
                },
            );
            if dismissed {
                self.show_close = false;
            }
        }
        self.capture(ctx);
    }
}
/// Wrap logical Arabic words before shaping each visual line.
fn arabic_label(ui: &mut egui::Ui, text: &str) {
    let rtl = text.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c));
    ui.with_layout(
        egui::Layout::top_down(if rtl {
            egui::Align::Max
        } else {
            egui::Align::Min
        }),
        |ui| {
            let width = ui.available_width().max(60.);
            let color = ui.visuals().text_color();
            for paragraph in text.lines() {
                let mut line = String::new();
                for word in paragraph.split_whitespace() {
                    let candidate = if line.is_empty() {
                        word.to_string()
                    } else {
                        format!("{line} {word}")
                    };
                    let measure = ui.painter().layout_no_wrap(
                        display(&candidate),
                        egui::FontId::proportional(14.),
                        color,
                    );
                    if !line.is_empty() && measure.size().x > width {
                        ui.label(display(&line));
                        line = word.to_string();
                    } else {
                        line = candidate;
                    }
                }
                if !line.is_empty() {
                    ui.label(display(&line));
                }
                ui.add_space(4.);
            }
        },
    );
}

fn dialog(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let mut close = false;
    let response = egui::Modal::new(egui::Id::new(id))
        .frame(
            egui::Frame::popup(&ctx.style())
                .corner_radius(16)
                .inner_margin(24.),
        )
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.screen_rect().width() - 80.));
            ui.set_max_height((ctx.screen_rect().height() - 130.).max(250.));
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(22.).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(8.);
            ui.separator();
            ui.add_space(10.);
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height((ctx.screen_rect().height() - 200.).max(200.))
                .show(ui, content);
        });
    close || response.should_close()
}
fn view_button(ui: &mut egui::Ui, list: bool, selected: bool) -> egui::Response {
    let label = tr(if list { "List" } else { "Grid" });
    let response = ui.add(
        egui::Button::new(RichText::new(format!("     {label}")).color(if selected {
            Color32::WHITE
        } else {
            ui.visuals().text_color()
        }))
        .selected(selected)
        .corner_radius(8)
        .min_size(Vec2::new(88., 36.)),
    );
    let p = response.rect.left_center() + Vec2::new(12., -7.);
    let color = if selected {
        Color32::WHITE
    } else {
        ui.visuals().text_color()
    };
    for row in 0..3 {
        if list {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(p + Vec2::new(0., row as f32 * 5.), Vec2::splat(3.)),
                0.5,
                color,
            );
            ui.painter().line_segment(
                [
                    p + Vec2::new(6., row as f32 * 5. + 1.5),
                    p + Vec2::new(16., row as f32 * 5. + 1.5),
                ],
                egui::Stroke::new(1.7_f32, color),
            );
        } else {
            for col in 0..3 {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        p + Vec2::new(col as f32 * 5.5, row as f32 * 5.5),
                        Vec2::splat(4.),
                    ),
                    0.7,
                    color,
                );
            }
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn path_label(ui: &mut egui::Ui, path: &std::path::Path) {
    // A bounded row keeps paths from consuming the whole transfer screen.
    ui.allocate_ui_with_layout(
        Vec2::new(
            ui.available_width(),
            ui.text_style_height(&egui::TextStyle::Small),
        ),
        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
        |ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            let mut separator = false;
            for component in path.components() {
                match component {
                    std::path::Component::RootDir => {
                        ui.label("\\");
                        separator = false;
                    }
                    std::path::Component::Prefix(_) => {
                        ui.label(
                            RichText::new(display(&component.as_os_str().to_string_lossy()))
                                .size(11.)
                                .color(muted(ui)),
                        );
                        separator = false;
                    }
                    _ => {
                        if separator {
                            ui.label(RichText::new("\\").size(11.).color(muted(ui)));
                        }
                        let text = display(&component.as_os_str().to_string_lossy());
                        ui.add(
                            egui::Label::new(RichText::new(&text).size(11.).color(muted(ui)))
                                .truncate(),
                        )
                        .on_hover_text(text);
                        separator = true;
                    }
                }
            }
        },
    );
}

fn album_caption(ui: &egui::Ui, rect: egui::Rect, name: &str, metadata: Option<&str>) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mut job = egui::text::LayoutJob::simple(
        display(name),
        egui::FontId::proportional(16.),
        ui.visuals().text_color(),
        rect.width(),
    );
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let rtl = name.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c));
    let left = if rtl {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    painter.galley(
        egui::pos2(left, rect.top()),
        galley,
        ui.visuals().text_color(),
    );
    if let Some(metadata) = metadata {
        let mut job = egui::text::LayoutJob::simple(
            metadata.into(),
            egui::FontId::proportional(11.),
            muted(ui),
            rect.width(),
        );
        job.wrap.max_rows = 1;
        let galley = painter.layout_job(job);
        painter.galley(
            egui::pos2(rect.left(), rect.bottom() - galley.size().y),
            galley,
            muted(ui),
        );
    }
}

fn album_nav(ui: &mut egui::Ui, name: &str, count: usize, active: bool) -> egui::Response {
    let response = egui::Frame::new()
        .fill(if active {
            ui.visuals().selection.bg_fill.gamma_multiply(0.18)
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(9)
        .inner_margin(10.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            arabic_label(ui, name);
            ui.label(
                RichText::new(format!("{count} {}", tr("items")))
                    .size(11.)
                    .color(muted(ui)),
            );
        })
        .response;
    ui.interact(response.rect, response.id.with(name), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn optional_order<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => {
            if descending {
                b.cmp(&a)
            } else {
                a.cmp(&b)
            }
        }
        (None, None) => std::cmp::Ordering::Equal,
        (None, _) => std::cmp::Ordering::Greater,
        (_, None) => std::cmp::Ordering::Less,
    }
}
fn reading_layout(arabic: bool) -> egui::Layout {
    egui::Layout::top_down(if arabic {
        egui::Align::Max
    } else {
        egui::Align::Min
    })
}
fn primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(TEAL))
}
fn banner(ui: &mut egui::Ui, title: &str, body: &str, color: Color32) {
    egui::Frame::new()
        .fill(color)
        .corner_radius(8)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(title).size(10.).strong());
                ui.label(RichText::new(body).size(12.));
            });
        });
    ui.add_space(10.);
}
fn detail(ui: &mut egui::Ui, title: &str, value: &str) {
    ui.label(RichText::new(title).size(10.).strong().color(muted(ui)));
    ui.label(RichText::new(value).size(12.));
    ui.add_space(4.);
}
fn open_path(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{
            core::{w, PCWSTR},
            Win32::{UI::Shell::ShellExecuteW, UI::WindowsAndMessaging::SW_SHOWNORMAL},
        };
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err("Windows could not find a compatible app or open the local path.".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Opening files is supported on Windows.".into())
    }
}
fn surface(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(25, 33, 47)
    } else {
        Color32::WHITE
    }
}
fn placeholder(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(19, 27, 40)
    } else {
        Color32::from_rgb(235, 240, 247)
    }
}
fn border(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(43, 55, 74)
    } else {
        Color32::from_rgb(221, 228, 240)
    }
}
fn nav(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(if active {
            TEAL
        } else {
            ui.visuals().text_color()
        }))
        .fill(if active {
            if ui.visuals().dark_mode {
                Color32::from_rgb(33, 54, 91)
            } else {
                Color32::from_rgb(216, 229, 253)
            }
        } else {
            Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::NONE)
        .min_size(Vec2::new(ui.available_width(), 36.)),
    )
}
/// A drawn checkbox: a rounded square that fills blue with a white tick when selected.
/// The tick is drawn with lines, so it never depends on a font having the ✓ glyph.
fn paint_checkbox(p: &egui::Painter, r: egui::Rect, selected: bool, hovered: bool) {
    let radius = (r.width() * 0.28).round() as u8;
    if selected {
        p.rect_filled(r, radius, TEAL);
        let w = r.width();
        let points = vec![
            r.left_top() + Vec2::new(w * 0.24, w * 0.52),
            r.left_top() + Vec2::new(w * 0.42, w * 0.70),
            r.left_top() + Vec2::new(w * 0.77, w * 0.32),
        ];
        p.add(egui::Shape::line(
            points,
            egui::Stroke::new((w * 0.12).max(2.), Color32::WHITE),
        ));
    } else {
        p.rect_filled(r, radius, Color32::from_white_alpha(240));
        p.rect_stroke(
            r,
            radius,
            egui::Stroke::new(
                if hovered { 2.0_f32 } else { 1.5_f32 },
                if hovered {
                    TEAL
                } else {
                    Color32::from_gray(150)
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
}
fn paint_image(p: &egui::Painter, t: &egui::TextureHandle, r: egui::Rect, crop: bool) {
    let size = t.size_vec2();
    let scale = if crop {
        (r.width() / size.x).max(r.height() / size.y)
    } else {
        (r.width() / size.x).min(r.height() / size.y)
    };
    let draw = egui::Rect::from_center_size(r.center(), size * scale);
    p.with_clip_rect(r).image(
        t.id(),
        draw,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
}
fn settings_section(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    body: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new()
        .fill(surface(ui))
        .stroke(egui::Stroke::new(1.0_f32, border(ui)))
        .corner_radius(12)
        .inner_margin(22.)
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width()).max(100.));
            ui.label(RichText::new(tr(title)).size(18.).strong());
            ui.label(RichText::new(tr(description)).size(12.).color(muted(ui)));
            ui.add_space(12.);
            body(ui);
        });
    ui.add_space(12.);
}

fn muted(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(158, 174, 195)
    } else {
        Color32::from_rgb(95, 113, 134)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_exports_keep_chosen_parent_and_reuse_album_folder() {
        let ctx = egui::Context::default();
        let mut app = app();
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let path = source.path().join("photo.jpg");
        fs::write(&path, b"original photo").unwrap();
        let mut photo = app.items[1].clone();
        photo.key = format!("local:{}", path.display());
        photo.name = "photo.jpg".into();
        photo.source = model::Source::Local(path);
        photo.size = Some(14);
        app.destination = Some(destination.path().into());
        for (album, status) in [
            ("Family", Status::Copied),
            ("رحلة", Status::Copied),
            ("Family", Status::AlreadyCopied),
        ] {
            app.export_album = Some(album.into());
            app.begin_export(vec![photo.clone()], Mode::New);
            assert_eq!(app.destination.as_deref(), Some(destination.path()));
            let expected = destination.path().join(export::safe_name(album));
            assert_eq!(
                app.transfer_destination.as_deref(),
                Some(expected.as_path())
            );
            let started = Instant::now();
            while app.exporting {
                assert!(started.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
                app.poll(&ctx);
            }
            assert_eq!(app.last_run.as_ref().unwrap().outcomes[0].status, status);
            assert_eq!(
                fs::read(expected.join("photo.jpg")).unwrap(),
                b"original photo"
            );
            assert_eq!(fs::read_dir(expected).unwrap().count(), 1);
        }
        assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 2);
    }

    #[test]
    fn confirmed_live_group_is_one_item_but_video_filter_preserves_motion() {
        let mut app = app();
        app.pairs.insert("B.JPG".into(), "C.MOV".into());
        assert_eq!(app.visible(), vec![1, 2]);
        app.filter = Filter::Videos;
        assert_eq!(app.visible(), vec![0]);
        app.include_pairs = false;
        let selected = app.expand_pairs(HashSet::from(["B.JPG".into()]));
        assert!(selected.contains("C.MOV"));
        assert_eq!(selected.len(), 2);
    }
    #[test]
    fn unmatched_filter_does_not_hide_uncopied_live_motion() {
        let mut app = app();
        app.pairs.insert("B.JPG".into(), "C.MOV".into());
        app.inspection
            .duplicates
            .insert("B.JPG".into(), "local.jpg".into());
        app.only_unmatched = true;
        assert!(app.visible().contains(&0));
        assert!(!app.visible().contains(&2));
    }
    fn app() -> Stillport {
        let ctx = egui::Context::default();
        let mut app = Stillport::with_context(&ctx, Some("unused.png".into()), false, None);
        for (name, folder, album, size, kind) in [
            ("C.MOV", "DCIM/a", "Travel", Some(90), Kind::Video),
            ("A.JPG", "DCIM/b", "Family", None, Kind::Photo),
            ("B.JPG", "DCIM/a", "Travel", Some(30), Kind::Photo),
        ] {
            app.items.push(Media {
                key: name.into(),
                source: model::Source::Local(name.into()),
                name: name.into(),
                folder: folder.into(),
                albums: vec![album.into()],
                size,
                kind,
                sample: false,
                modified: None,
                captured: None,
                device_created: None,
            });
        }
        app
    }
    #[test]
    fn media_page_scroll_reaches_last_row_without_loading_entire_library() {
        let ctx = egui::Context::default();
        let mut top = 0..0;
        let mut bottom = 0..0;
        for (offset, range) in [(0., &mut top), (100000., &mut bottom)] {
            for frame in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(800., 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let scroll =
                                egui::ScrollArea::vertical().id_salt("whole_media_page_test");
                            // Move once, then let the real scrollbar clamp and retain its state.
                            let scroll = if frame == 0 {
                                scroll.vertical_scroll_offset(offset)
                            } else {
                                scroll
                            };
                            scroll.show(ui, |ui| {
                                ui.add_space(420.); // Header, hints and toolbar share the same scroll.
                                virtual_rows(ui, 90., 100, |ui, visible| {
                                    *range = visible.clone();
                                    for i in visible {
                                        ui.add_sized(
                                            [400., 90.],
                                            egui::Label::new(format!("Media {i}")),
                                        );
                                    }
                                });
                            });
                        });
                    },
                );
            }
        }
        assert_eq!(top.start, 0);
        assert!(
            top.len() < 6,
            "Only visible rows should load previews: {top:?}"
        );
        assert!(!bottom.is_empty());
        assert_eq!(bottom.end, 100);
        assert!(bottom.start > 90, "Last rows must be reachable: {bottom:?}");
    }
    #[test]
    fn largest_video_navigation_clears_filters_and_keeps_size_order() {
        let mut app = app();
        app.show_tools = true;
        app.album = "Family".into();
        app.search = "unrelated".into();
        app.extension = "JPG".into();
        app.only_unmatched = true;
        app.show_largest_videos(Some("C.MOV".into()));
        assert_eq!(app.visible(), vec![0]);
        assert!(!app.show_tools);
        assert_eq!(app.preview.as_deref(), Some("C.MOV"));
        assert!(app.sort == Sort::Largest);
    }
    #[test]
    fn selecting_album_focuses_first_media_and_resets_stale_filters() {
        let mut app = app();
        app.preview = Some("A.JPG".into());
        app.search = "no match".into();
        app.folder = "DCIM/b".into();
        app.extension = "AAE".into();
        app.filter = Filter::Sidecars;
        app.thumb_errors
            .insert("B.JPG".into(), "background limit".into());
        app.select_album("Travel".into());
        assert_eq!(app.visible(), vec![2, 0]);
        assert_eq!(app.preview.as_deref(), Some("B.JPG"));
        assert!(app.selected.is_empty());
        assert!(!app.thumb_errors.contains_key("B.JPG"));
        assert!(!app.album_overview);
        assert!(app.page == Page::Media);
        app.sort = Sort::Largest;
        app.select_album("Travel".into());
        assert_eq!(app.preview.as_deref(), Some("C.MOV"));
        app.items.retain(|m| m.kind == Kind::Video);
        app.select_album("Travel".into());
        assert_eq!(app.preview.as_deref(), Some("C.MOV"));
        app.select_album("Empty album".into());
        assert!(app.preview.is_none());
    }
    #[test]
    fn album_search_type_and_format_filters_combine() {
        let mut app = app();
        app.album = "Travel".into();
        app.filter = Filter::Photos;
        app.extension = "JPG".into();
        app.search = "b".into();
        assert_eq!(app.visible(), vec![2]);
        app.folder = "DCIM/b".into();
        assert!(app.visible().is_empty());
        app.folder.clear();
        app.search = "Family".into();
        assert!(app.visible().is_empty());
        app.album.clear();
        assert_eq!(app.visible(), vec![1]);
    }
    #[test]
    fn destination_path_leaves_room_for_results_and_retry_controls() {
        let ctx = egui::Context::default();
        let mut height = 0.;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1100., 800.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let start = ui.cursor().top();
                    path_label(
                        ui,
                        std::path::Path::new(
                            r"C:\Users\You\AppData\Local\Stillport\ExportHistory\report.json",
                        ),
                    );
                    height = ui.cursor().top() - start;
                });
            },
        );
        assert!(height > 0. && height < 60., "Path consumed {height} points");
    }
    #[test]
    fn sorting_keeps_unknown_sizes_last() {
        let mut app = app();
        app.sort = Sort::Smallest;
        assert_eq!(app.visible(), vec![2, 0, 1]);
        app.sort = Sort::Largest;
        assert_eq!(app.visible(), vec![0, 2, 1]);
        app.sort = Sort::Name;
        assert_eq!(app.visible(), vec![1, 2, 0]);
    }
    #[test]
    fn capture_sort_and_type_sort_preserve_selection_and_unknowns() {
        let mut app = app();
        app.items[0].captured = Some(20);
        app.items[2].captured = Some(10);
        app.selected.insert("B.JPG".into());
        app.preview = Some("B.JPG".into());
        app.sort = Sort::Oldest;
        assert_eq!(app.visible(), vec![2, 0, 1]);
        app.sort = Sort::Newest;
        assert_eq!(app.visible(), vec![0, 2, 1]);
        app.sort = Sort::Type;
        assert_eq!(app.visible(), vec![1, 2, 0]);
        app.sort = Sort::TypeDesc;
        assert_eq!(app.visible(), vec![0, 1, 2]);
        assert!(app.selected.contains("B.JPG"));
        assert_eq!(app.preview.as_deref(), Some("B.JPG"));
    }
    #[test]
    fn stale_thumbnail_results_do_not_enter_new_workspace() {
        let mut app = app();
        app.generation = 2;
        app.tx
            .send(Event::Thumb(
                1,
                "B.JPG".into(),
                Ok(egui::ColorImage::new([1, 1], Color32::WHITE)),
            ))
            .unwrap();
        app.poll(&egui::Context::default());
        assert!(!app.textures.contains_key("B.JPG"));
    }
    #[test]
    fn shortcut_files_reach_review_and_album_filter() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.items[0].captured = Some(20);
        app.items[2].captured = Some(10);
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first.imt-album.txt");
        let second = root.path().join("second.imt-album.txt");
        fs::write(&first, "IMT-ALBUM-MANIFEST-V1\nAlbum|ألبوم الاختبار\nB|1970-01-01T00:00:10Z\nMissing|1970-01-01T00:00:10Z\nA|1970-01-01T00:00:10Z\n").unwrap();
        fs::write(
            &second,
            "IMT-ALBUM-MANIFEST-V1\nAlbum|Shared\nB|1970-01-01T00:00:10Z\nC|1970-01-01T00:00:20Z\n",
        )
        .unwrap();
        app.tx
            .send(Event::Manifests(
                app.generation,
                Stillport::read_shortcuts(&[first, second]),
            ))
            .unwrap();
        app.poll(&ctx);
        assert_eq!(app.manifest_review[0].counts(), (1, 1, 1));
        assert_eq!(app.manifest_review[1].counts(), (2, 0, 0));
        app.accept_shortcuts();
        app.album = "ألبوم الاختبار".into();
        assert_eq!(app.visible(), vec![2]);
        assert_eq!(app.album_source(&app.album), tr("iPhone Shortcut"));
        app.album = "Shared".into();
        let mut indices = app.visible();
        indices.sort_unstable();
        assert_eq!(indices, vec![0, 2]);
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires an unlocked and trusted physical iPhone over USB"]
    fn physical_preview_probe() {
        let mut app = app();
        let ctx = egui::Context::default();
        let devices = source::devices().expect("USB device discovery");
        let device = devices
            .iter()
            .find(|d| d.name.to_lowercase().contains("iphone"))
            .expect("No iPhone connected");
        let items =
            source::device_media(device, &Arc::new(AtomicBool::new(false))).expect("USB scan");
        println!(
            "USB: {} media rows; {} with authored timestamps",
            items.len(),
            items.iter().filter(|m| m.captured.is_some()).count()
        );
        let created_count = items.iter().filter(|m| m.device_created.is_some()).count();
        println!("USB: {created_count} rows with Windows file creation timestamps");
        let known = items
            .iter()
            .find(|m| {
                m.device_created.is_some()
                    && m.captured.is_none()
                    && m.kind != Kind::Sidecar
                    && items
                        .iter()
                        .filter(|other| {
                            other.kind != Kind::Sidecar
                                && crate::manifest::basename(&other.name)
                                    == crate::manifest::basename(&m.name)
                        })
                        .count()
                        == 1
            })
            .expect("No unique media with a Windows creation timestamp for the Shortcut fixture");
        let created = known.device_created.unwrap();
        let label = crate::model::date_label(created);
        let timestamp = label.strip_suffix(" UTC").unwrap().replace(' ', "T") + "Z";
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("usb-fixture.imt-album.txt");
        fs::write(
            &path,
            format!(
                "IMT-ALBUM-MANIFEST-V1\nAlbum|USB fixture\n{}|{timestamp}\n",
                crate::manifest::basename(&known.name)
            ),
        )
        .unwrap();
        let key = known.key.clone();
        app.items = items;
        app.tx
            .send(Event::Manifests(
                app.generation,
                Stillport::read_shortcuts(&[path]),
            ))
            .unwrap();
        app.poll(&ctx);
        assert_eq!(
            app.manifest_review[0].matches,
            [crate::manifest::Match::MatchedByDeviceCreated(key.clone())]
        );
        app.accept_shortcuts();
        app.album = "USB fixture".into();
        assert_eq!(app.visible().len(), 1);
        assert_eq!(app.items[app.visible()[0]].key, key);
        println!("USB fixture: one file matched and appeared in the imported album.");
        app.album.clear();
        for kind in [Kind::Photo, Kind::Video] {
            let item = app
                .items
                .iter()
                .filter(|m| {
                    m.kind == kind
                        && m.size.is_some_and(|n| n > 0)
                        && (kind != Kind::Photo || m.name.to_ascii_lowercase().ends_with(".jpg"))
                })
                .min_by_key(|m| m.size)
                .cloned()
                .expect("No eligible preview item");
            app.preview = Some(item.key.clone());
            app.preview_frame += 1;
            app.thumb_worker
                .begin_frame(app.generation, app.preview_frame);
            let start = Instant::now();
            app.request_thumb(&item);
            while !app.textures.contains_key(&item.key) && !app.thumb_errors.contains_key(&item.key)
            {
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "USB poster request did not resolve"
                );
                std::thread::sleep(Duration::from_millis(20));
                app.poll(&ctx);
            }
            if let Some(texture) = app.textures.get(&item.key) {
                println!(
                    "{kind:?}: device poster {:?} in {} ms",
                    texture.size(),
                    start.elapsed().as_millis()
                );
                app.textures.remove(&item.key);
                let warm = Instant::now();
                app.request_thumb(&item);
                while !app.textures.contains_key(&item.key) {
                    assert!(
                        warm.elapsed() < Duration::from_secs(15),
                        "Cached poster did not resolve"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                    app.poll(&ctx);
                }
                println!(
                    "{kind:?}: repeat poster in {} ms",
                    warm.elapsed().as_millis()
                );
            } else {
                println!(
                    "{kind:?}: device poster unavailable in {} ms",
                    start.elapsed().as_millis()
                );
                let fallback = Instant::now();
                app.prepare_original(item.clone(), false);
                while app.preview_busy {
                    assert!(
                        fallback.elapsed() < Duration::from_secs(30),
                        "Explicit preview did not resolve"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                    app.poll(&ctx);
                }
                let texture = app.textures.get(&item.key).unwrap_or_else(|| {
                    panic!("{kind:?}: explicit preview failed: {:?}", app.error)
                });
                println!(
                    "{kind:?}: explicit local-copy poster {:?} in {} ms",
                    texture.size(),
                    fallback.elapsed().as_millis()
                );
            }
        }
    }

    #[test]
    fn local_fixture_manifest_export_and_automatic_previews() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut originals = Vec::new();
        for (folder, width, color) in [("first", 40, [230, 20, 40]), ("second", 60, [20, 40, 230])]
        {
            let folder = source.path().join(folder);
            fs::create_dir(&folder).unwrap();
            let path = folder.join("IMG_0219.JPG");
            image::RgbImage::from_pixel(width, 30, image::Rgb(color))
                .save(&path)
                .unwrap();
            originals.push((path.clone(), fs::read(path).unwrap()));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let mut items = source::local_media(source.path(), true, &cancel).unwrap();
        assert_eq!(items.len(), 2);
        for item in &mut items {
            item.albums.clear();
            item.captured = crate::manifest::parse_date("2026-11-30T10:00:00Z");
        }
        assert_ne!(items[0].key, items[1].key);
        let manifest =
            crate::manifest::Manifest::parse(include_bytes!("fixtures/repeated-local-album.txt"))
                .unwrap();
        let review = manifest.review(&items);
        assert_eq!(review.counts(), (2, 0, 0));
        review.apply(&mut items);
        assert!(items
            .iter()
            .all(|item| item.albums == [manifest.name.clone()]));
        let mut incomplete = manifest.clone();
        incomplete.records.pop();
        assert_eq!(incomplete.review(&items).counts(), (0, 0, 1));
        let run = export::export(
            items.clone(),
            destination.path().into(),
            Mode::Selected,
            cancel.clone(),
            |_| {},
        );
        assert_eq!(run.outcomes.len(), 2);
        assert!(run
            .outcomes
            .iter()
            .all(|o| o.status == Status::Copied && o.sample));
        assert_ne!(run.outcomes[0].destination, run.outcomes[1].destination);
        for (item, outcome) in items.iter().zip(&run.outcomes) {
            let model::Source::Local(path) = &item.source else {
                panic!("Fixture must stay local");
            };
            assert_eq!(
                fs::read(path).unwrap(),
                fs::read(&outcome.destination).unwrap()
            );
            assert!(outcome.sha256.is_some());
        }
        let repeated = export::export(
            items.clone(),
            destination.path().into(),
            Mode::New,
            cancel,
            |_| {},
        );
        assert_eq!(repeated.outcomes.len(), 2);
        assert!(repeated
            .outcomes
            .iter()
            .all(|o| o.status == Status::AlreadyCopied));
        let ctx = egui::Context::default();
        let mut app = app();
        app.items = items.clone();
        for (item, width) in items.iter().zip([40, 60]) {
            app.preview = Some(item.key.clone());
            // Selection queues the automatic poster worker.
            app.ensure_selected_preview();
            assert!(app.pending.contains(&item.key));
            let started = Instant::now();
            while !app.textures.contains_key(&item.key) {
                assert!(started.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(10));
                app.poll(&ctx);
            }
            assert_eq!(app.preview.as_deref(), Some(item.key.as_str()));
            assert_eq!(app.textures[&item.key].size(), [width, 30]);
        }
        for (path, bytes) in originals {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn selection_automatically_prepares_photo_without_a_preview_button() {
        let ctx = egui::Context::default();
        let mut app = app();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("auto.jpg");
        image::RgbImage::from_pixel(40, 30, image::Rgb([230, 20, 40]))
            .save(&path)
            .unwrap();
        let mut item = app.items[1].clone();
        item.key = format!("automatic-photo:{}", path.display());
        item.name = "auto.jpg".into();
        item.source = model::Source::Local(path.clone());
        item.size = Some(fs::metadata(path).unwrap().len());
        app.items.push(item.clone());
        app.preview = Some(item.key.clone());
        // Selection queues the automatic poster worker without a button.
        app.ensure_selected_preview();
        assert!(app.pending.contains(&item.key));
        let started = Instant::now();
        while !app.textures.contains_key(&item.key) {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
            app.poll(&ctx);
        }
        assert_eq!(app.textures[&item.key].size(), [40, 30]);
        assert!(!app.thumb_errors.contains_key(&item.key));
        assert!(!fs::read_dir(&app.temp.as_ref().unwrap().0)
            .unwrap()
            .flatten()
            .any(|f| f.file_name().to_string_lossy().starts_with("preview-")));
    }
    #[test]
    fn selection_never_automatically_copies_large_videos_or_grid_items() {
        let mut app = app();
        let mut item = app.items[0].clone();
        item.size = Some(100 * 1024 * 1024);
        app.items[0] = item.clone();
        app.thumb_errors
            .insert(item.key.clone(), "No poster".into());
        app.ensure_selected_preview();
        assert!(!app.preview_busy);
        app.preview = Some(item.key);
        app.ensure_selected_preview();
        assert!(!app.preview_busy);
        assert!(app.preview_attempted.is_empty());
    }
    #[test]
    fn rapid_selection_discards_old_completion_and_does_not_open_old_video() {
        let mut app = app();
        app.preview_request = 5;
        app.preview_busy = true;
        app.preview_job = Some("A.JPG".into());
        app.preview = Some("B.JPG".into());
        app.tx
            .send(Event::PreviewDone(
                app.generation,
                5,
                "A.JPG".into(),
                Ok((
                    egui::ColorImage::new([2, 2], Color32::RED),
                    Some("must-never-open.mov".into()),
                )),
            ))
            .unwrap();
        app.poll(&egui::Context::default());
        assert_eq!(app.preview.as_deref(), Some("B.JPG"));
        assert!(!app.textures.contains_key("A.JPG"));
        assert!(!app.preview_busy);
        assert!(app.error.is_none());
        app.tx
            .send(Event::PreviewDone(
                app.generation,
                4,
                "B.JPG".into(),
                Ok((egui::ColorImage::new([2, 2], Color32::RED), None)),
            ))
            .unwrap();
        app.poll(&egui::Context::default());
        assert!(!app.textures.contains_key("B.JPG"));
    }
    /// The app's own export path on hardware: open the phone, let previews load as the
    /// gallery would, then export the three largest videos with polling as in the window.
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires an unlocked and trusted physical iPhone over USB"]
    fn physical_app_export_speed() {
        let ctx = egui::Context::default();
        let mut app = app();
        let devices = source::devices().expect("USB device discovery");
        let device = devices.first().cloned().expect("No iPhone connected");
        app.open_workspace(Workspace::Device(device));
        let started = Instant::now();
        while app.loading {
            assert!(started.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
            app.poll(&ctx);
        }
        // Previews of the first 40 visible items, as the gallery would request.
        app.sort = Sort::Newest;
        let visible: Vec<Media> = app
            .visible()
            .into_iter()
            .take(40)
            .map(|i| app.items[i].clone())
            .collect();
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_secs(8) {
            app.preview_frame += 1;
            app.thumb_worker
                .begin_frame(app.generation, app.preview_frame);
            for m in &visible {
                app.request_thumb(m);
            }
            std::thread::sleep(Duration::from_millis(16));
            app.poll(&ctx);
        }
        let mut videos: Vec<Media> = app
            .items
            .iter()
            .filter(|m| m.kind == Kind::Video)
            .cloned()
            .collect();
        videos.sort_by_key(|m| std::cmp::Reverse(m.size));
        videos.truncate(3);
        let bytes: u64 = videos.iter().filter_map(|m| m.size).sum();
        let destination = tempfile::tempdir().unwrap();
        app.destination = Some(destination.path().into());
        let t = Instant::now();
        app.begin_export(videos, Mode::Selected);
        while app.exporting {
            assert!(t.elapsed() < Duration::from_secs(600));
            // Keep the preview worker fed as an open gallery would.
            app.preview_frame += 1;
            app.thumb_worker
                .begin_frame(app.generation, app.preview_frame);
            for m in &visible {
                app.request_thumb(m);
            }
            std::thread::sleep(Duration::from_millis(16));
            app.poll(&ctx);
        }
        let secs = t.elapsed().as_secs_f64();
        let run = app.last_run.as_ref().unwrap();
        println!(
            "APP EXPORT: {} bytes in {secs:.1}s = {:.1} MB/s; {:?}",
            bytes,
            bytes as f64 / 1e6 / secs,
            run.outcomes
                .iter()
                .map(|o| format!("{:?}", o.status))
                .collect::<Vec<_>>()
        );
        assert!(run.outcomes.iter().all(|o| o.status == Status::Copied));
        // Photos: per-file costs dominate small files.
        let photos: Vec<Media> = app
            .items
            .iter()
            .filter(|m| m.kind == Kind::Photo)
            .take(20)
            .cloned()
            .collect();
        let bytes: u64 = photos.iter().filter_map(|m| m.size).sum();
        let t = Instant::now();
        let mut stamps = Vec::new();
        let run = export::export(
            photos,
            destination.path().into(),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            |p| {
                if p.outcome.is_some() {
                    stamps.push(t.elapsed().as_millis());
                }
            },
        );
        let secs = t.elapsed().as_secs_f64();
        println!(
            "PHOTO EXPORT: {} files {} bytes in {secs:.2}s = {:.1} MB/s, {:.0} ms/file; done at {stamps:?}",
            run.outcomes.len(),
            bytes,
            bytes as f64 / 1e6 / secs,
            secs * 1000. / run.outcomes.len().max(1) as f64
        );
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires owner's actual manifest and unlocked trusted USB iPhone"]
    fn physical_actual_manifest_and_automatic_previews() {
        let ctx = egui::Context::default();
        let mut app = app();
        let report_root =
            PathBuf::from(std::env::var_os("STILLPORT_DEVICE_REPORT").expect("Set report path"));
        fs::create_dir_all(&report_root).unwrap();
        let path = PathBuf::from(
            std::env::var_os("STILLPORT_MANIFEST").expect("Set actual manifest path"),
        );
        let manifest = crate::manifest::Manifest::parse(&fs::read(path).unwrap()).unwrap();
        let devices = source::devices().unwrap();
        let device = devices
            .iter()
            .find(|d| d.name.to_lowercase().contains("iphone"))
            .expect("No iPhone");
        app.items = source::device_media(device, &Arc::new(AtomicBool::new(false))).unwrap();
        let review = manifest.review(&app.items);
        println!(
            "Actual manifest: {:?} / {} records",
            review.counts(),
            manifest.records.len()
        );
        assert_eq!(manifest.records.len(), 13);
        assert_eq!(review.counts(), (13, 0, 0));
        review.apply(&mut app.items);
        app.album = manifest.name.clone();
        assert_eq!(app.visible().len(), 13);
        let duplicates: Vec<_> = app
            .items
            .iter()
            .filter(|m| {
                m.albums.contains(&manifest.name) && m.name.eq_ignore_ascii_case("IMG_0219.JPG")
            })
            .cloned()
            .collect();
        assert_eq!(duplicates.len(), 2);
        assert_ne!(duplicates[0].key, duplicates[1].key);
        fs::create_dir_all(report_root.join("duplicate-export")).unwrap();
        let run = export::export(
            duplicates,
            report_root.join("duplicate-export"),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert_eq!(run.outcomes.len(), 2);
        let duplicate_export_passed = run.outcomes.iter().all(|r| r.status == Status::Copied)
            && run.outcomes[0].destination != run.outcomes[1].destination;
        println!("Physical duplicate export: {:?}", run.outcomes);
        let mut mismatch = manifest.clone();
        let index = mismatch
            .records
            .iter()
            .position(|r| crate::manifest::basename(&r.base) == "img_0219")
            .unwrap();
        mismatch.records.remove(index);
        assert_eq!(mismatch.review(&app.items).counts(), (11, 0, 1));
        // Preserve completed checks even if a later device stream stalls or fails.
        fs::write(
            report_root.join("manifest-export-results.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "actual_manifest_records": 13,
                "album_items": 13,
                "distinct_duplicate_objects": 2,
                "duplicate_export_passed": duplicate_export_passed,
                "duplicate_export": run.outcomes,
                "mismatch_counts": mismatch.review(&app.items).counts()
            }))
            .unwrap(),
        )
        .unwrap();
        app.album.clear();
        let mut posters = Vec::new();
        for name in ["IMG_0219.JPG", "IMG_0212.MOV"] {
            let item = app
                .items
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(name))
                .unwrap()
                .clone();
            app.preview = Some(item.key.clone());
            app.preview_frame += 1;
            app.thumb_worker
                .begin_frame(app.generation, app.preview_frame);
            let start = Instant::now();
            loop {
                app.ensure_selected_preview();
                app.poll(&ctx);
                if let Some(texture) = app.textures.get(&item.key) {
                    println!(
                        "Automatic {name}: {:?} in {} ms",
                        texture.size(),
                        start.elapsed().as_millis()
                    );
                    posters.push(serde_json::json!({"name":name,"pixels":texture.size(),"ms":start.elapsed().as_millis()}));
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(45),
                    "Automatic {name}: {:?}",
                    app.thumb_errors.get(&item.key)
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // Rapidly change actual media selections and let old events arrive.
        let photos: Vec<_> = app
            .items
            .iter()
            .filter(|m| m.kind == Kind::Photo)
            .take(8)
            .cloned()
            .collect();
        for item in &photos {
            app.preview = Some(item.key.clone());
            app.preview_frame += 1;
            app.thumb_worker
                .begin_frame(app.generation, app.preview_frame);
            if app.preview_busy && app.preview_job.as_ref() != app.preview.as_ref() {
                app.preview_cancel.store(true, Ordering::Relaxed);
            }
            app.ensure_selected_preview();
            app.poll(&ctx);
        }
        let current = photos.last().unwrap();
        let start = Instant::now();
        while !app.textures.contains_key(&current.key) || app.preview_busy {
            assert!(start.elapsed() < Duration::from_secs(45));
            app.poll(&ctx);
            app.ensure_selected_preview();
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(app.preview.as_ref(), Some(&current.key));
        }
        let video = app
            .items
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case("IMG_0212.MOV"))
            .unwrap()
            .clone();
        fs::create_dir_all(report_root.join("playback")).unwrap();
        let playback = export::export(
            vec![video],
            report_root.join("playback"),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert!(matches!(
            playback.outcomes[0].status,
            Status::Copied | Status::AlreadyCopied
        ));
        fs::write(report_root.join("physical-results.json"),serde_json::to_vec_pretty(&serde_json::json!({
            "actual_manifest_records":13,"album_items":13,"duplicate_export_passed":duplicate_export_passed,"duplicate_export":run.outcomes,
            "mismatch_counts":mismatch.review(&app.items).counts(),"automatic_posters":posters,
            "rapid_selection":"passed","video_export":playback.outcomes,"playback_observed":false
        })).unwrap()).unwrap();
        assert!(duplicate_export_passed, "Both distinct USB files must export successfully to different destinations; see manifest-export-results.json");
    }
    #[test]
    fn preview_navigation_stays_inside_filtered_album() {
        let mut app = app();
        app.album = "Travel".into();
        app.preview = Some("B.JPG".into());
        app.step_preview(1);
        assert_eq!(app.preview.as_deref(), Some("C.MOV"));
        app.step_preview(1);
        assert_eq!(app.preview.as_deref(), Some("B.JPG"));
    }
}
impl Stillport {
    fn expand_pairs(&self, mut selected: HashSet<String>) -> HashSet<String> {
        for (photo, video) in &self.pairs {
            if selected.contains(photo) || selected.contains(video) {
                selected.insert(photo.clone());
                selected.insert(video.clone());
            }
        }
        selected
    }
    fn media_kind(&self, m: &Media) -> String {
        let label = if self.pairs.contains_key(&m.key) {
            tr("Live Photo")
        } else {
            tr(m.kind.label())
        };
        let matched = self.inspection.duplicates.contains_key(&m.key)
            && self
                .pairs
                .get(&m.key)
                .is_none_or(|v| self.inspection.duplicates.contains_key(v));
        if matched {
            format!("{label} · {}", tr("On PC"))
        } else {
            label
        }
    }
    fn media_tools_bar(&mut self, ui: &mut egui::Ui) {
        if self.items.is_empty() {
            return;
        }
        let photos: u64 = self
            .items
            .iter()
            .filter(|m| m.kind == Kind::Photo)
            .filter_map(|m| m.size)
            .sum();
        let videos: u64 = self
            .items
            .iter()
            .filter(|m| m.kind == Kind::Video)
            .filter_map(|m| m.size)
            .sum();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} {}  ·  {} {}",
                    tr("Photos"),
                    model::bytes(photos),
                    tr("Videos"),
                    model::bytes(videos)
                ))
                .small()
                .color(muted(ui)),
            );
            if ui.button(tr("Storage & media tools")).clicked() {
                self.show_tools = true;
            }
            if self.inspecting {
                ui.spinner();
                ui.label(tr("Inspecting media…"));
            }
            if self.only_unmatched {
                ui.label(
                    RichText::new(tr("Showing items without a PC match"))
                        .small()
                        .color(TEAL),
                );
                if ui.small_button(tr("Show all")).clicked() {
                    self.only_unmatched = false;
                }
            }
        });
        if !self.thumb_errors.is_empty() && !self.inspecting {
            hint(ui, "Some previews need attention", "Select a file to see what happened. Previews retry automatically; you can retry them again after reconnecting. A preview error does not remove a file from export.");
            if ui.button(tr("Retry unavailable previews")).clicked() {
                self.retry_previews();
            }
        }
        ui.add_space(8.);
    }
    fn begin_inspection(&mut self, pc: Option<PathBuf>) {
        if self.inspecting || self.exporting || self.preview_busy || self.loading {
            return;
        }
        let Some(temp) = self.temp.as_ref().map(|t| t.0.clone()) else {
            self.error = Some("Temporary storage unavailable.".into());
            return;
        };
        self.inspecting = true;
        self.attention_page = 0;
        self.inspect_progress = tr("Preparing inspection…");
        self.thumb_worker.set_paused(true);
        self.inspect_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.inspect_cancel.clone();
        let items = self.items.clone();
        let generation = self.generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let result = crate::media_tools::inspect(items, pc, temp, &cancel, move |text| {
                let _ = progress_tx.send(Event::InspectProgress(generation, text));
            });
            let _ = tx.send(Event::Inspected(generation, result));
        });
    }
    fn tools_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_tools {
            return;
        }
        let closed = dialog(
            ctx,
            "media_tools",
            &tr("Storage & media tools"),
            730.,
            |ui| {
                ui.with_layout(reading_layout(self.preferences.arabic), |ui| {
                ui.set_min_height((ctx.screen_rect().height() - 300.).clamp(280., 520.));
                let photos: Vec<_> = self
                    .items
                    .iter()
                    .filter(|m| m.kind == Kind::Photo)
                    .collect();
                let videos: Vec<_> = self
                    .items
                    .iter()
                    .filter(|m| m.kind == Kind::Video)
                    .collect();
                let photo_bytes: u64 = photos.iter().filter_map(|m| m.size).sum();
                let video_bytes: u64 = videos.iter().filter_map(|m| m.size).sum();
                let unknown = self
                    .items
                    .iter()
                    .filter(|m| m.kind != Kind::Sidecar && m.size.is_none())
                    .count();
                ui.columns(2, |cols| {
                    for (ui, label, n, size) in
                        [(&mut cols[0], "Photos", photos.len(), photo_bytes)].into_iter()
                    {
                        ui.label(tr(label));
                        ui.label(
                            RichText::new(model::bytes(size))
                                .size(28.)
                                .strong()
                                .color(TEAL),
                        );
                        ui.label(format!("{n} {}", tr("files")));
                    }
                    cols[1].label(tr("Videos"));
                    cols[1].label(
                        RichText::new(model::bytes(video_bytes))
                            .size(28.)
                            .strong()
                            .color(TEAL),
                    );
                    cols[1].label(format!("{} {}", videos.len(), tr("files")));
                });
                hint(ui, "About storage totals", "Totals cover available media files, not the whole device. Copying does not free space on the phone.");
                if unknown > 0 {
                    ui.label(format!(
                        "{unknown} {}",
                        tr("files have unknown size and are excluded from totals.")
                    ));
                }
                ui.add_space(14.);
                ui.separator();
                ui.add_space(10.);
                ui.heading(tr("Capture dates & Live Photos"));
                if let Some(folder) = &self.inspection.compared_folder {
                    ui.label(tr("Compared PC folder"));
                    path_label(ui, folder);
                }
                hint(ui, "Read dates from your media", "Read the embedded dates and Apple pair identifiers. USB files are read into temporary local storage one at a time; this can take a while for large videos.");
                check_option(ui,
                    &mut self.group_live,
                    tr("Show confirmed Live Photo pairs as one item"),
                );
                let ready = !self.inspecting
                    && !self.exporting
                    && !self.preview_busy
                    && !self.loading
                    && !self.items.is_empty();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            ready,
                            egui::Button::new(tr("Read dates & Live Photo pairs")),
                        )
                        .clicked()
                    {
                        self.begin_inspection(None);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new(tr("Compare with a PC folder…")))
                        .clicked()
                    {
                        if let Some(root) = rfd::FileDialog::new()
                            .set_title(tr("Choose a PC folder to compare by content"))
                            .pick_folder()
                        {
                            self.begin_inspection(Some(root));
                        }
                    }
                });
                hint(ui, "Find copies already on your PC", "Choose a folder to compare the actual file contents, including subfolders and renamed files. Different conversions do not count as the same original. Your files stay untouched.");
                if self.inspecting {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(display(&self.inspect_progress));
                        if ui
                            .add_enabled(
                                !self.inspect_cancel.load(Ordering::Relaxed),
                                egui::Button::new(tr("Cancel scan")),
                            )
                            .clicked()
                        {
                            self.inspect_cancel.store(true, Ordering::Relaxed);
                        }
                    });
                    ui.label(
                        RichText::new(tr(
                            "Cancellation waits for the current Windows device read to return.",
                        ))
                        .small(),
                    );
                }
                if self.inspection.checked > 0
                    || !self.inspection.errors.is_empty()
                    || self.inspection.cancelled
                {
                    ui.add_space(8.);
                    ui.label(format!(
                        "{} {} · {} {} · {} {}",
                        self.inspection.checked,
                        tr("files inspected"),
                        self.inspection
                            .metadata
                            .values()
                            .filter(|d| d.captured.is_some())
                            .count(),
                        tr("embedded dates"),
                        self.pairs.len(),
                        tr("confirmed Live Photos")
                    ));
                    if self.inspection.cancelled {
                        ui.label(tr("Scan cancelled. Results are partial."));
                    }
                    ui.label(format!(
                        "{} {}",
                        self.inspection.duplicates.len(),
                        tr("files already on this PC")
                    ));
                    check_option(ui,
                        &mut self.only_unmatched,
                        tr("Show only items without a PC match"),
                    );
                    ui.label(RichText::new(tr("Export new items rechecks every known PC match before skipping it. An unmatched or unreadable file is not proof that it is new.")).small());
                    egui::CollapsingHeader::new(tr("Matching PC files")).show(ui, |ui| {
                        ui.scope(|ui| {
                                for m in &self.items {
                                    if let Some(p) = self.inspection.duplicates.get(&m.key) {
                                        ui.label(RichText::new(display(&m.name)).strong());
                                        path_label(ui, p);
                                    }
                                }
                            });
                    });
                    if !self.inspection.errors.is_empty() {
                        egui::CollapsingHeader::new(format!(
                            "{} · {}",
                            tr("Files needing attention"),
                            self.inspection.errors.len()
                        ))
                        .show(ui, |ui| {
                            hint(ui, "Restore access to unavailable media", DEVICE_RECOVERY);
                            let pages = self.inspection.errors.len().div_ceil(10);
                            self.attention_page = self.attention_page.min(pages.saturating_sub(1));
                            ui.horizontal(|ui| {
                                if ui.add_enabled(self.attention_page > 0, egui::Button::new(tr("Previous"))).clicked() { self.attention_page -= 1; }
                                ui.label(format!("{} / {}", self.attention_page + 1, pages));
                                if ui.add_enabled(self.attention_page + 1 < pages, egui::Button::new(tr("Next"))).clicked() { self.attention_page += 1; }
                            });
                            for e in self.inspection.errors.iter().skip(self.attention_page * 10).take(10) {
                                ui.label(display(e));
                                ui.separator();
                            }
                            if ui.add_enabled(ready, egui::Button::new(tr("Retry media scan"))).clicked() {
                                self.begin_inspection(self.inspection.compared_folder.clone());
                            }
                        });
                    }
                }
                ui.add_space(14.);
                ui.separator();
                ui.add_space(10.);
                ui.horizontal_wrapped(|ui| {
                    ui.heading(tr("Largest videos"));
                    for list in [false, true] {
                        if view_button(ui, list, self.tools_list_view == list).clicked() { self.tools_list_view = list; }
                    }
                });
                if ui.button(tr("Show videos, largest first")).clicked() { self.show_largest_videos(None); }
                let mut videos: Vec<_> = self.items.iter().filter(|m| m.kind == Kind::Video).cloned().collect();
                videos.sort_by(|a,b| optional_order(a.size,b.size,true).then(a.name.cmp(&b.name)));
                let videos: Vec<_> = videos.into_iter().take(8).collect();
                if self.tools_list_view {
                    for m in &videos { self.tools_video(ui, m, true, ui.available_width()); }
                } else {
                    let columns = ((ui.available_width()+10.) / 200.).floor().clamp(1.,3.) as usize;
                    let width = (ui.available_width() - 10. * (columns - 1) as f32) / columns as f32;
                    for row in videos.chunks(columns) {
                        ui.horizontal(|ui| { for m in row { self.tools_video(ui, m, false, width); } });
                    }
                }
                if videos.is_empty() {
                    ui.label(tr("No available videos."));
                }
                if self.capture_scene.as_ref().is_some_and(|s| s.contains("tools-bottom")) { ui.scroll_to_cursor(Some(egui::Align::BOTTOM)); }
                });
            },
        );
        if closed {
            self.show_tools = false;
        }
    }
}

/// One window scrollbar, with only visible media rows instantiated and decoded.
fn virtual_rows(
    ui: &mut egui::Ui,
    height: f32,
    count: usize,
    render: impl FnOnce(&mut egui::Ui, std::ops::Range<usize>),
) {
    let stride = height + ui.spacing().item_spacing.y;
    let total = (stride * count as f32 - ui.spacing().item_spacing.y).max(0.);
    let (_, rect) = ui.allocate_space(Vec2::new(ui.available_width(), total));
    let first = (((ui.clip_rect().top() - rect.top()) / stride)
        .floor()
        .max(0.) as usize)
        .min(count);
    let last = ((((ui.clip_rect().bottom() - rect.top()) / stride)
        .ceil()
        .max(0.) as usize)
        + 1)
    .min(count)
    .max(first);
    let visible = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + first as f32 * stride),
        egui::pos2(rect.right(), rect.top() + last as f32 * stride),
    );
    let mut rows = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(visible)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    rows.skip_ahead_auto_ids(first);
    render(&mut rows, first..last);
}
fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let response = ui.add(
        egui::Button::new("")
            .min_size(Vec2::splat(36.))
            .corner_radius(9),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tr("Close"))
    });
    let center = response.rect.center();
    let color = if response.hovered() {
        Color32::from_rgb(196, 64, 58)
    } else {
        ui.visuals().text_color()
    };
    for (a, b) in [
        (Vec2::new(-5., -5.), Vec2::new(5., 5.)),
        (Vec2::new(-5., 5.), Vec2::new(5., -5.)),
    ] {
        ui.painter()
            .line_segment([center + a, center + b], egui::Stroke::new(1.8_f32, color));
    }
    response
        .on_hover_text(tr("Close · Esc"))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn check_option(ui: &mut egui::Ui, checked: &mut bool, text: String) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 30.;
        ui.spacing_mut().icon_width = 20.;
        ui.spacing_mut().icon_spacing = 9.;
        let visuals = &mut ui.style_mut().visuals;
        for w in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            w.corner_radius = egui::CornerRadius::same(4);
            w.bg_stroke.width = 1.5;
        }
        ui.checkbox(checked, text)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}
fn radio_choice<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    choice: T,
    text: &str,
) -> egui::Response {
    let selected = *value == choice;
    let color = if selected {
        Color32::WHITE
    } else {
        ui.visuals().text_color()
    };
    let mut response = ui.add(
        egui::Button::new(RichText::new(format!("    {text}")).color(color))
            .selected(selected)
            .min_size(Vec2::new(88., 36.))
            .corner_radius(8),
    );
    let center = egui::pos2(response.rect.left() + 16., response.rect.center().y);
    ui.painter()
        .circle_stroke(center, 6., egui::Stroke::new(1.5_f32, color));
    if selected {
        ui.painter().circle_filled(center, 3., color);
    }
    if response.clicked() {
        *value = choice;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::RadioButton,
            ui.is_enabled(),
            selected,
            text,
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn hint(ui: &mut egui::Ui, title: &str, body: &str) {
    egui::Frame::new()
        .fill(if ui.visuals().dark_mode {
            Color32::from_rgb(29, 44, 65)
        } else {
            Color32::from_rgb(239, 245, 255)
        })
        .stroke(egui::Stroke::new(1_f32, border(ui)))
        .corner_radius(8)
        .inner_margin(12.)
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 2.).max(1.));
            ui.label(RichText::new(tr(title)).strong().size(13.).color(
                if ui.visuals().dark_mode {
                    Color32::from_rgb(145, 183, 255)
                } else {
                    TEAL
                },
            ));
            ui.scope(|ui| {
                ui.style_mut()
                    .text_styles
                    .insert(egui::TextStyle::Body, egui::FontId::proportional(12.));
                let text = crate::preferences::raw_tr(body);
                if text.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c)) {
                    arabic_label(ui, &text);
                } else {
                    ui.label(text);
                }
            });
        });
}

const DEVICE_RECOVERY: &str = "1. Unlock your iPhone or iPad and keep it awake. Accept Trust or Allow if prompted.\n2. In Settings > Apps > Photos > Transfer to Mac or PC, choose Keep Originals (older iOS: Settings > Photos). Reconnect, then Refresh.\n3. If you use iCloud Photos, open the affected photo or video on the device and wait for the full original to download. Then retry.\nIf it still fails, try a direct USB port and another cable. The app cannot tell from a read error whether a file is in iCloud.";
impl Stillport {
    fn retry_previews(&mut self) {
        self.thumb_errors.clear();
        self.thumb_failures.clear();
        self.preview_attempted.clear();
    }
    fn show_largest_videos(&mut self, preview: Option<String>) {
        self.page = Page::Media;
        self.album_overview = false;
        self.filter = Filter::Videos;
        self.sort = Sort::Largest;
        self.album.clear();
        self.folder.clear();
        self.extension.clear();
        self.search.clear();
        self.only_unmatched = false;
        self.preview = preview;
        self.show_tools = false;
    }
    fn tools_video(&mut self, ui: &mut egui::Ui, media: &Media, list: bool, width: f32) {
        let height = if list { 76. } else { width * 0.58 + 56. };
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                format!("{} · {}", tr("Open video"), media.name),
            )
        });
        if ui.is_rect_visible(rect) {
            self.request_thumb(media);
        }
        let p = ui.painter();
        p.rect_filled(rect, 9., surface(ui));
        p.rect_stroke(
            rect,
            9.,
            egui::Stroke::new(1_f32, if response.hovered() { TEAL } else { border(ui) }),
            egui::StrokeKind::Inside,
        );
        let thumb = if list {
            egui::Rect::from_min_size(rect.min + Vec2::splat(6.), Vec2::new(90., 64.))
        } else {
            egui::Rect::from_min_size(
                rect.min + Vec2::splat(5.),
                Vec2::new(width - 10., width * 0.58 - 5.),
            )
        };
        p.rect_filled(thumb, 6., placeholder(ui));
        if let Some(texture) = self.textures.get(&media.key) {
            paint_image(p, texture, thumb, false);
        } else {
            p.text(
                thumb.center(),
                egui::Align2::CENTER_CENTER,
                "▶",
                egui::FontId::proportional(20.),
                muted(ui),
            );
        }
        let badge = egui::Rect::from_min_size(
            thumb.right_bottom() - Vec2::new(55., 23.),
            Vec2::new(50., 18.),
        );
        p.rect_filled(badge, 4., Color32::from_black_alpha(175));
        p.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            tr("▶ Video"),
            egui::FontId::proportional(10.),
            Color32::WHITE,
        );
        let x = if list {
            thumb.right() + 12.
        } else {
            rect.left() + 10.
        };
        let y = if list {
            rect.top() + 24.
        } else {
            thumb.bottom() + 17.
        };
        let clip =
            egui::Rect::from_min_max(egui::pos2(x, rect.top()), rect.max - Vec2::new(8., 0.));
        p.with_clip_rect(clip).text(
            egui::pos2(x, y),
            egui::Align2::LEFT_CENTER,
            display(&media.name),
            egui::FontId::proportional(13.),
            ui.visuals().text_color(),
        );
        p.with_clip_rect(clip).text(
            egui::pos2(x, y + 22.),
            egui::Align2::LEFT_CENTER,
            format!(
                "{} · {}",
                tr("Video"),
                media
                    .size
                    .map(model::bytes)
                    .unwrap_or_else(|| tr("Unknown size"))
            ),
            egui::FontId::proportional(12.),
            muted(ui),
        );
        if response.clicked() {
            self.show_largest_videos(Some(media.key.clone()));
        }
        response
            .on_hover_text(format!(
                "{}\n{}",
                display(&media.name),
                tr("Open in library")
            ))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}
