use crate::{model::Media, source};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Copied,
    AlreadyCopied,
    Skipped,
    Failed,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Copied => "Copied",
            Self::AlreadyCopied => "Already copied",
            Self::Skipped => "Skipped",
            Self::Failed => "Failed",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub key: String,
    pub name: String,
    pub source_folder: String,
    pub destination: String,
    pub status: Status,
    pub reason: String,
    pub bytes: u64,
    pub expected_size: Option<u64>,
    pub completeness: String,
    pub sha256: Option<String>,
    pub attempts: u8,
    pub sample: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derivatives: Vec<Outcome>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Receipt {
    key: String,
    file: String,
    bytes: u64,
    sha256: String,
}
#[derive(Clone, Debug)]
#[allow(dead_code)] // Every field is part of the progress record; the UI reads some.
pub struct Progress {
    pub completed: usize,
    pub total: usize,
    pub item: String,
    pub bytes: u64,
    pub item_size: Option<u64>,
    pub attempt: u8,
    pub key: String,
    pub outcome: Option<Outcome>,
}
#[derive(Clone, Debug)]
pub struct Run {
    pub outcomes: Vec<Outcome>,
    pub report: Option<PathBuf>,
    pub warning: Option<String>,
}
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Selected,
    New,
}
pub fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
fn cancelled(c: &AtomicBool) -> io::Result<()> {
    if c.load(Ordering::Relaxed) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Cancelled by you.",
        ))
    } else {
        Ok(())
    }
}
pub fn safe_name(original: &str) -> String {
    let mut s: String = original
        .chars()
        .map(|c| {
            if c < ' ' || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim_end_matches([' ', '.']).to_string();
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    if s.is_empty()
        || [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ]
        .contains(&stem.as_str())
    {
        s.insert(0, '_');
    }
    if s.encode_utf16().count() > 180 {
        let ext = Path::new(&s)
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .chars()
            .take(12)
            .collect::<String>();
        s = s.chars().take(72).collect();
        if !ext.is_empty() {
            s.push('.');
            s.push_str(&ext);
        }
    }
    if s.starts_with(".stillport") {
        s.insert(0, '_');
    }
    s
}
/// Create an album folder beneath the user's chosen destination.
pub fn album_destination(parent: &Path, album: &str) -> io::Result<PathBuf> {
    validate_destination(parent)?;
    let folder = parent.join(safe_name(album));
    std::fs::create_dir_all(&folder)?;
    validate_destination(&folder)?;
    Ok(folder)
}
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.into();
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("media");
    match p.extension().and_then(|s| s.to_str()) {
        Some(ext) => format!("{stem} ({n}).{ext}"),
        None => format!("{name} ({n})"),
    }
}
struct OwnedTemp(PathBuf);
impl Drop for OwnedTemp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
struct DestinationLock(PathBuf);
impl Drop for DestinationLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
/// Keeps Windows from sleeping while an export runs (the screen may still turn off).
struct KeepAwake;
impl KeepAwake {
    fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
            };
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        Self
    }
}
impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}
fn hash_file(path: &Path, cancel: &AtomicBool) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        cancelled(cancel)?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, format!("{:x}", hash.finalize())))
}
#[cfg(windows)]
fn commit_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::PCWSTR,
        Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS},
    };
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // Same destination volume; no REPLACE_EXISTING flag. A collision always fails atomically.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|e| io::Error::from_raw_os_error((e.code().0 as u32 & 0xffff) as i32))
}
#[cfg(not(windows))]
fn commit_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}
pub fn validate_destination(dest: &Path) -> io::Result<()> {
    let canonical = dest.canonicalize()?;
    #[cfg(windows)]
    {
        use std::{
            os::windows::ffi::OsStrExt,
            path::{Component, Prefix},
        };
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDriveTypeW};
        let letter = match canonical.components().next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(c) | Prefix::VerbatimDisk(c) => c,
                _ => {
                    return Err(io::Error::other(
                        "Choose a local folder or external drive, not a network share.",
                    ))
                }
            },
            _ => {
                return Err(io::Error::other(
                    "The destination must be an absolute local Windows path.",
                ))
            }
        };
        let root = format!("{}:\\", letter as char);
        let root: Vec<u16> = std::ffi::OsStr::new(&root)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let drive = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
        if drive != 2 && drive != 3 {
            return Err(io::Error::other("Choose a fixed local disk or removable drive. Network and unknown drives are not supported."));
        }
    }
    let _ = canonical;
    Ok(())
}
fn history_directory(dest: &Path) -> io::Result<PathBuf> {
    // Scope duplicate history to the actual destination, including its album.
    let canonical = dest.canonicalize()?;
    let key = canonical.to_string_lossy().to_lowercase();
    let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
    #[cfg(not(test))]
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Windows application data folder unavailable."))?
        .join("Stillport/ExportHistory");
    #[cfg(test)]
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-export-history");
    Ok(root.join(digest))
}
fn read_receipts(dest: &Path) -> io::Result<Vec<Receipt>> {
    let file = match File::open(dest.join(".stillport-receipts.jsonl")) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut result = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line?;
        if line.is_empty() {
            continue;
        }
        let r:Receipt=serde_json::from_str(&line).map_err(|e|io::Error::new(io::ErrorKind::InvalidData,format!("Receipt history is damaged: {e}. Keep it for review; use a different export folder.")))?;
        if r.file != safe_name(&r.file) || Path::new(&r.file).components().count() != 1 {
            return Err(io::Error::other("Unsafe path in receipt history."));
        }
        result.push(r);
    }
    Ok(result)
}
fn append_receipt(dest: &Path, r: &Receipt) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dest.join(".stillport-receipts.jsonl"))?;
    let mut line = serde_json::to_vec(r)?;
    line.push(b'\n');
    file.write_all(&line)?;
    file.sync_all()
}
fn copy_one<F, P>(
    item: &Media,
    dest: &Path,
    history: &Path,
    mode: Mode,
    receipts: &mut Vec<Receipt>,
    cancel: &AtomicBool,
    attempt: u8,
    actual_destination: &mut PathBuf,
    mut open: F,
    mut progress: P,
) -> io::Result<(Status, PathBuf, u64, String, String, Option<Receipt>)>
where
    F: FnMut() -> io::Result<(Box<dyn Read>, Option<u64>)>,
    P: FnMut(u64),
{
    cancelled(cancel)?;
    let temp = OwnedTemp(dest.join(format!(
        ".stillport-{}-{}.part",
        std::process::id(),
        stamp()
    )));
    let output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp.0)?;
    let timing = std::env::var_os("STILLPORT_TIMING").is_some();
    let t0 = std::time::Instant::now();
    let (mut input, expected) = open()?;
    let t_open = t0.elapsed().as_millis();
    // The device read overlaps with the disk write and SHA-256 of the previous block:
    // a writer thread consumes filled buffers and hands them back for reuse.
    const BLOCK: usize = 8 * 1024 * 1024;
    let (full_tx, full_rx) = std::sync::mpsc::sync_channel::<(Vec<u8>, usize)>(3);
    let (empty_tx, empty_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    for _ in 0..4 {
        let _ = empty_tx.send(vec![0; BLOCK]);
    }
    let writer = std::thread::spawn(move || -> io::Result<(File, Sha256)> {
        let mut output = io::BufWriter::with_capacity(BLOCK, output);
        let mut hash = Sha256::new();
        for (buffer, n) in full_rx {
            output.write_all(&buffer[..n])?;
            hash.update(&buffer[..n]);
            let _ = empty_tx.send(buffer);
        }
        let file = output.into_inner().map_err(|e| e.into_error())?;
        Ok((file, hash))
    });
    let mut size = 0;
    let mut last_progress = std::time::Instant::now();
    let pumped = (|| -> io::Result<()> {
        loop {
            cancelled(cancel)?;
            let mut buffer = empty_rx
                .recv()
                .map_err(|_| io::Error::other("The destination writer stopped."))?;
            // Fill most of the block before handing it over (fewer, larger writes).
            let mut n = 0;
            while n < BLOCK / 2 {
                let got = input.read(&mut buffer[n..])?;
                if got == 0 {
                    break;
                }
                n += got;
            }
            if n == 0 {
                return Ok(());
            }
            size += n as u64;
            if expected.is_some_and(|e| size > e) {
                return Err(io::Error::other(
                    "Size mismatch: stream exceeds the reported size. Refresh before retrying.",
                ));
            }
            full_tx
                .send((buffer, n))
                .map_err(|_| io::Error::other("The destination writer stopped."))?;
            if last_progress.elapsed() >= std::time::Duration::from_millis(100) {
                progress(size);
                last_progress = std::time::Instant::now();
            }
        }
    })();
    drop(full_tx);
    let written = writer
        .join()
        .map_err(|_| io::Error::other("The destination writer stopped unexpectedly."))?;
    pumped?;
    let (mut output, hash) = written?;
    progress(size);
    drop(input);
    if let Some(expected) = expected {
        if size != expected {
            return Err(io::Error::other(format!("Incomplete stream: received {size} of {expected} expected bytes. Reconnect and retry.")));
        }
    }
    let verification = if expected != item.size {
        "Current USB transfer size matched; the library size was outdated or described another rendition. Exposed bytes and destination checked by SHA-256. Device-original fidelity unverified."
    } else if expected.is_some() {
        "Reported size matched; exposed bytes and destination checked by SHA-256. Device-original fidelity unverified."
    } else {
        "Expected size unknown: clean stream end and saved SHA-256 checked, but source completeness and device-original fidelity remain unverified."
    };
    let t_read = t0.elapsed().as_millis();
    output.flush()?;
    output.sync_all()?;
    drop(output);
    let t_sync = t0.elapsed().as_millis();
    let digest = format!("{:x}", hash.finalize());
    cancelled(cancel)?;
    // The atomic same-volume commit keeps the same bytes. Verify the final file once
    // against the streaming digest instead of rereading both temporary and final copies.
    if matches!(mode, Mode::New) {
        for r in receipts
            .iter()
            .rev()
            .filter(|r| r.key == item.key && r.sha256 == digest && r.bytes == size)
        {
            let path = dest.join(&r.file);
            if hash_file(&path, cancel).ok() == Some((size, digest.clone())) {
                *actual_destination = path.clone();
                return Ok((
                    Status::AlreadyCopied,
                    path,
                    size,
                    digest,
                    format!("Source and prior destination match. {verification}"),
                    None,
                ));
            }
        }
    }
    let name = safe_name(&item.name);
    for n in 0..10_000 {
        cancelled(cancel)?;
        let file = numbered(&name, n);
        let path = dest.join(&file);
        *actual_destination = path.clone();
        if path.exists() {
            if path.is_file()
                && !receipts
                    .iter()
                    .any(|r| r.file.eq_ignore_ascii_case(&file) && r.key != item.key)
                && hash_file(&path, cancel).ok() == Some((size, digest.clone()))
            {
                let r = Receipt {
                    key: item.key.clone(),
                    file,
                    bytes: size,
                    sha256: digest.clone(),
                };
                append_receipt(history, &r)?;
                receipts.push(r);
                return Ok((
                    Status::AlreadyCopied,
                    path,
                    size,
                    digest,
                    format!("An identical file is already at this destination. {verification}"),
                    None,
                ));
            }
            continue;
        }
        match commit_no_replace(&temp.0, &path) {
            Ok(()) => {}
            Err(_) if path.exists() => continue,
            Err(e) => return Err(e),
        }
        if timing {
            eprintln!(
                "TIMING {} open={t_open} read={t_read} sync={t_sync} commit={}",
                item.name,
                t0.elapsed().as_millis()
            );
        }
        // The final file is re-read and checked by the caller (in the background, while the
        // next file downloads); only then is the receipt written and the item reported.
        let r = Receipt {
            key: item.key.clone(),
            file,
            bytes: size,
            sha256: digest.clone(),
        };
        receipts.push(r.clone());
        let reason = if n > 0 || name != item.name {
            format!("Name adjusted safely for Windows or a collision. {verification}")
        } else {
            verification.to_string()
        };
        let _ = attempt;
        return Ok((Status::Copied, path, size, digest, reason, Some(r)));
    }
    Err(io::Error::other(
        "Too many filename collisions. Choose another folder.",
    ))
}
pub(crate) fn base(item: &Media, dest: &Path) -> Outcome {
    Outcome {
        key: item.key.clone(),
        name: item.name.clone(),
        source_folder: item.folder.clone(),
        destination: dest.join(safe_name(&item.name)).display().to_string(),
        status: Status::Failed,
        reason: String::new(),
        bytes: 0,
        expected_size: item.size,
        completeness: "Not completed".into(),
        sha256: None,
        attempts: 0,
        sample: item.sample,
        derivatives: Vec::new(),
    }
}
pub fn export<P: FnMut(Progress)>(
    items: Vec<Media>,
    dest: PathBuf,
    mode: Mode,
    cancel: Arc<AtomicBool>,
    mut progress: P,
) -> Run {
    let setup = (|| -> io::Result<(DestinationLock, Vec<Receipt>, PathBuf)> {
        validate_destination(&dest)?;
        if !dest.is_dir() {
            return Err(io::Error::other(
                "Choose an existing Windows folder or external drive.",
            ));
        }
        let history = history_directory(&dest)?;
        fs::create_dir_all(&history)?;
        let lock_path = history.join(".stillport-export.lock");
        let mut file=OpenOptions::new().create_new(true).write(true).open(&lock_path)
            .map_err(|e|io::Error::other(format!("Cannot lock the destination: {e}. Another export may be running. A leftover lock after a crash must be reviewed.")))?;
        let lock = DestinationLock(lock_path);
        writeln!(file, "Stillport pid {}", std::process::id())?;
        file.sync_all()?;
        drop(file);
        let receipts = if history.join(".stillport-receipts.jsonl").exists() {
            read_receipts(&history)?
        } else {
            // Preserve old duplicate identities without writing into old exports.
            let legacy = read_receipts(&dest)?;
            for receipt in &legacy {
                append_receipt(&history, receipt)?;
            }
            legacy
        };
        Ok((lock, receipts, history))
    })();
    let (_lock, mut receipts, history) = match setup {
        Ok(x) => x,
        Err(e) => {
            return Run {
                outcomes: items
                    .iter()
                    .map(|m| {
                        let mut o = base(m, &dest);
                        o.reason = e.to_string();
                        o
                    })
                    .collect(),
                report: None,
                warning: Some(e.to_string()),
            }
        }
    };
    let _awake = KeepAwake::new();
    let total = items.len();
    let mut outcomes = Vec::new();
    // A copied file waiting for its final read-back check; it runs on its own thread
    // while the next file downloads, and is reported (in order) once it passes.
    struct Pending {
        index: usize,
        outcome: Outcome,
        receipt: Receipt,
        check: std::thread::JoinHandle<io::Result<(u64, String)>>,
    }
    let finish = |p: Pending,
                  outcomes: &mut Vec<Outcome>,
                  receipts: &mut Vec<Receipt>,
                  progress: &mut P| {
        let Pending {
            index,
            mut outcome,
            receipt,
            check,
        } = p;
        let checked = check
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("The verification check stopped.")));
        let failure = match checked {
            Ok(found) if found == (receipt.bytes, receipt.sha256.clone()) => {
                append_receipt(&history, &receipt).err().map(|e| {
                    (
                        Status::Failed,
                        format!(
                            "Verified file saved at {}, but history could not be written: {e}",
                            outcome.destination
                        ),
                    )
                })
            }
            Ok(_) => Some((
                Status::Failed,
                format!(
                    "Final destination verification failed: {}",
                    outcome.destination
                ),
            )),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Some((
                Status::Skipped,
                "Cancelled during the final check. No completion receipt was written; review the file at the destination.".into(),
            )),
            Err(e) => Some((Status::Failed, format!("Final check could not read the saved file: {e}"))),
        };
        if let Some((status, reason)) = failure {
            if status != Status::Failed || !reason.starts_with("Verified file saved") {
                receipts.retain(|r| !(r.key == receipt.key && r.file == receipt.file));
            }
            outcome.status = status;
            outcome.reason = reason;
        }
        progress(Progress {
            completed: index + 1,
            total,
            item: outcome.name.clone(),
            bytes: outcome.bytes,
            item_size: outcome.expected_size,
            attempt: outcome.attempts,
            key: outcome.key.clone(),
            outcome: Some(outcome.clone()),
        });
        outcomes.push(outcome);
    };
    let mut pending: Option<Pending> = None;
    for (index, item) in items.iter().enumerate() {
        let mut outcome = base(item, &dest);
        let mut verify: Option<Receipt> = None;
        for attempt in 1..=3 {
            // Give an interrupted USB transaction time to settle before reopening.
            // Keep cancellation responsive throughout the retry delay.
            if attempt > 1 && matches!(item.source, crate::model::Source::Wpd { .. }) {
                for _ in 0..(attempt - 1) * 10 {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
            outcome.attempts = attempt;
            progress(Progress {
                completed: index,
                total,
                item: item.name.clone(),
                bytes: 0,
                item_size: item.size,
                attempt,
                key: item.key.clone(),
                outcome: None,
            });
            let mut actual_destination = PathBuf::from(&outcome.destination);
            let result = copy_one(
                item,
                &dest,
                &history,
                mode,
                &mut receipts,
                &cancel,
                attempt,
                &mut actual_destination,
                || source::open_sized(item),
                |bytes| {
                    progress(Progress {
                        completed: index,
                        total,
                        item: item.name.clone(),
                        bytes,
                        item_size: item.size,
                        attempt,
                        key: item.key.clone(),
                        outcome: None,
                    });
                },
            );
            outcome.destination = actual_destination.display().to_string();
            match result {
                Ok((status, path, size, hash, reason, receipt)) => {
                    verify = receipt;
                    outcome.status = status;
                    outcome.destination = path.display().to_string();
                    outcome.bytes = size;
                    outcome.completeness =
                        if reason.contains("Current USB transfer size matched") {
                            outcome.expected_size = Some(size);
                            "Current transfer size matched; listing size differed"
                        } else if item.size.is_some() {
                            "Reported size matched"
                        } else {
                            "Unknown expected size; source completeness unverified"
                        }
                        .into();
                    outcome.sha256 = Some(hash);
                    outcome.reason = reason;
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    outcome.status = Status::Skipped;
                    outcome.reason="Cancelled. No completion receipt was written for this attempt; review any verified final file retained after the commit boundary.".into();
                    break;
                }
                Err(e) => {
                    outcome.reason = e.to_string();
                }
            }
        }
        if cancel.load(Ordering::Relaxed) && outcome.status == Status::Failed {
            outcome.status = Status::Skipped;
            outcome.reason = "Cancelled before this item completed.".into();
        }
        // The previous file's check has overlapped this file's download; report it first.
        if let Some(p) = pending.take() {
            finish(p, &mut outcomes, &mut receipts, &mut progress);
        }
        if let Some(receipt) = verify {
            let path = PathBuf::from(&outcome.destination);
            let cancel = cancel.clone();
            pending = Some(Pending {
                index,
                outcome,
                receipt,
                check: std::thread::spawn(move || hash_file(&path, &cancel)),
            });
            continue;
        }
        outcomes.push(outcome);
        progress(Progress {
            completed: index + 1,
            total,
            item: item.name.clone(),
            bytes: outcomes.last().unwrap().bytes,
            item_size: item.size,
            attempt: outcomes.last().unwrap().attempts,
            key: item.key.clone(),
            outcome: outcomes.last().cloned(),
        });
    }
    if let Some(p) = pending.take() {
        finish(p, &mut outcomes, &mut receipts, &mut progress);
    }
    let report_path = history.join(format!(".stillport-report-{}.json", stamp()));
    let report_result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&report_path)?;
        serde_json::to_writer_pretty(&mut file, &outcomes)?;
        file.sync_all()
    })();
    match report_result {
        Ok(()) => Run {
            outcomes,
            report: Some(report_path),
            warning: None,
        },
        Err(e) => Run {
            outcomes,
            report: None,
            warning: Some(format!(
                "Could not save the report: {e}. Results remain visible in this session."
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Source};

    #[test]
    fn private_history_preserves_distinct_identical_objects() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let a = item(src.path(), "same.jpg", b"same bytes");
        let mut b = a.clone();
        b.key = "second object".into();
        let items = vec![a, b];
        let first = run(items.clone(), dst.path());
        assert!(first.outcomes.iter().all(|o| o.status == Status::Copied));
        assert_ne!(first.outcomes[0].destination, first.outcomes[1].destination);
        let repeated = run(items, dst.path());
        assert!(repeated
            .outcomes
            .iter()
            .all(|o| o.status == Status::AlreadyCopied));
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 2);
        assert!(!first.report.unwrap().starts_with(dst.path()));
    }

    #[test]
    fn legacy_history_is_read_without_creating_new_export_artifacts() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let media = item(src.path(), "old.jpg", b"original");
        fs::write(dst.path().join("old.jpg"), b"original").unwrap();
        let (bytes, sha256) =
            hash_file(&dst.path().join("old.jpg"), &AtomicBool::new(false)).unwrap();
        append_receipt(
            dst.path(),
            &Receipt {
                key: media.key.clone(),
                file: "old.jpg".into(),
                bytes,
                sha256,
            },
        )
        .unwrap();
        let old_history = fs::read(dst.path().join(".stillport-receipts.jsonl")).unwrap();
        let result = run(vec![media], dst.path());
        assert_eq!(result.outcomes[0].status, Status::AlreadyCopied);
        assert_eq!(
            fs::read(dst.path().join(".stillport-receipts.jsonl")).unwrap(),
            old_history
        );
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 2);
        assert!(!result.report.unwrap().starts_with(dst.path()));
        assert_eq!(
            read_receipts(&history_directory(dst.path()).unwrap())
                .unwrap()
                .len(),
            1
        );
    }

    fn item(root: &Path, name: &str, data: &[u8]) -> Media {
        let path = root.join(name);
        fs::write(&path, data).unwrap();
        Media {
            key: name.into(),
            source: Source::Local(path),
            name: name.into(),
            folder: "DCIM".into(),
            size: Some(data.len() as u64),
            kind: Kind::Photo,
            sample: true,
            albums: Vec::new(),
            modified: None,
            captured: None,
            device_created: None,
        }
    }
    fn run(items: Vec<Media>, dest: &Path) -> Run {
        export(
            items,
            dest.into(),
            Mode::New,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
    }
    #[test]
    fn copies_original_bytes_and_records_hash() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "one.heic", b"original-heic-bytes");
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Copied);
        assert_eq!(
            fs::read(dst.path().join("one.heic")).unwrap(),
            b"original-heic-bytes"
        );
        assert!(r.report.is_some());
    }
    #[test]
    fn album_export_uses_named_folder_and_keeps_shared_photo_in_each_album() {
        let source = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let photo = item(source.path(), "shared.JPG", b"original bytes");
        for album in ["Family", "رحلة"] {
            let folder = album_destination(dest.path(), album).unwrap();
            let result = run(vec![photo.clone()], &folder);
            assert_eq!(result.outcomes[0].status, Status::Copied);
            assert_eq!(
                std::fs::read(folder.join("shared.JPG")).unwrap(),
                b"original bytes"
            );
            let report = result.report.unwrap();
            assert!(!report.starts_with(dest.path()));
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
            assert!(report[0]["sha256"].as_str().is_some());
            assert_eq!(
                run(vec![photo.clone()], &folder).outcomes[0].status,
                Status::AlreadyCopied
            );
            assert_eq!(album_destination(dest.path(), album).unwrap(), folder);
            let names: Vec<_> = fs::read_dir(&folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, vec![std::ffi::OsString::from("shared.JPG")]);
        }
        assert!(!dest.path().join("shared.JPG").exists());
    }
    #[test]
    fn collision_never_overwrites() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "one.jpg", b"new");
        fs::write(dst.path().join("one.jpg"), b"old").unwrap();
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Copied);
        assert_eq!(fs::read(dst.path().join("one.jpg")).unwrap(), b"old");
        assert_eq!(fs::read(dst.path().join("one (1).jpg")).unwrap(), b"new");
    }
    #[test]
    fn new_items_rechecks_destination_and_source() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "one.jpg", b"original");
        run(vec![m.clone()], dst.path());
        assert_eq!(
            run(vec![m.clone()], dst.path()).outcomes[0].status,
            Status::AlreadyCopied
        );
        fs::write(dst.path().join("one.jpg"), b"tampered").unwrap();
        assert_eq!(
            run(vec![m.clone()], dst.path()).outcomes[0].status,
            Status::Copied
        );
        fs::write(src.path().join("one.jpg"), b"different").unwrap();
        let mut changed = m;
        changed.size = Some(9);
        assert_eq!(
            run(vec![changed], dst.path()).outcomes[0].status,
            Status::Copied
        );
    }
    #[test]
    fn incomplete_source_is_not_completed_and_temp_is_removed() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = item(src.path(), "one.jpg", b"short");
        m.size = Some(100);
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Failed);
        assert!(!dst.path().join("one.jpg").exists());
        assert!(!fs::read_dir(dst.path()).unwrap().any(|x| x
            .unwrap()
            .path()
            .extension()
            .is_some_and(|x| x == "part")));
    }
    #[test]
    fn cancellation_reports_each_item_and_writes_no_receipt() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let a = item(src.path(), "a.jpg", b"a");
        let b = item(src.path(), "b.jpg", b"b");
        let r = export(
            vec![a, b],
            dst.path().into(),
            Mode::Selected,
            Arc::new(AtomicBool::new(true)),
            |_| {},
        );
        assert_eq!(r.outcomes.len(), 2);
        assert!(r.outcomes.iter().all(|r| r.status == Status::Skipped));
        assert!(!dst.path().join(".stillport-receipts.jsonl").exists());
    }
    #[test]
    fn unknown_size_is_exported_with_explicit_warning() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = item(src.path(), "a.jpg", b"a");
        m.size = None;
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Copied);
        assert_eq!(r.outcomes[0].expected_size, None);
        assert!(r.outcomes[0].reason.contains("Expected size unknown"));
        assert!(r.outcomes[0].completeness.contains("unverified"));
        assert_eq!(fs::read(dst.path().join("a.jpg")).unwrap(), b"a");
    }
    #[test]
    fn unsafe_names_cannot_escape_destination() {
        assert_eq!(safe_name("../CON.jpg"), ".._CON.jpg");
        assert_eq!(safe_name("CON.jpg"), "_CON.jpg");
        assert_eq!(safe_name("a:b?.jpg "), "a_b_.jpg");
        assert!(!safe_name("..").contains('/'));
    }
    #[test]
    fn simultaneous_export_is_refused() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "a.jpg", b"a");
        let history = history_directory(dst.path()).unwrap();
        fs::create_dir_all(&history).unwrap();
        fs::write(history.join(".stillport-export.lock"), b"other process").unwrap();
        assert_eq!(run(vec![m], dst.path()).outcomes[0].status, Status::Failed);
        assert!(history.join(".stillport-export.lock").exists());
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
    }
    #[test]
    fn damaged_receipt_cannot_trigger_false_already_copied() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "a.jpg", b"a");
        let history = history_directory(dst.path()).unwrap();
        fs::create_dir_all(&history).unwrap();
        fs::write(history.join(".stillport-receipts.jsonl"), b"bad json\n").unwrap();
        assert_eq!(run(vec![m], dst.path()).outcomes[0].status, Status::Failed);
    }
    #[test]
    fn oversized_stream_is_not_finalized() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = item(src.path(), "large.mov", b"SAMPLE synthetic video bytes");
        m.size = Some(1);
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Failed);
        assert!(r.outcomes[0].reason.contains("Size mismatch"));
        assert!(!dst.path().join("large.mov").exists());
        assert!(!dst.path().join(".stillport-receipts.jsonl").exists());
    }
    #[test]
    fn read_error_after_partial_data_never_commits_even_with_unknown_size() {
        struct Broken(bool);
        impl Read for Broken {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                if self.0 {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionReset,
                        "SAMPLE simulated disconnect",
                    ));
                }
                self.0 = true;
                b[0] = 42;
                Ok(1)
            }
        }
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = item(src.path(), "interrupted.mov", b"SAMPLE");
        m.size = None;
        let mut receipts = Vec::new();
        let mut actual = PathBuf::new();
        let r = copy_one(
            &m,
            dst.path(),
            &history_directory(dst.path()).unwrap(),
            Mode::Selected,
            &mut receipts,
            &AtomicBool::new(false),
            1,
            &mut actual,
            || Ok((Box::new(Broken(false)), None)),
            |_| {},
        );
        assert!(r.is_err());
        assert!(receipts.is_empty());
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
    }
    #[test]
    fn current_usb_size_handles_both_smaller_and_larger_renditions() {
        for listing in [5, 5000] {
            let src = tempfile::tempdir().unwrap();
            let dst = tempfile::tempdir().unwrap();
            let bytes = b"SAMPLE complete transferred photo";
            let mut m = item(src.path(), "rendition.jpg", bytes);
            let path = src.path().join("rendition.jpg");
            m.size = Some(listing);
            m.source = crate::model::Source::Wpd {
                device: "fixture".into(),
                object: "one".into(),
                persistent: Some("id".into()),
            };
            let mut receipts = Vec::new();
            let mut actual = PathBuf::new();
            let result = copy_one(
                &m,
                dst.path(),
                &history_directory(dst.path()).unwrap(),
                Mode::Selected,
                &mut receipts,
                &AtomicBool::new(false),
                1,
                &mut actual,
                || Ok((Box::new(File::open(&path)?), Some(bytes.len() as u64))),
                |_| {},
            )
            .unwrap();
            assert_eq!(result.0, Status::Copied);
            assert_eq!(fs::read(&result.1).unwrap(), bytes);
            assert_eq!(
                hash_file(&result.1, &AtomicBool::new(false)).unwrap(),
                (bytes.len() as u64, result.3)
            );
            assert!(result.4.contains("library size was outdated"));
        }
    }
    #[test]
    fn premature_zero_byte_device_read_leaves_no_file_or_receipt() {
        struct Stalled;
        impl Read for Stalled {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                crate::stream::complete(0, Some(100), false, 0)?;
                Ok(0)
            }
        }
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "original.jpg", b"preserved source");
        let mut receipts = Vec::new();
        let mut actual = PathBuf::new();
        let result = copy_one(
            &m,
            dst.path(),
            &history_directory(dst.path()).unwrap(),
            Mode::Selected,
            &mut receipts,
            &AtomicBool::new(false),
            1,
            &mut actual,
            || Ok((Box::new(Stalled), Some(100))),
            |_| {},
        );
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("before the file was complete"));
        assert!(receipts.is_empty());
        assert_eq!(fs::read_dir(dst.path()).unwrap().count(), 0);
        assert_eq!(
            fs::read(src.path().join("original.jpg")).unwrap(),
            b"preserved source"
        );
    }
    #[test]
    fn unknown_size_duplicate_keeps_warning_and_sample_label() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let mut m = item(src.path(), "sample.jpg", b"SAMPLE bytes");
        m.size = None;
        run(vec![m.clone()], dst.path());
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::AlreadyCopied);
        assert!(r.outcomes[0].sample);
        assert!(r.outcomes[0].reason.contains("Expected size unknown"));
    }
    #[test]
    fn zero_expected_size_is_not_unknown() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let m = item(src.path(), "empty.jpg", b"");
        let r = run(vec![m], dst.path());
        assert_eq!(r.outcomes[0].status, Status::Copied);
        assert_eq!(r.outcomes[0].expected_size, Some(0));
        assert_eq!(r.outcomes[0].completeness, "Reported size matched");
    }
    #[test]
    fn live_progress_identifies_same_named_files_and_reports_each_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        let dest = dir.path().join("out");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::create_dir(&dest).unwrap();
        let mut items = vec![
            item(&a, "same.mov", b"first original"),
            item(&b, "same.mov", b"second original"),
        ];
        for media in &mut items {
            if let crate::model::Source::Local(path) = &media.source {
                media.key = format!("local:{}", path.display());
            }
        }
        let mut events = Vec::new();
        let run = export(
            items.clone(),
            dest.clone(),
            Mode::Selected,
            Arc::new(AtomicBool::new(false)),
            |p| events.push(p),
        );
        assert!(run.outcomes.iter().all(|o| o.status == Status::Copied));
        let completed: Vec<_> = events.iter().filter_map(|p| p.outcome.as_ref()).collect();
        assert_eq!(completed.len(), 2);
        for (index, outcome) in completed.iter().enumerate() {
            assert_eq!(outcome.key, items[index].key);
            assert_eq!(
                std::fs::read(&outcome.destination).unwrap(),
                std::fs::read(match &items[index].source {
                    crate::model::Source::Local(p) => p,
                    _ => unreachable!(),
                })
                .unwrap()
            );
            assert!(events
                .iter()
                .any(|p| p.key == outcome.key && p.outcome.is_none() && p.bytes == outcome.bytes));
        }
        assert_ne!(completed[0].destination, completed[1].destination);
        assert_eq!(events.last().unwrap().completed, 2);
    }
}

/// Store a combined report beside private receipts, never among exported media.
pub fn save_report(dest: &Path, outcomes: &[Outcome]) -> io::Result<PathBuf> {
    let history = history_directory(dest)?;
    fs::create_dir_all(&history)?;
    let path = history.join(format!(".stillport-options-report-{}.json", stamp()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    serde_json::to_writer_pretty(&mut file, outcomes)?;
    file.sync_all()?;
    Ok(path)
}
