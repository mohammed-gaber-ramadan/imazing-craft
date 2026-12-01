use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};
#[derive(Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub manufacturer: String,
}
#[derive(Clone, Debug)]
pub enum Source {
    Local(PathBuf),
    Wpd {
        device: String,
        object: String,
        persistent: Option<String>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Photo,
    Video,
    Sidecar,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Photo => "Photo",
            Self::Video => "Video",
            Self::Sidecar => "Sidecar",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Media {
    pub key: String,
    pub source: Source,
    pub name: String,
    pub folder: String,
    pub size: Option<u64>,
    pub kind: Kind,
    pub sample: bool,
    pub albums: Vec<String>,
    pub modified: Option<u64>,
    /// Capture/authored timestamp only; never a filesystem modification date.
    pub captured: Option<u64>,
    /// Windows device creation timestamp, kept separate from capture and modification.
    pub device_created: Option<u64>,
}
impl Media {
    /// The best date for ordering by time: the capture date when the connection exposes
    /// it, otherwise the date the file was created on the device. Apple's Windows driver
    /// gives no capture date but a reliable creation date for every item (checked on an
    /// iPhone, 1 Dec 2026: 543 of 543 items), so "newest" matches the phone's own order.
    pub fn sort_date(&self) -> Option<u64> {
        self.captured.or(self.device_created)
    }
}
pub fn kind(name: &str) -> Option<Kind> {
    let ext = name.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "dng" | "tif" | "tiff" | "gif" | "bmp" => {
            Kind::Photo
        }
        "mov" | "mp4" | "m4v" | "avi" => Kind::Video,
        "aae" | "xmp" => Kind::Sidecar,
        _ => return None,
    })
}
fn stem(name: &str) -> String {
    name.rsplit_once('.')
        .map_or(name, |(s, _)| s)
        .to_ascii_lowercase()
}
/// Same-stem preservation candidates; not proof of Live Photo membership.
pub fn include_companions(items: &[Media], selected: &HashSet<String>) -> Vec<Media> {
    let stems: HashSet<_> = items
        .iter()
        .filter(|m| selected.contains(&m.key))
        .map(|m| (m.folder.clone(), stem(&m.name)))
        .collect();
    items
        .iter()
        .filter(|m| stems.contains(&(m.folder.clone(), stem(&m.name))))
        .cloned()
        .collect()
}
pub fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.0} KB", n as f64 / 1e3)
    } else {
        format!("{n} B")
    }
}
/// UTC capture timestamp for display; file timestamps are shown separately.
pub fn date_label(unix: u64) -> String {
    let days = (unix / 86400) as i64 + 719468;
    let era = days.div_euclid(146097);
    let doe = days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    let seconds = unix % 86400;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn item(name: &str, folder: &str) -> Media {
        Media {
            key: format!("{folder}/{name}"),
            source: Source::Local(name.into()),
            name: name.into(),
            folder: folder.into(),
            size: Some(1),
            kind: kind(name).unwrap(),
            sample: true,
            albums: Vec::new(),
            modified: None,
            captured: None,
            device_created: None,
        }
    }
    #[test]
    fn companions_do_not_cross_folders() {
        let items = vec![
            item("IMG_1.HEIC", "a"),
            item("IMG_1.MOV", "a"),
            item("IMG_1.AAE", "a"),
            item("IMG_1.MOV", "b"),
        ];
        assert_eq!(
            include_companions(&items, &HashSet::from([items[0].key.clone()])).len(),
            3
        );
    }
    #[test]
    fn classifies_originals() {
        assert_eq!(kind("IMG.HEIC"), Some(Kind::Photo));
        assert_eq!(kind("live.MOV"), Some(Kind::Video));
        assert_eq!(kind("note.exe"), None);
    }
}
