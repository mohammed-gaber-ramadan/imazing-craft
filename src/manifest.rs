//! Strict, read-only import of Album Details Generic lists.
use crate::model::{Kind, Media};
use std::collections::{HashMap, HashSet};
#[derive(Clone, Debug)]
pub struct Manifest {
    pub name: String,
    pub records: Vec<Record>,
}
#[derive(Clone, Debug)]
pub struct Record {
    pub base: String,
    pub date: String,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Match {
    Matched(String),
    MatchedByDeviceCreated(String),
    NotFound,
    Ambiguous,
}
#[derive(Clone, Debug)]
pub struct Review {
    pub manifest: Manifest,
    pub matches: Vec<Match>,
}
impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("Album list exceeds 8 MB.".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "Use a UTF-8 album list.")?;
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        if lines.next().map(str::trim) != Some("IMT-ALBUM-MANIFEST-V1") {
            return Err("Not an IMT-ALBUM-MANIFEST-V1 album list.".into());
        }
        let name = lines
            .next()
            .and_then(|s| s.trim().strip_prefix("Album|"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("Missing Album|name line.")?
            .to_owned();
        let mut records = Vec::new();
        for (i, line) in lines.enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let (base, date) = line
                .trim()
                .split_once('|')
                .ok_or_else(|| format!("Invalid album record on line {}.", i + 3))?;
            if base.trim().is_empty() || date.trim().is_empty() || date.contains('|') {
                return Err(format!("Invalid album record on line {}.", i + 3));
            }
            records.push(Record {
                base: base.trim().into(),
                date: date.trim().into(),
            });
            if records.len() > 100_000 {
                return Err("Too many album records.".into());
            }
        }
        Ok(Self { name, records })
    }
    pub fn review(&self, media: &[Media]) -> Review {
        let mut by_name = HashMap::<String, Vec<&Media>>::new();
        for item in media.iter().filter(|m| m.kind != Kind::Sidecar) {
            by_name.entry(basename(&item.name)).or_default().push(item);
        }
        // Repeated records describe multiplicity, never permission to reuse an object.
        let mut groups = HashMap::<(String, Option<u64>), Vec<usize>>::new();
        for (index, record) in self.records.iter().enumerate() {
            groups
                .entry((basename(&record.base), parse_date(&record.date)))
                .or_default()
                .push(index);
        }
        let mut matches = vec![Match::Ambiguous; self.records.len()];
        for ((base, date), records) in groups {
            let candidates = by_name.get(&base).map_or(&[][..], Vec::as_slice);
            // Count USB objects, not scan rows or filename occurrences.
            let identity = |m: &Media| match &m.source {
                crate::model::Source::Wpd { device, object, .. } => {
                    (device.clone(), object.clone())
                }
                crate::model::Source::Local(path) => {
                    (String::new(), path.to_string_lossy().into_owned())
                }
            };
            let mut seen = HashSet::new();
            let distinct: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|m| seen.insert(identity(m)))
                .collect();
            let conflicting_rows = candidates.iter().any(|m| {
                distinct.iter().any(|other| {
                    identity(m) == identity(other)
                        && (m.captured != other.captured
                            || m.device_created != other.device_created
                            || m.key != other.key)
                })
            });
            let exact: Vec<_> = distinct
                .iter()
                .copied()
                .filter(|m| date.zip(m.captured).is_some_and(|(a, b)| a == b))
                .collect();
            // Missing capture metadata could conceal another exact candidate.
            let capture_match = !conflicting_rows
                && exact.len() == records.len()
                && distinct.iter().all(|m| m.captured.is_some());
            // Preserve the conservative fallback: no conflicting or unknown dates,
            // and every candidate must belong to this complete repeated group.
            let fallback_match = !conflicting_rows
                && distinct.len() == records.len()
                && distinct.iter().all(|m| {
                    m.captured.is_none() && date.zip(m.device_created).is_some_and(|(a, b)| a == b)
                });
            if capture_match || fallback_match {
                let matched = if capture_match { &exact } else { &distinct };
                for (index, item) in records.iter().zip(matched) {
                    matches[*index] = if capture_match {
                        Match::Matched(item.key.clone())
                    } else {
                        Match::MatchedByDeviceCreated(item.key.clone())
                    };
                }
            } else if !conflicting_rows
                && (candidates.is_empty()
                    || (date.is_some()
                        && exact.is_empty()
                        && candidates.iter().all(|m| m.captured.is_some())))
            {
                for index in records {
                    matches[index] = Match::NotFound;
                }
            }
        }
        Review {
            manifest: self.clone(),
            matches,
        }
    }
}
impl Review {
    pub fn counts(&self) -> (usize, usize, usize) {
        self.matches.iter().fold((0, 0, 0), |mut n, m| {
            match m {
                Match::Matched(_) | Match::MatchedByDeviceCreated(_) => n.0 += 1,
                Match::NotFound => n.1 += 1,
                Match::Ambiguous => n.2 += 1,
            }
            n
        })
    }
    pub fn apply(&self, items: &mut [Media]) {
        let keys: HashSet<&str> = self
            .matches
            .iter()
            .filter_map(|result| match result {
                Match::Matched(key) | Match::MatchedByDeviceCreated(key) => Some(key.as_str()),
                _ => None,
            })
            .collect();
        for item in items
            .iter_mut()
            .filter(|item| keys.contains(item.key.as_str()))
        {
            if !item.albums.contains(&self.manifest.name) {
                item.albums.push(self.manifest.name.clone());
            }
        }
    }
}
pub fn basename(name: &str) -> String {
    let name = name.trim();
    let base = match name.rsplit_once('.') {
        Some((base, ext))
            if crate::model::kind(name).is_some() || ext.eq_ignore_ascii_case("txt") =>
        {
            base
        }
        _ => name,
    };
    base.to_lowercase()
}
/// ISO-8601 (optional seconds/fraction and zone), EXIF date, or ISO date at midnight.
/// A zone-less record is treated as UTC; the guide recommends an explicit zone.
pub fn parse_date(text: &str) -> Option<u64> {
    let s = text.trim();
    let b = s.as_bytes();
    if b.len() < 10 || !matches!(b[4], b'-' | b':') || b[7] != b[4] {
        return None;
    }
    let number = |start: usize, len: usize| -> Option<i64> {
        let part = s.get(start..start + len)?;
        if !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days[(month - 1) as usize]
    {
        return None;
    }
    let mut seconds = 0;
    if b.len() > 10 {
        if b.len() < 19 || !matches!(b[10], b'T' | b' ') || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let (h, m, sec) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
        if h > 23 || m > 59 || sec > 59 {
            return None;
        }
        seconds = h * 3600 + m * 60 + sec;
        let mut tail = &s[19..];
        if let Some(fraction) = tail.strip_prefix('.') {
            let end = fraction
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(fraction.len());
            if end == 0 {
                return None;
            }
            tail = &fraction[end..];
        }
        if tail != "Z" && !tail.is_empty() {
            let t = tail.as_bytes();
            if t.len() != 6
                || !matches!(t[0], b'+' | b'-')
                || t[3] != b':'
                || !t[1..3].iter().chain(t[4..6].iter()).all(u8::is_ascii_digit)
            {
                return None;
            }
            let h: i64 = tail[1..3].parse().ok()?;
            let m: i64 = tail[4..6].parse().ok()?;
            if h > 23 || m > 59 {
                return None;
            }
            seconds -= (h * 3600 + m * 60) * if t[0] == b'+' { 1 } else { -1 };
        }
    }
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let unix = (era * 146097 + doe - 719468) * 86400 + seconds;
    u64::try_from(unix).ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn media(key: &str, date: Option<u64>) -> Media {
        Media {
            key: key.into(),
            source: crate::model::Source::Local(key.into()),
            name: "IMG_1.JPG".into(),
            folder: "DCIM".into(),
            size: Some(1),
            kind: Kind::Photo,
            sample: true,
            albums: vec![],
            modified: None,
            captured: date,
            device_created: None,
        }
    }
    #[test]
    fn imports_utf8_and_preserves_duplicate_records_and_shared_membership() {
        let a = Manifest::parse("\u{feff}IMT-ALBUM-MANIFEST-V1\r\nAlbum|العائلة\r\nIMG_1.txt|2026-11-30T10:00:00Z\r\nIMG_1|2026-11-30T10:00:00Z".as_bytes()).unwrap();
        assert_eq!(a.name, "العائلة");
        assert_eq!(a.records.len(), 2);
        let date = parse_date("2026-11-30T10:00:00Z");
        let mut items = vec![media("a", date), media("b", date)];
        let review = a.review(&items);
        assert_eq!(review.counts(), (2, 0, 0));
        review.apply(&mut items);
        let mut b = a.clone();
        b.name = "Travel".into();
        b.review(&items).apply(&mut items);
        assert_eq!(items[0].albums, vec!["العائلة", "Travel"]);
    }
    #[test]
    fn ambiguous_and_missing_dates_never_assign() {
        let a = Manifest::parse(b"IMT-ALBUM-MANIFEST-V1\nAlbum|A\nIMG_1|2026-11-30T10:00:00Z\nMISSING|2026-11-30T10:00:00Z").unwrap();
        let date = parse_date("2026-11-30T10:00:00Z");
        assert_eq!(
            a.review(&[media("a", date), media("b", date)]).counts(),
            (0, 1, 1)
        );
        assert_eq!(a.review(&[media("a", None)]).counts(), (0, 1, 1));
        assert_eq!(
            a.review(&[media("a", parse_date("2026-11-29T10:00:00Z"))])
                .counts(),
            (0, 2, 0)
        );
    }
    #[test]
    fn exact_device_creation_is_a_labeled_fallback_for_unique_names_only() {
        let manifest =
            Manifest::parse(b"IMT-ALBUM-MANIFEST-V1\nAlbum|Test\nIMG_1|1970-01-01T00:00:10Z")
                .unwrap();
        let mut item = media("first", None);
        item.name = "IMG_1.JPG".into();
        item.device_created = Some(10);
        assert_eq!(
            manifest.review(&[item.clone()]).matches,
            [Match::MatchedByDeviceCreated("first".into())]
        );
        let mut second = item.clone();
        second.key = "second".into();
        second.device_created = Some(11);
        assert_eq!(
            manifest.review(&[item.clone(), second]).matches,
            [Match::Ambiguous]
        );
        item.captured = Some(11);
        assert_eq!(manifest.review(&[item]).matches, [Match::NotFound]);
    }

    fn repeated() -> Manifest {
        Manifest::parse(b"IMT-ALBUM-MANIFEST-V1\nAlbum|Repeated\nIMG_1|2026-09-26T18:45:42\nimg_1.JPG|2026-09-26T18:45:42Z").unwrap()
    }
    #[test]
    fn repeated_records_match_distinct_usb_objects_once() {
        let date = parse_date("2026-09-26T18:45:42");
        let mut items = vec![media("a", date), media("b", date)];
        for item in &mut items {
            item.source = crate::model::Source::Wpd {
                device: "phone".into(),
                object: item.key.clone(),
                persistent: Some(item.key.clone()),
            };
        }
        let review = repeated().review(&items);
        assert_eq!(review.counts(), (2, 0, 0));
        let keys: HashSet<_> = review
            .matches
            .iter()
            .filter_map(|m| {
                if let Match::Matched(k) = m {
                    Some(k)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(keys.len(), 2);
        review.apply(&mut items);
        assert!(items.iter().all(|m| m.albums == ["Repeated"]));
        // A repeated enumeration of one USB object must not inflate multiplicity.
        items[1].source = items[0].source.clone();
        items[1].key = items[0].key.clone();
        assert_eq!(repeated().review(&items).counts(), (0, 0, 2));
    }
    #[test]
    fn repeated_count_mismatches_and_unknown_metadata_stay_unresolved() {
        let date = parse_date("2026-09-26T18:45:42");
        for items in [
            vec![media("a", date)],
            vec![media("a", date), media("b", date), media("c", date)],
            vec![media("a", date), media("b", date), media("c", None)],
        ] {
            assert_eq!(repeated().review(&items).counts(), (0, 0, 2));
        }
        let mut items = vec![media("a", None), media("b", None)];
        for item in &mut items {
            item.device_created = date;
        }
        assert_eq!(repeated().review(&items).counts(), (2, 0, 0));
        assert!(repeated()
            .review(&items)
            .matches
            .iter()
            .all(|m| matches!(m, Match::MatchedByDeviceCreated(_))));
        items[1].device_created = Some(date.unwrap() + 1);
        assert_eq!(repeated().review(&items).counts(), (0, 0, 2));
        items[0].captured = Some(date.unwrap() + 1);
        assert_eq!(repeated().review(&items).counts(), (0, 0, 2));
    }
    #[test]
    fn dates_are_strict_and_normalize_offsets() {
        assert_eq!(parse_date("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_date("2026-11-30T12:00:00+02:00"),
            parse_date("2026-11-30T10:00:00Z")
        );
        assert_eq!(parse_date("2026-02-30T10:00:00Z"), None);
        assert_eq!(parse_date("30/11/26 10 AM"), None);
        assert!(Manifest::parse(b"other\nAlbum|a").is_err());
    }
}
