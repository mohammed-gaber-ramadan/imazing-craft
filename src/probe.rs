//! `--probe-device <report.json>`: read-only hardware measurements of thumbnails,
//! poster fallbacks and USB read throughput. Nothing on the device is changed.
use crate::model::{Kind, Media, Source};
use crate::source;
use serde_json::{json, Value};
use std::{
    io::Read,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

fn ms(t: Instant) -> u128 {
    t.elapsed().as_millis()
}

fn read_bytes(media: &Media, limit: u64) -> Result<(u64, u128), String> {
    let t = Instant::now();
    let mut input = source::open(media).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 8 * 1024 * 1024];
    let mut total = 0u64;
    while total < limit {
        let n = input.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n as u64;
    }
    Ok((total, t.elapsed().as_millis().max(1)))
}

pub fn run(report: &std::path::Path) -> Result<Value, String> {
    let devices = source::devices()?;
    let device = devices.first().ok_or("No Apple device connected")?;
    let cancel = Arc::new(AtomicBool::new(false));
    let t = Instant::now();
    let items = source::device_media(device, &cancel)?;
    let scan_ms = ms(t);
    let pick = |ext: &str, n: usize| -> Vec<Media> {
        items
            .iter()
            .filter(|m| m.name.to_ascii_lowercase().ends_with(ext))
            .take(n)
            .cloned()
            .collect()
    };
    let mut thumbs = Vec::new();
    for m in pick(".heic", 8)
        .into_iter()
        .chain(pick(".jpg", 4))
        .chain(pick(".png", 2))
        .chain(pick(".mov", 4))
    {
        let t = Instant::now();
        let r = source::thumbnail(&m);
        let elapsed = ms(t);
        let decoded = r.as_ref().ok().map(|d| {
            image::load_from_memory(d)
                .map(|i| format!("{}x{}", i.width(), i.height()))
                .unwrap_or_else(|e| {
                    format!("undecodable: {e}; magic {:02x?}", &d[..d.len().min(12)])
                })
        });
        thumbs.push(json!({"name":m.name,"size":m.size,"ms":elapsed,"bytes":r.as_ref().map(|d|d.len()).ok(),"error":r.as_ref().err(),"decoded":decoded}));
    }
    // Full-copy poster for one HEIC and the partial-copy poster for a video.
    let mut posters = Vec::new();
    let tmp = std::env::temp_dir().join(format!("imazing-probe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    for (m, limit) in pick(".heic", 1).into_iter().map(|m| (m, u64::MAX)).chain(
        items
            .iter()
            .filter(|m| m.kind == Kind::Video)
            .max_by_key(|m| m.size)
            .cloned()
            .map(|m| (m, 16 * 1024 * 1024)),
    ) {
        let t = Instant::now();
        let path = tmp.join(&m.name);
        let copied = (|| -> Result<u64, String> {
            let mut input = source::open(&m).map_err(|e| e.to_string())?;
            let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
            std::io::copy(&mut (&mut input).take(limit), &mut out).map_err(|e| e.to_string())
        })();
        let copy_ms = ms(t);
        let local = Media {
            source: Source::Local(path.clone()),
            ..m.clone()
        };
        let t = Instant::now();
        let poster =
            source::local_poster(&local, 512).map(|i| format!("{}x{}", i.size[0], i.size[1]));
        let head = std::fs::read(&path).ok().map(|d| atoms(&d));
        posters.push(json!({"name":m.name,"size":m.size,"copied":copied,"copy_ms":copy_ms,"poster":poster,"poster_ms":ms(t),"atoms":head}));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    // The app's real video path: head + seek to the index + first frames.
    let mut partial = Vec::new();
    let mut videos: Vec<Media> = items
        .iter()
        .filter(|m| m.kind == Kind::Video)
        .cloned()
        .collect();
    videos.sort_by_key(|m| std::cmp::Reverse(m.size));
    for m in videos.iter().take(2).chain(pick(".mov", 2).iter()) {
        let t = Instant::now();
        let r = crate::preview::partial_video_poster(m, &cancel)
            .map(|i| format!("{}x{}", i.size[0], i.size[1]));
        partial.push(json!({"name":m.name,"size":m.size,"ms":ms(t),"poster":r}));
    }
    // The complete preview routine the browser uses, end to end.
    let mut full = Vec::new();
    let small_video = videos.iter().rev().find(|m| m.size.is_some_and(|s| s > 0));
    for m in pick(".heic", 2)
        .iter()
        .chain(pick(".jpg", 1).iter())
        .chain(small_video)
        .chain(pick(".mov", 1).iter())
    {
        let t = Instant::now();
        let r = crate::preview::device_poster(m, &cancel, false, true)
            .map(|i| format!("{}x{}", i.size[0], i.size[1]));
        full.push(json!({"name":m.name,"size":m.size,"ms":ms(t),"poster":r}));
    }
    // Throughput with different read sizes on the largest video.
    let mut speed = Vec::new();
    if let Some(big) = items
        .iter()
        .filter(|m| m.kind == Kind::Video)
        .max_by_key(|m| m.size)
    {
        for chunk in [0usize, 1 << 20, 4 << 20, 8 << 20] {
            source::platform::READ_CHUNK.store(chunk, std::sync::atomic::Ordering::Relaxed);
            let r = read_bytes(big, 96 * 1024 * 1024);
            speed.push(json!({"chunk":chunk,"optimal":source::platform::LAST_OPTIMAL.load(std::sync::atomic::Ordering::Relaxed),"result":r.as_ref().map(|(b,t)|json!({"bytes":b,"ms":t,"mb_s":*b as f64/1e6/(*t as f64/1000.)})).map_err(|e|e.clone())}));
        }
        source::platform::READ_CHUNK.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    // Per-file connection overhead on small files.
    let small: Vec<_> = items
        .iter()
        .filter(|m| m.size.is_some_and(|s| s < 400_000) && m.kind != Kind::Sidecar)
        .take(10)
        .cloned()
        .collect();
    let t = Instant::now();
    let opened: Vec<_> = small
        .iter()
        .map(|m| read_bytes(m, u64::MAX).map(|r| r.0))
        .collect();
    let small_ms = ms(t);
    // Real export of the two largest videos to a scratch folder (device is only read).
    let export_dir =
        std::env::temp_dir().join(format!("imazing-probe-export-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&export_dir);
    let mut export_rows = Vec::new();
    for m in videos.iter().take(2) {
        let t = Instant::now();
        let mut first_byte = None;
        let run = crate::export::export(
            vec![m.clone()],
            export_dir.clone(),
            crate::export::Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            |p| {
                if p.bytes > 0 && first_byte.is_none() {
                    first_byte = Some(t.elapsed().as_millis());
                }
            },
        );
        let total = ms(t);
        let o = run.outcomes.first();
        export_rows.push(
            json!({"name":m.name,"size":m.size,"ms":total,"first_progress_ms":first_byte,
            "mb_s": m.size.map(|s| s as f64/1e6/(total.max(1) as f64/1000.)),
            "status": o.map(|o| format!("{:?}", o.status)), "reason": o.map(|o| o.reason.clone())}),
        );
    }
    // Same exports again with the app's 5-second device scan running alongside.
    let stop = Arc::new(AtomicBool::new(false));
    let scans = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u128>::new()));
    let scanner = {
        let (stop, scans) = (stop.clone(), scans.clone());
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let t = Instant::now();
                let _ = source::devices();
                scans.lock().unwrap().push(t.elapsed().as_millis());
                for _ in 0..50 {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        })
    };
    let _ = std::fs::create_dir_all(export_dir.join("with-scan"));
    let t = Instant::now();
    let run = crate::export::export(
        videos.iter().take(3).cloned().collect(),
        export_dir.join("with-scan"),
        crate::export::Mode::Selected,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    );
    let with_scan_ms = ms(t);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = scanner.join();
    let bytes: u64 = run.outcomes.iter().map(|o| o.bytes).sum();
    export_rows.push(json!({"with_device_scan": true, "ms": with_scan_ms, "bytes": bytes,
        "mb_s": bytes as f64/1e6/(with_scan_ms.max(1) as f64/1000.),
        "statuses": run.outcomes.iter().map(|o| format!("{:?}: {}", o.status, o.reason)).collect::<Vec<_>>(),
        "scan_ms": *scans.lock().unwrap()}));
    let _ = std::fs::remove_dir_all(&export_dir);
    let mut by_created: Vec<&Media> = items.iter().collect();
    by_created.sort_by_key(|m| std::cmp::Reverse(m.device_created.or(m.modified)));
    let dates = json!({
        "captured": items.iter().filter(|m| m.captured.is_some()).count(),
        "device_created": items.iter().filter(|m| m.device_created.is_some()).count(),
        "modified": items.iter().filter(|m| m.modified.is_some()).count(),
        "folders": items.iter().map(|m| m.folder.clone()).collect::<std::collections::BTreeSet<_>>(),
        "newest_by_created": by_created.iter().take(12).map(|m| format!("{} | {} | c={:?} m={:?}", m.folder, m.name, m.device_created.map(crate::model::date_label), m.modified.map(crate::model::date_label))).collect::<Vec<_>>(),
        "enumeration_tail": items.iter().rev().take(8).map(|m| format!("{} | {}", m.folder, m.name)).collect::<Vec<_>>(),
    });
    let value = json!({
        "dates": dates,
        "export": export_rows,
        "device": device.name, "items": items.len(), "scan_ms": scan_ms,
        "photos": items.iter().filter(|m|m.kind==Kind::Photo).count(),
        "videos": items.iter().filter(|m|m.kind==Kind::Video).count(),
        "thumbnails": thumbs, "posters": posters, "partial_video": partial, "preview_routine": full, "speed": speed,
        "small_files": {"count": small.len(), "ms": small_ms, "results": format!("{opened:?}")},
    });
    std::fs::write(report, serde_json::to_vec_pretty(&value).unwrap())
        .map_err(|e| e.to_string())?;
    Ok(value)
}

/// Top-level MP4/MOV atoms visible in the copied prefix (where `moov` sits).
fn atoms(d: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= d.len() && out.len() < 12 {
        let mut size = u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as u64;
        let name = String::from_utf8_lossy(&d[i + 4..i + 8]).into_owned();
        if size == 1 && i + 16 <= d.len() {
            size = u64::from_be_bytes(d[i + 8..i + 16].try_into().unwrap());
        }
        out.push(format!("{name}@{i}+{size}"));
        if size < 8 {
            break;
        }
        i = i.saturating_add(size as usize);
    }
    out
}
