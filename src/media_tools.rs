//! Local media inspection and content-based PC matching; never writes to sources.
use crate::{
    model::{Kind, Media, Source},
    source,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Debug, Default)]
pub struct Metadata {
    pub orientation: Option<u16>,
    pub captured: Option<u64>,
    pub date_text: Option<String>,
    pub asset: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Inspection {
    pub compared_folder: Option<PathBuf>,
    pub metadata: HashMap<String, Metadata>,
    pub duplicates: HashMap<String, PathBuf>,
    pub errors: Vec<String>,
    pub checked: usize,
    pub cancelled: bool,
}
pub fn check_cancel(c: &AtomicBool) -> io::Result<()> {
    if c.load(Ordering::Relaxed) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"))
    } else {
        Ok(())
    }
}
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub fn hash(mut r: impl Read, c: &AtomicBool) -> io::Result<(u64, String)> {
    let mut h = Sha256::new();
    let mut n = 0;
    let mut b = vec![0; 4 * 1024 * 1024];
    loop {
        check_cancel(c)?;
        let got = r.read(&mut b)?;
        if got == 0 {
            break;
        }
        h.update(&b[..got]);
        n += got as u64;
    }
    Ok((n, format!("{:x}", h.finalize())))
}
fn pc_files(root: &Path, c: &AtomicBool) -> io::Result<Vec<(PathBuf, u64)>> {
    let mut dirs = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        check_cancel(c)?;
        for e in fs::read_dir(dir)? {
            check_cancel(c)?;
            let e = e?;
            let m = e.path().symlink_metadata()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    continue;
                }
            }
            if m.file_type().is_symlink() {
                continue;
            }
            if m.is_dir() {
                dirs.push(e.path());
            } else if m.is_file() && crate::model::kind(&e.file_name().to_string_lossy()).is_some()
            {
                files.push((e.path(), m.len()));
            }
        }
    }
    Ok(files)
}
pub fn inspect(
    items: Vec<Media>,
    pc: Option<PathBuf>,
    scratch: PathBuf,
    c: &AtomicBool,
    mut progress: impl FnMut(String),
) -> Inspection {
    let mut out = Inspection {
        compared_folder: pc.clone(),
        ..Default::default()
    };
    let files = if let Some(root) = pc {
        progress("Reading the PC folder…".into());
        match pc_files(&root, c) {
            Ok(f) => f,
            Err(e) => {
                out.errors.push(format!("PC scan incomplete: {e}"));
                vec![]
            }
        }
    } else {
        vec![]
    };
    let mut sizes: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for (p, n) in files {
        sizes.entry(n).or_default().push(p);
    }
    let mut hashes: HashMap<PathBuf, Option<String>> = HashMap::new();
    for (i, m) in items
        .iter()
        .enumerate()
        .filter(|(_, m)| m.kind != Kind::Sidecar)
    {
        if c.load(Ordering::Relaxed) {
            out.cancelled = true;
            break;
        }
        progress(format!("{} / {} · {}", i + 1, items.len(), m.name));
        let mut attempt = || -> io::Result<()> {
            let temp = Scratch(scratch.join(format!(
                "metadata-{}-{}",
                crate::export::stamp(),
                crate::export::safe_name(&m.name)
            )));
            let mut expected = m.size;
            let (path, n, digest) = match &m.source {
                Source::Local(p) => {
                    let (n, h) = hash(File::open(p)?, c)?;
                    (p.clone(), n, h)
                }
                _ => {
                    let (mut input, current_size) = source::open_sized(m)?;
                    expected = current_size;
                    let mut output = File::create(&temp.0)?;
                    let mut h = Sha256::new();
                    let mut n = 0;
                    let mut b = vec![0; 4 * 1024 * 1024];
                    loop {
                        check_cancel(c)?;
                        let got = input.read(&mut b)?;
                        if got == 0 {
                            break;
                        }
                        output.write_all(&b[..got])?;
                        h.update(&b[..got]);
                        n += got as u64;
                    }
                    drop(output);
                    (temp.0.clone(), n, format!("{:x}", h.finalize()))
                }
            };
            if expected.is_some_and(|s| s != n) {
                return Err(io::Error::other(
                    "Incomplete source stream; refresh and retry.",
                ));
            }
            out.metadata.insert(m.key.clone(), metadata(&path, m.kind)?);
            if let Some(candidates) = sizes.get(&n) {
                for p in candidates {
                    check_cancel(c)?;
                    if !hashes.contains_key(p) {
                        let h = match File::open(p).and_then(|f| hash(f, c)) {
                            Ok((_, h)) => Some(h),
                            Err(e) => {
                                out.errors.push(format!("{}: {e}", p.display()));
                                None
                            }
                        };
                        hashes.insert(p.clone(), h);
                    }
                    if hashes.get(p).and_then(|h| h.as_ref()) == Some(&digest) {
                        out.duplicates.insert(m.key.clone(), p.clone());
                        break;
                    }
                }
            }
            Ok(())
        };
        let mut result = attempt();
        if result
            .as_ref()
            .is_err_and(|e| e.kind() != io::ErrorKind::Interrupted)
            && matches!(m.source, Source::Wpd { .. })
            && !c.load(Ordering::Relaxed)
        {
            result = attempt();
        }
        match result {
            Ok(()) => out.checked += 1,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                out.cancelled = true;
                break;
            }
            Err(e) => out.errors.push(format!("{}: {e}", m.name)),
        }
    }
    out
}
fn u16_at(b: &[u8], p: usize, le: bool) -> Option<u16> {
    let a = b.get(p..p.checked_add(2)?)?.try_into().ok()?;
    Some(if le {
        u16::from_le_bytes(a)
    } else {
        u16::from_be_bytes(a)
    })
}
fn u32_at(b: &[u8], p: usize, le: bool) -> Option<u32> {
    let a = b.get(p..p.checked_add(4)?)?.try_into().ok()?;
    Some(if le {
        u32::from_le_bytes(a)
    } else {
        u32::from_be_bytes(a)
    })
}
fn text(b: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(b).ok()?.trim_matches('\0').trim();
    if s.is_empty() {
        None
    } else {
        Some(s.into())
    }
}
fn uuid(s: &str) -> Option<String> {
    let s = s.trim_matches('\0').trim();
    if s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
    {
        Some(s.to_ascii_lowercase())
    } else {
        None
    }
}
fn ifd(b: &[u8], at: usize, le: bool, depth: u8, out: &mut Metadata) {
    if depth > 3 {
        return;
    }
    let Some(count) = u16_at(b, at, le).filter(|n| *n <= 512) else {
        return;
    };
    let mut date = None;
    let mut offset = None;
    for i in 0..count as usize {
        let p = at + 2 + i * 12;
        let Some(tag) = u16_at(b, p, le) else {
            break;
        };
        let Some(typ) = u16_at(b, p + 2, le) else {
            break;
        };
        let Some(n) = u32_at(b, p + 4, le).filter(|n| *n <= 65536) else {
            continue;
        };
        let Some(v) = u32_at(b, p + 8, le) else {
            continue;
        };
        if tag == 0x0112 && typ == 3 {
            out.orientation = u16_at(b, p + 8, le).filter(|n| (1..=8).contains(n));
        }
        if tag == 0x8769 {
            ifd(b, v as usize, le, depth + 1, out);
            continue;
        }
        let len = n as usize;
        let start = if len <= 4 { p + 8 } else { v as usize };
        let Some(data) = b.get(start..start.saturating_add(len)) else {
            continue;
        };
        if typ == 2 && tag == 0x9003 {
            date = text(data);
        }
        if typ == 2 && tag == 0x9011 {
            offset = text(data);
        }
        if tag == 0x927c && data.starts_with(b"Apple iOS\0") && data.len() > 16 {
            let ml = data.get(12..14) == Some(b"II");
            if let Some(c) = u16_at(data, 14, ml).filter(|c| *c < 512) {
                for j in 0..c as usize {
                    let q = 16 + j * 12;
                    if u16_at(data, q, ml) == Some(17) && u16_at(data, q + 2, ml) == Some(2) {
                        if let (Some(n), Some(v)) =
                            (u32_at(data, q + 4, ml), u32_at(data, q + 8, ml))
                        {
                            if let Some(s) = data
                                .get(v as usize..(v as usize).saturating_add(n as usize))
                                .and_then(text)
                            {
                                out.asset = uuid(&s);
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(date) = date {
        let stamp = format!("{}{}", date, offset.as_deref().unwrap_or(""));
        if let Some(n) = crate::manifest::parse_date(&stamp) {
            out.captured = Some(n);
            out.date_text = Some(if offset.is_some() {
                stamp
            } else {
                format!("{date} (camera time; timezone not recorded)")
            });
        }
    }
}
fn photo_metadata(b: &[u8]) -> Metadata {
    let mut out = Metadata::default();
    for (p, h) in b
        .windows(4)
        .enumerate()
        .filter(|(_, h)| *h == b"II*\0" || *h == b"MM\0*")
        .take(32)
    {
        let s = &b[p..];
        let le = h == b"II*\0";
        if let Some(at) = u32_at(s, 4, le) {
            ifd(s, at as usize, le, 0, &mut out);
        }
        if out.captured.is_some() && out.asset.is_some() {
            break;
        }
    }
    out
}
fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut p = 0;
    let mut out = Vec::new();
    while p + 8 <= b.len() {
        let n = u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize;
        let kind = b[p + 4..p + 8].try_into().unwrap();
        let (len, head) = if n == 1 {
            if p + 16 > b.len() {
                break;
            }
            (
                u64::from_be_bytes(b[p + 8..p + 16].try_into().unwrap()) as usize,
                16,
            )
        } else if n == 0 {
            (b.len() - p, 8)
        } else {
            (n, 8)
        };
        if len < head || len > b.len() - p {
            break;
        }
        out.push((kind, &b[p + head..p + len]));
        p += len;
    }
    out
}
fn movie_metadata(b: &[u8], out: &mut Metadata, depth: u8) {
    if depth > 8 {
        return;
    }
    for (kind, data) in boxes(b) {
        if &kind == b"meta" && data.len() > 4 {
            let children = boxes(&data[4..]);
            let keys = children.iter().find(|(k, _)| k == b"keys").map(|(_, d)| *d);
            let ilst = children.iter().find(|(k, _)| k == b"ilst").map(|(_, d)| *d);
            if let (Some(keys), Some(ilst)) = (keys, ilst) {
                if keys.len() >= 8 {
                    let mut p = 8;
                    let mut names = Vec::new();
                    for _ in 0..u32::from_be_bytes(keys[4..8].try_into().unwrap()).min(512) {
                        let Some(n) = u32_at(keys, p, false).map(|x| x as usize) else {
                            break;
                        };
                        if n < 8 || n > keys.len().saturating_sub(p) {
                            break;
                        }
                        names.push(text(&keys[p + 8..p + n]).unwrap_or_default());
                        p += n;
                    }
                    for (k, value) in boxes(ilst) {
                        let i = u32::from_be_bytes(k) as usize;
                        if let Some(name) = i.checked_sub(1).and_then(|i| names.get(i)) {
                            for (typ, v) in boxes(value) {
                                if &typ == b"data" && v.len() > 8 {
                                    if let Some(s) = text(&v[8..]) {
                                        if name == "com.apple.quicktime.content.identifier" {
                                            out.asset = uuid(&s);
                                        }
                                        if name == "com.apple.quicktime.creationdate" {
                                            if let Some(n) = crate::manifest::parse_date(&s) {
                                                out.captured = Some(n);
                                                out.date_text = Some(s);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if [*b"moov", *b"udta"].contains(&kind) {
            movie_metadata(data, out, depth + 1);
        }
    }
}
pub fn metadata(path: &Path, kind: Kind) -> io::Result<Metadata> {
    let mut f = File::open(path)?;
    let mut out = Metadata::default();
    if kind == Kind::Photo {
        let mut b = Vec::new();
        f.take(32 * 1024 * 1024).read_to_end(&mut b)?;
        return Ok(photo_metadata(&b));
    }
    let len = f.metadata()?.len();
    let mut p = 0u64;
    while p + 8 <= len {
        f.seek(SeekFrom::Start(p))?;
        let mut h = [0; 8];
        f.read_exact(&mut h)?;
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let (n, head) = if n == 1 {
            let mut x = [0; 8];
            f.read_exact(&mut x)?;
            (u64::from_be_bytes(x), 16)
        } else if n == 0 {
            (len - p, 8)
        } else {
            (n, 8)
        };
        if n < head || n > len - p {
            break;
        }
        if &h[4..] == b"moov" && n - head <= 32 * 1024 * 1024 {
            let mut data = vec![0; (n - head) as usize];
            f.read_exact(&mut data)?;
            movie_metadata(&data, &mut out, 0);
        }
        p += n;
    }
    Ok(out)
}
pub fn confirmed_pairs(
    items: &[Media],
    metadata: &HashMap<String, Metadata>,
) -> HashMap<String, String> {
    let mut ids: HashMap<&str, Vec<&Media>> = HashMap::new();
    for m in items {
        if let Some(id) = metadata.get(&m.key).and_then(|d| d.asset.as_deref()) {
            ids.entry(id).or_default().push(m);
        }
    }
    let mut pairs = HashMap::new();
    for group in ids.values() {
        if group.len() == 2 {
            let a = group[0];
            let b = group[1];
            if a.kind != b.kind
                && [a.kind, b.kind].contains(&Kind::Photo)
                && [a.kind, b.kind].contains(&Kind::Video)
            {
                let (photo, video) = if a.kind == Kind::Photo {
                    (a, b)
                } else {
                    (b, a)
                };
                pairs.insert(photo.key.clone(), video.key.clone());
            }
        }
    }
    pairs
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str, p: &Path) -> Media {
        let path = p.join(name);
        fs::write(&path, b"same content").unwrap();
        Media {
            key: name.into(),
            source: Source::Local(path),
            name: name.into(),
            folder: "DCIM".into(),
            size: Some(12),
            kind: crate::model::kind(name).unwrap(),
            sample: true,
            albums: vec![],
            modified: None,
            captured: None,
            device_created: None,
        }
    }
    pub fn exif() -> Vec<u8> {
        let mut b = vec![0; 128];
        b[..8].copy_from_slice(b"II*\0\x08\0\0\0");
        b[8..10].copy_from_slice(&1u16.to_le_bytes());
        b[10..12].copy_from_slice(&0x8769u16.to_le_bytes());
        b[12..14].copy_from_slice(&4u16.to_le_bytes());
        b[14..18].copy_from_slice(&1u32.to_le_bytes());
        b[18..22].copy_from_slice(&26u32.to_le_bytes());
        b[26..28].copy_from_slice(&2u16.to_le_bytes());
        for (p, tag, n, at) in [(28, 0x9003u16, 20u32, 60u32), (40, 0x9011, 7, 80)] {
            b[p..p + 2].copy_from_slice(&tag.to_le_bytes());
            b[p + 2..p + 4].copy_from_slice(&2u16.to_le_bytes());
            b[p + 4..p + 8].copy_from_slice(&n.to_le_bytes());
            b[p + 8..p + 12].copy_from_slice(&at.to_le_bytes());
        }
        b[60..80].copy_from_slice(b"2026:11:30 10:20:30\0");
        b[80..87].copy_from_slice(b"+02:00\0");
        b
    }
    #[test]
    fn reads_exif_original_with_offset() {
        let m = photo_metadata(&exif());
        assert_eq!(
            m.captured,
            crate::manifest::parse_date("2026-11-30T08:20:30Z")
        );
        assert!(m.date_text.unwrap().contains("+02:00"));
    }
    #[test]
    fn malformed_metadata_never_panics() {
        for n in 0..512 {
            let mut b = vec![255; n];
            if n >= 8 {
                b[..8].copy_from_slice(b"II*\0\xff\xff\xff\xff");
            }
            let _ = photo_metadata(&b);
            let _ = boxes(&b);
        }
    }
    #[test]
    fn matches_renamed_pc_file_by_bytes() {
        let src = tempfile::tempdir().unwrap();
        let pc = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let m = fixture("one.jpg", src.path());
        fs::create_dir(pc.path().join("nested")).unwrap();
        fs::write(pc.path().join("nested/renamed.jpg"), b"same content").unwrap();
        let result = inspect(
            vec![m.clone()],
            Some(pc.path().into()),
            tmp.path().into(),
            &AtomicBool::new(false),
            |_| {},
        );
        assert_eq!(result.checked, 1);
        assert!(result.duplicates[&m.key].ends_with("renamed.jpg"));
        assert!(result.errors.is_empty());
    }
    #[test]
    fn same_name_and_size_different_bytes_are_not_duplicates() {
        let src = tempfile::tempdir().unwrap();
        let pc = tempfile::tempdir().unwrap();
        let m = fixture("one.jpg", src.path());
        fs::write(pc.path().join("one.jpg"), b"other bytes!").unwrap();
        let r = inspect(
            vec![m],
            Some(pc.path().into()),
            src.path().into(),
            &AtomicBool::new(false),
            |_| {},
        );
        assert!(r.duplicates.is_empty());
    }
    #[test]
    fn same_stem_never_proves_live_photo() {
        let src = tempfile::tempdir().unwrap();
        let p = fixture("one.jpg", src.path());
        let v = fixture("one.mov", src.path());
        assert!(confirmed_pairs(&[p, v], &HashMap::new()).is_empty());
    }
    #[test]
    fn only_unique_embedded_identifiers_pair() {
        let src = tempfile::tempdir().unwrap();
        let p = fixture("one.jpg", src.path());
        let v = fixture("different.mov", src.path());
        let mut meta = HashMap::new();
        for m in [&p, &v] {
            meta.insert(
                m.key.clone(),
                Metadata {
                    asset: Some("id".into()),
                    ..Default::default()
                },
            );
        }
        assert_eq!(
            confirmed_pairs(&[p.clone(), v.clone()], &meta).get(&p.key),
            Some(&v.key)
        );
        let mut p2 = p.clone();
        p2.key = "ambiguous".into();
        meta.insert(p2.key.clone(), meta[&p.key].clone());
        assert!(confirmed_pairs(&[p, v, p2], &meta).is_empty());
    }
    fn atom(k: &[u8; 4], b: &[u8]) -> Vec<u8> {
        let mut v = ((b.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend(k);
        v.extend(b);
        v
    }
    #[test]
    fn reads_quicktime_keyed_metadata() {
        let mut keys = vec![0; 4];
        keys.extend(2u32.to_be_bytes());
        for name in [
            "com.apple.quicktime.content.identifier",
            "com.apple.quicktime.creationdate",
        ] {
            let mut entry = b"mdta".to_vec();
            entry.extend(name.as_bytes());
            keys.extend(((entry.len() + 4) as u32).to_be_bytes());
            keys.extend(entry);
        }
        let mut ilst = vec![];
        for (i, value) in [
            "12345678-1234-1234-1234-123456789abc",
            "2026-11-30T10:00:00+02:00",
        ]
        .iter()
        .enumerate()
        {
            let mut data = vec![0, 0, 0, 1, 0, 0, 0, 0];
            data.extend(value.as_bytes());
            ilst.extend(atom(&((i + 1) as u32).to_be_bytes(), &atom(b"data", &data)));
        }
        let mut meta = vec![0; 4];
        meta.extend(atom(b"keys", &keys));
        meta.extend(atom(b"ilst", &ilst));
        let mut out = Metadata::default();
        movie_metadata(&atom(b"meta", &meta), &mut out, 0);
        assert_eq!(
            out.asset.as_deref(),
            Some("12345678-1234-1234-1234-123456789abc")
        );
        assert_eq!(
            out.captured,
            crate::manifest::parse_date("2026-11-30T08:00:00Z")
        );
    }
}
