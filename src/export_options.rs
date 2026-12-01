use crate::{
    export::{self, Mode, Progress, Run, Status},
    media_tools,
    model::{self, Kind, Media, Source},
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
#[derive(Clone, Default)]
pub struct Options {
    pub date_folders: bool,
    pub jpeg: bool,
    pub mp4: bool,
    pub ffmpeg: Option<PathBuf>,
    pub pc_matches: HashMap<String, PathBuf>,
    pub pair_anchor: HashMap<String, String>,
}
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn stage(m: &Media, root: &Path, c: &AtomicBool) -> io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let p = root.join(export::safe_name(&m.name));
    let mut input = crate::source::open(m)?;
    let mut output = File::create(&p)?;
    let mut h = Sha256::new();
    let mut n = 0;
    let mut b = vec![0; 4 * 1024 * 1024];
    loop {
        media_tools::check_cancel(c)?;
        let got = input.read(&mut b)?;
        if got == 0 {
            break;
        }
        output.write_all(&b[..got])?;
        h.update(&b[..got]);
        n += got as u64;
    }
    output.sync_all()?;
    drop(output);
    if m.size.is_some_and(|s| s != n) {
        return Err(io::Error::other(
            "Incomplete source stream; original not exported.",
        ));
    }
    let expected = (n, format!("{:x}", h.finalize()));
    if media_tools::hash(File::open(&p)?, c)? != expected {
        return Err(io::Error::other("Staging verification failed."));
    }
    Ok(p)
}
pub fn date_folder(root: &Path, date: Option<u64>) -> PathBuf {
    match date {
        Some(n) => {
            let label = model::date_label(n);
            root.join(&label[..4]).join(&label[..7])
        }
        None => root.join("Unknown date"),
    }
}
fn convert(m: &Media, input: &Path, output: &Path, o: &Options, c: &AtomicBool) -> io::Result<()> {
    media_tools::check_cancel(c)?;
    if m.kind == Kind::Photo {
        let mut local = m.clone();
        local.source = Source::Local(input.into());
        let pixels = crate::source::full_image(&local).map_err(io::Error::other)?;
        let rgba: Vec<u8> = pixels
            .pixels
            .iter()
            .flat_map(|p| [p.r(), p.g(), p.b(), p.a()])
            .collect();
        let image = image::RgbaImage::from_raw(pixels.size[0] as u32, pixels.size[1] as u32, rgba)
            .ok_or_else(|| io::Error::other("Invalid image dimensions"))?;
        let orientation = media_tools::metadata(input, Kind::Photo)?
            .orientation
            .unwrap_or(1);
        let image = match orientation {
            2 => image::imageops::flip_horizontal(&image),
            3 => image::imageops::rotate180(&image),
            4 => image::imageops::flip_vertical(&image),
            5 => image::imageops::flip_horizontal(&image::imageops::rotate90(&image)),
            6 => image::imageops::rotate90(&image),
            7 => image::imageops::flip_vertical(&image::imageops::rotate90(&image)),
            8 => image::imageops::rotate270(&image),
            _ => image,
        };
        let rgb = image::DynamicImage::ImageRgba8(image).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(File::create(output)?, 92)
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(io::Error::other)?;
        // Decode the complete JPEG before handing it to the verified copier.
        image::ImageReader::open(output)?
            .with_guessed_format()?
            .decode()
            .map_err(io::Error::other)?;
    } else {
        let exe = o.ffmpeg.as_ref().ok_or_else(|| {
            io::Error::other("Choose a local FFmpeg executable to create MP4 copies.")
        })?;
        let mut command = std::process::Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let log = output.with_extension("log");
        let stderr = File::create(&log)?;
        let mut child = command
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-n", "-i"])
            .arg(input)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-preset",
                "medium",
                "-crf",
                "20",
                "-pix_fmt",
                "yuv420p",
                "-vf",
                "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
            ])
            .arg(output)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .spawn()?;
        loop {
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Conversion cancelled; original retained.",
                ));
            }
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(io::Error::other(format!(
                        "MP4 conversion failed: {}",
                        fs::read_to_string(&log)
                            .unwrap_or_default()
                            .chars()
                            .take(1000)
                            .collect::<String>()
                    )));
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Decode the whole converted video/audio with FFmpeg, in addition to destination SHA-256.
        let mut verify = std::process::Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            verify.creation_flags(0x08000000);
        }
        let mut child = verify
            .args(["-nostdin", "-v", "error", "-xerror", "-i"])
            .arg(output)
            .args(["-f", "null", "-"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        loop {
            if c.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Validation cancelled; original retained.",
                ));
            }
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(io::Error::other(
                        "Converted MP4 failed decode validation; original retained.",
                    ));
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    media_tools::check_cancel(c)?;
    if fs::metadata(output)?.len() == 0 {
        return Err(io::Error::other("Conversion produced an empty file."));
    }
    Ok(())
}
pub fn run(
    items: Vec<Media>,
    dest: PathBuf,
    mode: Mode,
    c: Arc<AtomicBool>,
    o: Options,
    scratch: PathBuf,
    mut progress: impl FnMut(Progress),
) -> Run {
    let mut o = o;
    // A partial PC match must not split a confirmed Live Photo across folders.
    for (video, photo) in &o.pair_anchor {
        let together = match (o.pc_matches.get(photo), o.pc_matches.get(video)) {
            (Some(p), Some(v)) if p != v && p.parent() == v.parent() => {
                [photo, video].iter().all(|key| {
                    let Some(m) = items.iter().find(|m| &m.key == *key) else {
                        return false;
                    };
                    let Some(path) = o.pc_matches.get(*key) else {
                        return false;
                    };
                    let found = crate::source::open(m).and_then(|r| media_tools::hash(r, &c));
                    match found {
                        Ok(source) if m.size.is_none_or(|n| n == source.0) => {
                            File::open(path).and_then(|f| media_tools::hash(f, &c)).ok()
                                == Some(source)
                        }
                        _ => false,
                    }
                })
            }
            _ => false,
        };
        if !together {
            o.pc_matches.remove(photo);
            o.pc_matches.remove(video);
        }
    }
    if !o.date_folders && !o.jpeg && !o.mp4 && o.pc_matches.is_empty() {
        return export::export(items, dest, mode, c, progress);
    }
    let total = items.len();
    let mut outcomes = vec![];
    let mut dates: HashMap<String, Option<u64>> = HashMap::new();
    let mut report = None;
    let mut warnings = Vec::new();
    // Photos establish the shared date folder for motion and sidecar companions.
    let mut items = items;
    items.sort_by_key(|m| match m.kind {
        Kind::Photo => 0,
        Kind::Video => 1,
        Kind::Sidecar => 2,
    });
    for (index, m) in items.into_iter().enumerate() {
        let mut outcome = export::base(&m, &dest);
        let attempt = (|| -> io::Result<()> {
            media_tools::check_cancel(&c)?;
            progress(Progress {
                completed: index,
                total,
                item: format!("Preparing {}", m.name),
                bytes: 0,
                item_size: m.size,
                attempt: 1,
                key: m.key.clone(),
                outcome: None,
            });
            let root = Scratch(scratch.join(format!("export-options-{}", export::stamp())));
            fs::create_dir(&root.0)?;
            let source_path = if o.date_folders {
                Some(stage(&m, &root.0, &c)?)
            } else {
                None
            };
            if matches!(mode, Mode::New) {
                if let Some(pc) = o.pc_matches.get(&m.key) {
                    let a = if let Some(p) = &source_path {
                        media_tools::hash(File::open(p)?, &c)?
                    } else {
                        media_tools::hash(crate::source::open(&m)?, &c)?
                    };
                    if m.size.is_none_or(|n| n == a.0)
                        && File::open(pc).and_then(|f| media_tools::hash(f, &c)).ok()
                            == Some(a.clone())
                    {
                        outcome.status = Status::AlreadyCopied;
                        outcome.destination = pc.display().to_string();
                        outcome.bytes = a.0;
                        outcome.sha256 = Some(a.1);
                        outcome.reason="Source and existing PC file rechecked with SHA-256. No new copy needed.".into();
                        outcome.completeness = "Content match verified".into();
                        // Conversion is still requested even when the original already exists on the PC.
                        if !needs_conversion(&m, &o) {
                            return Ok(());
                        }
                    }
                }
            }
            let name_stem = m
                .name
                .rsplit_once('.')
                .map_or(m.name.as_str(), |(s, _)| s)
                .to_ascii_lowercase();
            let group = format!("{}|{}", m.folder, name_stem);
            let embedded = source_path
                .as_ref()
                .and_then(|p| media_tools::metadata(p, m.kind).ok())
                .and_then(|d| {
                    d.date_text
                        .as_ref()
                        .and_then(|text| text.get(..10))
                        .and_then(|date| crate::manifest::parse_date(&date.replace(':', "-")))
                        .or(d.captured)
                });
            let date = dates
                .get(o.pair_anchor.get(&m.key).unwrap_or(&group))
                .copied()
                .flatten()
                .or(embedded)
                .or(m.captured)
                .or(m.device_created);
            if m.kind == Kind::Photo {
                dates.insert(group, date);
                dates.insert(m.key.clone(), date);
            }
            let folder = if o.date_folders {
                date_folder(&dest, date)
            } else {
                dest.clone()
            };
            fs::create_dir_all(&folder)?;
            let mut local = m.clone();
            if let Some(p) = source_path {
                local.source = Source::Local(p);
            }
            if outcome.status != Status::AlreadyCopied {
                let copied =
                    export::export(vec![local], folder.clone(), mode, c.clone(), |mut p| {
                        p.completed = index;
                        p.total = total;
                        if p.outcome.is_some() {
                            p.outcome = None;
                        }
                        progress(p);
                    });
                report = copied.report;
                if let Some(w) = copied.warning {
                    warnings.push(w);
                }
                outcome = copied
                    .outcomes
                    .into_iter()
                    .next()
                    .ok_or_else(|| io::Error::other("No copy result"))?;
            }
            if needs_conversion(&m, &o)
                && matches!(outcome.status, Status::Copied | Status::AlreadyCopied)
            {
                progress(Progress {
                    completed: index,
                    total,
                    item: format!("Converting {}", m.name),
                    bytes: 0,
                    item_size: None,
                    attempt: 1,
                    key: m.key.clone(),
                    outcome: None,
                });
                let ext = if m.kind == Kind::Photo { "jpg" } else { "mp4" };
                let name = format!(
                    "{}-compatible.{ext}",
                    m.name.rsplit_once('.').map_or(m.name.as_str(), |(s, _)| s)
                );
                let output = root.0.join(&name);
                convert(&m, Path::new(&outcome.destination), &output, &o, &c)?;
                let mut derivative = m.clone();
                derivative.name = name;
                derivative.key = format!("{}|compatible-v1-{ext}", m.key);
                derivative.source = Source::Local(output.clone());
                derivative.size = Some(fs::metadata(output)?.len());
                let converted =
                    export::export(vec![derivative], folder, Mode::New, c.clone(), |_| {});
                if let Some(d) = converted.outcomes.into_iter().next() {
                    outcome.reason.push_str(&format!(
                        " Compatible copy: {} — {}. {}",
                        d.destination,
                        d.status.label(),
                        d.reason
                    ));
                    if d.status == Status::Copied
                        || !matches!(d.status, Status::Copied | Status::AlreadyCopied)
                    {
                        outcome.status = d.status;
                    }
                    outcome.derivatives.push(d);
                }
                if let Some(w) = converted.warning {
                    warnings.push(w);
                }
            }
            Ok(())
        })();
        if let Err(e) = attempt {
            let saved = if matches!(outcome.status, Status::Copied | Status::AlreadyCopied) {
                format!(" Original verified at {}.", outcome.destination)
            } else {
                String::new()
            };
            outcome.status = if e.kind() == io::ErrorKind::Interrupted {
                Status::Skipped
            } else {
                Status::Failed
            };
            outcome.reason = format!("{e}{saved}");
        }
        progress(Progress {
            completed: index + 1,
            total,
            item: m.name.clone(),
            bytes: outcome.bytes,
            item_size: m.size,
            attempt: outcome.attempts,
            key: m.key,
            outcome: Some(outcome.clone()),
        });
        outcomes.push(outcome);
    }
    if let Ok(p) = export::save_report(&dest, &outcomes) {
        report = Some(p);
    } else {
        warnings.push("Combined report could not be saved; results remain in this window.".into());
    }
    Run {
        outcomes,
        report,
        warning: if warnings.is_empty() {
            None
        } else {
            Some(warnings.join("\n"))
        },
    }
}
fn needs_conversion(m: &Media, o: &Options) -> bool {
    (o.jpeg
        && m.kind == Kind::Photo
        && ["heic", "heif"]
            .iter()
            .any(|e| m.name.to_lowercase().ends_with(&format!(".{e}"))))
        || (o.mp4 && m.kind == Kind::Video)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str, p: &Path) -> Media {
        let path = p.join(name);
        fs::write(&path, b"preserved original").unwrap();
        Media {
            key: name.into(),
            source: Source::Local(path),
            name: name.into(),
            folder: "DCIM".into(),
            size: Some(18),
            kind: crate::model::kind(name).unwrap(),
            sample: true,
            albums: vec![],
            modified: None,
            captured: crate::manifest::parse_date("2026-11-30T10:00:00Z"),
            device_created: None,
        }
    }
    #[test]
    fn date_folders_keep_original_and_motion_together_and_repeat() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let p = fixture("one.jpg", src.path());
        let mut v = fixture("one.mov", src.path());
        v.captured = crate::manifest::parse_date("2026-12-01");
        let options = Options {
            date_folders: true,
            ..Default::default()
        };
        let run = run(
            vec![v.clone(), p.clone()],
            dst.path().into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            options.clone(),
            tmp.path().into(),
            |_| {},
        );
        assert!(run.outcomes.iter().all(|o| o.status == Status::Copied));
        for name in ["one.jpg", "one.mov"] {
            assert_eq!(
                fs::read(dst.path().join("2026/2026-11").join(name)).unwrap(),
                b"preserved original"
            );
        }
        let again = super::run(
            vec![p, v],
            dst.path().into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            options,
            tmp.path().into(),
            |_| {},
        );
        assert!(again
            .outcomes
            .iter()
            .all(|o| o.status == Status::AlreadyCopied));
        assert!(again.report.unwrap().is_file());
    }
    #[test]
    fn partial_pc_match_keeps_confirmed_live_photo_together() {
        let src = tempfile::tempdir().unwrap();
        let pc = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let p = fixture("one.jpg", src.path());
        let v = fixture("other.mov", src.path());
        let old = pc.path().join("old.jpg");
        fs::write(&old, b"preserved original").unwrap();
        let o = Options {
            pc_matches: HashMap::from([(p.key.clone(), old)]),
            pair_anchor: HashMap::from([(v.key.clone(), p.key.clone())]),
            ..Default::default()
        };
        let r = run(
            vec![p, v],
            dst.path().into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            o,
            src.path().into(),
            |_| {},
        );
        assert!(r.outcomes.iter().all(|o| o.status == Status::Copied));
        assert!(dst.path().join("one.jpg").exists());
        assert!(dst.path().join("other.mov").exists());
    }
    #[test]
    fn unknown_date_is_labelled() {
        assert!(date_folder(Path::new("root"), None).ends_with("Unknown date"));
    }
    #[test]
    fn failed_conversion_preserves_original_and_is_retryable() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let v = fixture("one.mov", src.path());
        let r = run(
            vec![v],
            dst.path().into(),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            Options {
                mp4: true,
                ..Default::default()
            },
            tmp.path().into(),
            |_| {},
        );
        assert_eq!(r.outcomes[0].status, Status::Failed);
        assert!(r.outcomes[0].reason.contains("Original verified"));
        assert_eq!(
            fs::read(dst.path().join("one.mov")).unwrap(),
            b"preserved original"
        );
    }
    #[test]
    fn pc_match_rechecked_and_changed_file_is_copied() {
        let src = tempfile::tempdir().unwrap();
        let pc = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = fixture("one.jpg", src.path());
        let existing = pc.path().join("renamed.jpg");
        fs::write(&existing, b"preserved original").unwrap();
        let o = Options {
            pc_matches: HashMap::from([(m.key.clone(), existing.clone())]),
            ..Default::default()
        };
        let first = run(
            vec![m.clone()],
            dst.path().into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            o.clone(),
            src.path().into(),
            |_| {},
        );
        assert_eq!(first.outcomes[0].status, Status::AlreadyCopied);
        assert!(!dst.path().join("one.jpg").exists());
        fs::write(existing, b"changed").unwrap();
        let second = run(
            vec![m],
            dst.path().into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            o,
            src.path().into(),
            |_| {},
        );
        assert_eq!(second.outcomes[0].status, Status::Copied);
    }
    #[test]
    fn selected_export_still_copies_when_pc_match_exists() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = fixture("one.jpg", src.path());
        let o = Options {
            pc_matches: HashMap::from([(
                m.key.clone(),
                match &m.source {
                    Source::Local(p) => p.clone(),
                    _ => unreachable!(),
                },
            )]),
            ..Default::default()
        };
        let r = run(
            vec![m],
            dst.path().into(),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            o,
            src.path().into(),
            |_| {},
        );
        assert_eq!(r.outcomes[0].status, Status::Copied);
    }
    #[test]
    fn cancelled_export_never_claims_complete() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = fixture("one.jpg", src.path());
        let r = run(
            vec![m],
            dst.path().into(),
            Mode::Selected,
            Arc::new(AtomicBool::new(true)),
            Options {
                date_folders: true,
                ..Default::default()
            },
            src.path().into(),
            |_| {},
        );
        assert_eq!(r.outcomes[0].status, Status::Skipped);
        assert!(!dst.path().join("one.jpg").exists());
    }
    #[test]
    fn native_full_image_conversion_keeps_resolution() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = fixture("synthetic.heic", src.path());
        let image = image::RgbImage::from_pixel(2400, 1200, image::Rgb([30, 80, 150]));
        let input = src.path().join("fixture.png");
        image.save(&input).unwrap();
        m.source = Source::Local(input.clone());
        m.size = Some(fs::metadata(input).unwrap().len());
        let output = dst.path().join("copy.jpg");
        convert(
            &m,
            match &m.source {
                Source::Local(p) => p,
                _ => unreachable!(),
            },
            &output,
            &Options::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(image::image_dimensions(output).unwrap(), (2400, 1200));
    }
}
