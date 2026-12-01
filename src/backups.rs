//! Local backup discovery and identity review. Never opens a device for writing.
use std::path::{Path, PathBuf};
#[derive(Clone, Debug)]
pub struct Backup {
    pub path: PathBuf,
    pub device: String,
    pub identity: Option<String>,
    pub date: Option<String>,
    pub problem: Option<String>,
}
fn value(s: &str, key: &str, tag: &str) -> Option<String> {
    let tail = s.split_once(&format!("<key>{key}</key>"))?.1.trim_start();
    let text = tail
        .strip_prefix(&format!("<{tag}>"))?
        .split_once(&format!("</{tag}>"))?
        .0;
    Some(
        text.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'"),
    )
}
fn metadata(path: &Path) -> Option<std::collections::BTreeMap<String, String>> {
    if std::fs::metadata(path).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(b"bplist00") {
        return binary_plist(&bytes);
    }
    let xml = std::str::from_utf8(&bytes).ok()?;
    if !xml.contains("<plist") {
        return None;
    }
    let mut out = std::collections::BTreeMap::new();
    for key in [
        "Unique Identifier",
        "Target Identifier",
        "Device Name",
        "SnapshotState",
    ] {
        if let Some(v) = value(xml, key, "string") {
            out.insert(key.into(), v);
        }
    }
    if let Some(v) = value(xml, "Last Backup Date", "date") {
        out.insert("Last Backup Date".into(), v);
    }
    if let Some((_, tail)) = xml.split_once("<key>IsEncrypted</key>") {
        let tail = tail.trim_start();
        if tail.starts_with("<true/>") || tail.starts_with("<true />") {
            out.insert("IsEncrypted".into(), "true".into());
        } else if tail.starts_with("<false/>") || tail.starts_with("<false />") {
            out.insert("IsEncrypted".into(), "false".into());
        }
    }
    Some(out)
}
fn integer(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    bytes
        .iter()
        .try_fold(0usize, |v, b| v.checked_mul(256)?.checked_add(*b as usize))
}
/// Bounded parser for the scalar fields of an Apple binary-plist root dictionary.
/// Unknown nested values are ignored, and malformed lengths/offsets are rejected.
fn binary_plist(bytes: &[u8]) -> Option<std::collections::BTreeMap<String, String>> {
    let trailer = bytes.get(bytes.len().checked_sub(32)?..)?;
    let (offset_width, ref_width) = (trailer[6] as usize, trailer[7] as usize);
    if !(1..=8).contains(&offset_width) || !(1..=8).contains(&ref_width) {
        return None;
    }
    let count = integer(&trailer[8..16])?;
    let root = integer(&trailer[16..24])?;
    let offsets = integer(&trailer[24..32])?;
    if count > 100_000 || root >= count {
        return None;
    }
    let offset = |id: usize| -> Option<usize> {
        if id >= count {
            return None;
        }
        let start = offsets.checked_add(id.checked_mul(offset_width)?)?;
        let at = integer(bytes.get(start..start.checked_add(offset_width)?)?)?;
        if at < 8 || at >= offsets {
            return None;
        }
        Some(at)
    };
    let header = |at: usize| -> Option<(u8, usize, usize)> {
        let tag = *bytes.get(at)?;
        let mut len = (tag & 15) as usize;
        let mut start = at + 1;
        if len == 15 {
            let n = *bytes.get(start)?;
            if n >> 4 != 1 || n & 15 > 3 {
                return None;
            }
            let width = 1usize << (n & 15);
            len = integer(bytes.get(start + 1..start + 1 + width)?)?;
            start += width + 1;
        }
        Some((tag >> 4, len, start))
    };
    let scalar = |id: usize| -> Option<String> {
        let at = offset(id)?;
        match *bytes.get(at)? {
            8 => Some("false".into()),
            9 => Some("true".into()),
            0x33 => {
                let raw: [u8; 8] = bytes.get(at + 1..at + 9)?.try_into().ok()?;
                let seconds = f64::from_be_bytes(raw) + 978307200.;
                if !seconds.is_finite() || !(0.0..253402300799.0).contains(&seconds) {
                    return None;
                }
                Some(
                    crate::model::date_label(seconds as u64)
                        .replace(" UTC", "Z")
                        .replace(' ', "T"),
                )
            }
            _ => {
                let (kind, len, start) = header(at)?;
                if len > 4 * 1024 * 1024 {
                    return None;
                }
                match kind {
                    5 | 7 => Some(
                        std::str::from_utf8(bytes.get(start..start.checked_add(len)?)?)
                            .ok()?
                            .into(),
                    ),
                    6 => {
                        let end = start.checked_add(len.checked_mul(2)?)?;
                        let units: Vec<_> = bytes
                            .get(start..end)?
                            .chunks_exact(2)
                            .map(|b| u16::from_be_bytes([b[0], b[1]]))
                            .collect();
                        String::from_utf16(&units).ok()
                    }
                    _ => None,
                }
            }
        }
    };
    let (kind, len, start) = header(offset(root)?)?;
    if kind != 13 || len > 100_000 {
        return None;
    }
    let total = len.checked_mul(ref_width)?.checked_mul(2)?;
    let refs = bytes.get(start..start.checked_add(total)?)?;
    let mut result = std::collections::BTreeMap::new();
    for i in 0..len {
        let key = integer(refs.get(i * ref_width..(i + 1) * ref_width)?)?;
        let v = len + i;
        let val = integer(refs.get(v * ref_width..(v + 1) * ref_width)?)?;
        if let (Some(key), Some(value)) = (scalar(key), scalar(val)) {
            result.insert(key, value);
        }
    }
    Some(result)
}
pub fn date(path: &Path) -> Option<String> {
    metadata(&path.join("Info.plist"))?
        .get("Last Backup Date")
        .cloned()
}
pub fn inspect(path: &Path) -> Backup {
    let info = metadata(&path.join("Info.plist"));
    let manifest = metadata(&path.join("Manifest.plist"));
    let status = metadata(&path.join("Status.plist"));
    let identity = info
        .as_ref()
        .and_then(|s| {
            s.get("Unique Identifier")
                .or_else(|| s.get("Target Identifier"))
        })
        .cloned();
    let date = info
        .as_ref()
        .and_then(|s| s.get("Last Backup Date"))
        .cloned();
    let device = info
        .as_ref()
        .and_then(|s| s.get("Device Name"))
        .cloned()
        .unwrap_or_else(|| "Unknown device".into());
    let encryption = manifest
        .as_ref()
        .and_then(|s| s.get("IsEncrypted"))
        .and_then(|v| match v.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        });
    let complete = status.as_ref().and_then(|s| s.get("SnapshotState"));
    let problem = if encryption == Some(true) {
        Some("This backup is encrypted. Choose a completed unencrypted backup.".into())
    } else if encryption.is_none() || info.is_none() || date.is_none() {
        Some("Backup metadata is unreadable or uses an unsupported format. Device, date and encryption could not be verified.".into())
    } else if complete.map(String::as_str) != Some("finished")
        || !path.join("Manifest.db").is_file()
    {
        Some("This backup is incomplete. Finish a backup in Apple Devices before loading.".into())
    } else {
        None
    };
    Backup {
        path: path.into(),
        device,
        identity,
        date,
        problem,
    }
}
impl Backup {
    pub fn compatible(&self, device_id: &str) -> bool {
        self.problem.is_none()
            && self.identity.as_deref().is_some_and(|id| {
                // WPD identifiers often contain the UDID; require the full identifier.
                let id = id.to_ascii_lowercase();
                id.len() >= 16 && device_id.to_ascii_lowercase().contains(&id)
            })
    }
}
pub fn discover() -> Vec<Backup> {
    let mut roots = Vec::new();
    if let Some(p) = std::env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(p).join("Apple/MobileSync/Backup"));
    }
    if let Some(p) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(p).join("Apple Computer/MobileSync/Backup"));
    }
    let mut found = Vec::new();
    for root in roots {
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten().take(256) {
                if entry
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                {
                    found.push(inspect(&entry.path()));
                }
            }
        }
    }
    found.sort_by(|a, b| b.date.cmp(&a.date));
    found
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_binary_plist_strings_and_boolean_without_guessing() {
        let bytes: &[u8] = &[
            98, 112, 108, 105, 115, 116, 48, 48, 210, 1, 2, 3, 4, 91, 68, 101, 118, 105, 99, 101,
            32, 78, 97, 109, 101, 91, 73, 115, 69, 110, 99, 114, 121, 112, 116, 101, 100, 86, 105,
            80, 104, 111, 110, 101, 8, 8, 13, 25, 37, 44, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0,
            0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 45,
        ];
        let values = binary_plist(bytes).unwrap();
        assert_eq!(
            values.get("Device Name").map(String::as_str),
            Some("iPhone")
        );
        assert_eq!(values.get("IsEncrypted").map(String::as_str), Some("false"));
        assert!(binary_plist(b"bplist00").is_none());
        assert!(binary_plist(&bytes[..bytes.len() - 1]).is_none());
    }
    #[test]
    fn identity_requires_full_match_and_encryption_disables_loading() {
        let mut b = Backup {
            path: "backup".into(),
            device: "Phone".into(),
            identity: Some("00008030-001234567890".into()),
            date: Some("2026-11-30".into()),
            problem: None,
        };
        assert!(b.compatible("USB#00008030-001234567890#device"));
        assert!(!b.compatible("USB#00008030-009999999999#device"));
        b.problem = Some("Encrypted".into());
        assert!(!b.compatible("00008030-001234567890"));
    }
    #[test]
    fn incomplete_and_unknown_metadata_are_not_compatible() {
        let root = tempfile::tempdir().unwrap();
        let b = inspect(root.path());
        assert!(b.problem.is_some());
        assert!(!b.compatible("any"));
    }
}
