//! Read-only Apple Photos album catalog. Uses Windows' SQLite engine, no new runtime.
use crate::model::Media;
use std::path::{Path, PathBuf};
#[derive(Clone, Debug)]
pub struct Album {
    pub name: String,
    pub assets: Vec<(String, String)>,
}
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub albums: Vec<Album>,
    pub source: PathBuf,
    pub backup_date: Option<String>,
}
impl Catalog {
    pub fn apply(&self, items: &mut [Media]) -> usize {
        // Replace the selected snapshot; never merge USB or older memberships.
        for item in items.iter_mut() {
            item.albums.clear();
        }
        let mut matched = std::collections::HashSet::new();
        for album in &self.albums {
            for (name, directory) in &album.assets {
                let candidates: Vec<_> = items
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.name.eq_ignore_ascii_case(name))
                    .map(|(i, _)| i)
                    .collect();
                let exact: Vec<_> = candidates
                    .iter()
                    .copied()
                    .filter(|i| {
                        let folder = items[*i].folder.replace('\\', "/").to_lowercase();
                        let dir = directory.replace('\\', "/").to_lowercase();
                        !dir.is_empty()
                            && (folder == dir
                                || folder.ends_with(&format!("/{dir}"))
                                || dir.ends_with(&format!("/{folder}")))
                    })
                    .collect();
                let chosen = if exact.len() == 1 {
                    Some(exact[0])
                } else if candidates.len() == 1 && directory.is_empty() {
                    Some(candidates[0])
                } else {
                    None
                };
                if let Some(i) = chosen {
                    if !items[i].albums.contains(&album.name) {
                        items[i].albums.push(album.name.clone());
                    }
                    matched.insert(i);
                }
            }
        }
        matched.len()
    }
}
fn backup_date(path: &Path) -> Option<String> {
    crate::backups::date(path)
}
#[cfg(windows)]
mod sqlite {
    use std::{
        ffi::{c_char, c_int, c_void, CStr, CString},
        path::Path,
        ptr,
    };
    #[link(name = "winsqlite3")]
    unsafe extern "C" {
        fn sqlite3_open_v2(
            path: *const c_char,
            db: *mut *mut c_void,
            flags: c_int,
            vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
        fn sqlite3_prepare_v2(
            db: *mut c_void,
            sql: *const c_char,
            n: c_int,
            stmt: *mut *mut c_void,
            tail: *mut *const c_char,
        ) -> c_int;
        fn sqlite3_step(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_count(stmt: *mut c_void) -> c_int;
        fn sqlite3_column_text(stmt: *mut c_void, i: c_int) -> *const u8;
        fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
        fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
        fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    }
    pub struct Db(*mut c_void);
    impl Drop for Db {
        fn drop(&mut self) {
            unsafe {
                sqlite3_close(self.0);
            }
        }
    }
    struct Statement(*mut c_void);
    impl Drop for Statement {
        fn drop(&mut self) {
            unsafe {
                sqlite3_finalize(self.0);
            }
        }
    }
    impl Db {
        pub fn open(path: &Path) -> Result<Self, String> {
            let path =
                CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let mut db = ptr::null_mut();
            let status = unsafe { sqlite3_open_v2(path.as_ptr(), &mut db, 1, ptr::null()) }; // SQLITE_OPEN_READONLY
            if status != 0 {
                if !db.is_null() {
                    unsafe {
                        sqlite3_close(db);
                    }
                }
                return Err("Cannot read this database. Choose an unencrypted, completed Apple backup or Photos.sqlite catalog.".into());
            }
            unsafe {
                sqlite3_busy_timeout(db, 1500);
            }
            Ok(Self(db))
        }
        pub fn query(&self, sql: &str) -> Result<Vec<Vec<String>>, String> {
            let sql = CString::new(sql).map_err(|e| e.to_string())?;
            let mut statement = ptr::null_mut();
            if unsafe {
                sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut statement, ptr::null_mut())
            } != 0
            {
                return Err(unsafe { CStr::from_ptr(sqlite3_errmsg(self.0)) }
                    .to_string_lossy()
                    .into_owned());
            }
            let statement = Statement(statement);
            let mut rows = Vec::new();
            loop {
                match unsafe{sqlite3_step(statement.0)} {
                    100=>{ let mut row=Vec::new(); for i in 0..unsafe{sqlite3_column_count(statement.0)} {
                        let p=unsafe{sqlite3_column_text(statement.0,i)};
                        row.push(if p.is_null(){String::new()}else{unsafe{CStr::from_ptr(p.cast())}.to_string_lossy().into_owned()});
                    } rows.push(row); if rows.len()>500_000 {return Err("Album catalog exceeds the supported size.".into());} }
                    101=>return Ok(rows),
                    _=>return Err("Cannot read the album catalog. It may be encrypted, incomplete or currently changing.".into())
                }
            }
        }
        pub fn columns(&self, table: &str) -> Result<Vec<String>, String> {
            Ok(self
                .query(&format!("PRAGMA table_info({})", ident(table)))?
                .into_iter()
                .filter_map(|r| r.get(1).cloned())
                .collect())
        }
    }
    pub fn ident(s: &str) -> String {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
}
/// Snapshot databases and sidecars before opening SQLite. The source backup is
/// never opened by SQLite, so it cannot acquire a new journal or shared-memory file.
#[cfg(windows)]
struct Snapshot(PathBuf);
#[cfg(windows)]
impl Snapshot {
    fn new() -> Result<Self, String> {
        let p = std::env::temp_dir().join(format!(
            "stillport-albums-{}-{}",
            std::process::id(),
            crate::export::stamp()
        ));
        std::fs::create_dir(&p).map_err(|e| e.to_string())?;
        Ok(Self(p))
    }
    fn copy(&self, source: &Path, name: &str) -> Result<PathBuf, String> {
        let target = self.0.join(name);
        std::fs::copy(source, &target)
            .map_err(|e| format!("Cannot snapshot album catalog: {e}"))?;
        Ok(target)
    }
    fn database(&self, source: &Path, name: &str) -> Result<PathBuf, String> {
        let target = self.copy(source, name)?;
        for suffix in ["-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{suffix}", source.display()));
            if path.is_file() {
                self.copy(&path, &format!("{name}{suffix}"))?;
            }
        }
        Ok(target)
    }
}
#[cfg(windows)]
impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[cfg(windows)]
pub fn load(path: &Path) -> Result<Catalog, String> {
    use sqlite::{ident, Db};
    let snapshot = Snapshot::new()?;
    let database = if path.is_dir() && !path.join("Photos.sqlite").is_file() {
        let manifest_path = snapshot.database(&path.join("Manifest.db"), "Manifest.db")?;
        let manifest = Db::open(&manifest_path)?;
        let rows=manifest.query("SELECT fileID,relativePath FROM Files WHERE domain='CameraRollDomain' AND relativePath IN ('Media/PhotoData/Photos.sqlite','Media/PhotoData/Photos.sqlite-wal','Media/PhotoData/Photos.sqlite-shm')")?;
        let mut found = false;
        for row in rows {
            let id = &row[0];
            let relative = &row[1];
            if id.len() != 40 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("Invalid backup file identifier.".into());
            }
            let file = if path.join(&id[..2]).join(id).is_file() {
                path.join(&id[..2]).join(id)
            } else {
                path.join(id)
            };
            let name = if relative.ends_with("-wal") {
                "Photos.sqlite-wal"
            } else if relative.ends_with("-shm") {
                "Photos.sqlite-shm"
            } else {
                found = true;
                "Photos.sqlite"
            };
            snapshot.copy(&file, name)?;
        }
        if !found {
            return Err("This backup does not contain the Photos catalog. Choose this device's completed, unencrypted backup.".into());
        }
        snapshot.0.join("Photos.sqlite")
    } else {
        let source = if path.is_dir() {
            path.join("Photos.sqlite")
        } else {
            path.to_path_buf()
        };
        snapshot.database(&source, "Photos.sqlite")?
    };
    let db = Db::open(&database)?;
    let tables: Vec<String> = db
        .query("SELECT name FROM sqlite_master WHERE type='table'")?
        .into_iter()
        .map(|r| r[0].clone())
        .collect();
    let asset = tables
        .iter()
        .find(|t| t.as_str() == "ZASSET")
        .or_else(|| tables.iter().find(|t| t.as_str() == "ZGENERICASSET"))
        .ok_or("Unsupported Photos catalog: no asset table.")?;
    let album = "ZGENERICALBUM";
    let ac = db.columns(album)?;
    let mc = db.columns(asset)?;
    if !ac.iter().any(|c| c == "ZTITLE") || !mc.iter().any(|c| c == "ZFILENAME") {
        return Err(
            "This Photos catalog version is not supported. No album membership was guessed.".into(),
        );
    }
    let mut result = Catalog {
        source: path.to_path_buf(),
        backup_date: backup_date(path),
        ..Default::default()
    };
    let album_filter = if ac.iter().any(|c| c == "ZKIND") {
        " AND ZKIND=2"
    } else {
        ""
    };
    let album_live = if ac.iter().any(|c| c == "ZTRASHEDSTATE") {
        " AND COALESCE(ZTRASHEDSTATE,0)=0"
    } else {
        ""
    };
    for r in db.query(&format!("SELECT Z_PK,ZTITLE FROM ZGENERICALBUM WHERE ZTITLE IS NOT NULL AND ZTITLE <> ''{album_filter}{album_live}"))? {
        result.albums.push(Album {
            name: r[1].clone(),
            assets: Vec::new(),
        });
        let index = result.albums.len() - 1;
        let pk = r[0]
            .parse::<i64>()
            .map_err(|_| "Invalid album identifier")?;
        for table in &tables {
            if !table.starts_with("Z_") {
                continue;
            }
            let cols = db.columns(table)?;
            let a = cols
                .iter()
                .find(|c| c.ends_with("ALBUMS") || c.ends_with("ALBUM"));
            let m = cols
                .iter()
                .find(|c| c.ends_with("ASSETS") || c.ends_with("ASSET"));
            if let (Some(a), Some(m)) = (a, m) {
                let directory = if mc.iter().any(|c| c == "ZDIRECTORY") {
                    "m.ZDIRECTORY"
                } else {
                    "''"
                };
                let live=if mc.iter().any(|c|c=="ZTRASHEDSTATE"){" AND COALESCE(m.ZTRASHEDSTATE,0)=0"}else{""};
                let sql=format!("SELECT m.ZFILENAME,{directory} FROM {} j JOIN {} m ON j.{}=m.Z_PK WHERE j.{}={pk}{live}",ident(table),ident(asset),ident(m),ident(a));
                for v in db.query(&sql)? {
                    result.albums[index]
                        .assets
                        .push((v[0].clone(), v[1].clone()));
                }
            }
        }
    }
    if result.albums.is_empty() {
        return Err("No named albums were found in this catalog.".into());
    }
    if result.albums.iter().all(|a| a.assets.is_empty()) {
        return Err("Album names were found, but this catalog's membership schema is not supported. No grouping was guessed.".into());
    }
    let mut used = std::collections::HashSet::new();
    for album in &mut result.albums {
        let base = album.name.clone();
        let mut n = 1;
        while !used.insert(album.name.clone()) {
            n += 1;
            album.name = format!("{base} ({n})");
        }
    }
    result
        .albums
        .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(result)
}
#[cfg(not(windows))]
pub fn load(_: &Path) -> Result<Catalog, String> {
    Err("Album catalog reading requires Windows.".into())
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn reads_backup_manifest_without_modifying_source() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/fixtures/backup"));
        let before = std::fs::read(root.join("Manifest.db")).unwrap();
        let photo = root
            .join("aa")
            .join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let bytes = std::fs::read(&photo).unwrap();
        let catalog = load(root).unwrap();
        assert_eq!(catalog.albums.len(), 2);
        assert_eq!(before, std::fs::read(root.join("Manifest.db")).unwrap());
        assert_eq!(bytes, std::fs::read(photo).unwrap());
        assert!(!root.join("Manifest.db-shm").exists());
        assert!(!root.join("Manifest.db-wal").exists());
    }
    #[test]
    fn backup_date_uses_metadata_and_never_filesystem_time() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(backup_date(root.path()), None);
        std::fs::write(root.path().join("Info.plist"), "<plist><dict><key>Last Backup Date</key><date>2026-11-29T10:20:30Z</date></dict></plist>").unwrap();
        assert_eq!(
            backup_date(root.path()).as_deref(),
            Some("2026-11-29T10:20:30Z")
        );
        std::fs::write(root.path().join("Info.plist"), b"bplist00").unwrap();
        assert_eq!(backup_date(root.path()), None);
    }
    #[test]
    fn replacing_catalog_drops_old_memberships_and_rejects_wrong_folder() {
        let catalog = load(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/fixtures/Photos.sqlite"
        )))
        .unwrap();
        let mut items = vec![crate::model::Media {
            key: "a".into(),
            source: crate::model::Source::Local("a".into()),
            name: "IMG_0001.JPG".into(),
            folder: "other".into(),
            size: Some(1),
            kind: crate::model::Kind::Photo,
            sample: false,
            albums: vec!["Old snapshot".into()],
            modified: None,
            captured: None,
            device_created: None,
        }];
        assert_eq!(catalog.apply(&mut items), 0);
        assert!(items[0].albums.is_empty());
        items[0].folder = "DCIM/100APPLE".into();
        assert_eq!(catalog.apply(&mut items), 1);
        assert_eq!(items[0].albums, vec!["Family", "Travel"]);
    }
    #[test]
    fn missing_catalog_is_rejected() {
        assert!(load(Path::new("Z:/missing/Photos.sqlite")).is_err());
    }
    #[test]
    fn reads_real_sqlite_album_memberships() {
        // Fixture generated with SQLite, not a mocked query result.
        let catalog = load(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/fixtures/Photos.sqlite"
        )))
        .unwrap();
        assert_eq!(catalog.albums.len(), 2);
        assert_eq!(catalog.albums[0].name, "Family");
        assert_eq!(catalog.albums[0].assets.len(), 2);
        let mut items = vec![crate::model::Media {
            key: "a".into(),
            source: crate::model::Source::Local("a".into()),
            name: "IMG_0001.JPG".into(),
            folder: "DCIM/100APPLE".into(),
            size: Some(1),
            kind: crate::model::Kind::Photo,
            sample: false,
            albums: vec![],
            modified: None,
            captured: None,
            device_created: None,
        }];
        assert_eq!(catalog.apply(&mut items), 1);
        assert_eq!(items[0].albums, vec!["Family", "Travel"]);
        items.push(items[0].clone());
        items[1].folder = "other".into();
        for m in &mut items {
            m.albums.clear();
        }
        assert_eq!(catalog.apply(&mut items), 1); // exact folder resolves duplicate name
        for m in &mut items {
            m.folder = "unknown".into();
            m.albums.clear();
        }
        assert_eq!(catalog.apply(&mut items), 0); // ambiguous names are never guessed
    }
}
