//! Local SQLite storage for drafts, checkpoints, snippets, folders and templates.
//!
//! The schema and the `recovery/` folder layout match the earlier C++ release,
//! so an existing profile opens unchanged. Unsaved draft text is also written to
//! `recovery/<id>.md` so it survives a damaged database.

use crate::fileio;
use rusqlite::{Connection, OptionalExtension, params};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default)]
pub struct DraftRecord {
    pub id: String,
    pub path: Option<PathBuf>,
    pub title: String,
    pub content: String,
    pub saved_hash: Vec<u8>,
    pub bom: bool,
    pub modified: bool,
    pub starred: bool,
    pub open: bool,
    pub folder_id: Option<String>,
    /// UTF-8 byte offset of the caret.
    pub caret: usize,
    pub first_line: usize,
    pub tab_order: usize,
    pub updated_at: i64,
}

#[derive(Clone, Debug)]
pub struct CheckpointRecord {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct SnippetRecord {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct FolderRecord {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default)]
pub struct TemplateRecord {
    pub id: String,
    pub title: String,
    pub folder_id: Option<String>,
    pub content: String,
    pub updated_at: i64,
}

pub struct Store {
    db: Connection,
    directory: PathBuf,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn text_of(bytes: Option<Vec<u8>>) -> String {
    bytes.and_then(fileio::decode_text).unwrap_or_default()
}

#[cfg(unix)]
fn owner_only(path: &Path, dir: bool) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(if dir { 0o700 } else { 0o600 }));
}
#[cfg(not(unix))]
fn owner_only(_: &Path, _: bool) {}

type Result<T> = std::result::Result<T, String>;

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

const DRAFT_COLUMNS: &str =
    "id,path,title,saved_hash,bom,modified,starred,is_open,caret,first_line,tab_order,updated_at,folder_id";

fn draft_from_row(row: &rusqlite::Row) -> rusqlite::Result<DraftRecord> {
    Ok(DraftRecord {
        id: row.get(0)?,
        path: row.get::<_, Option<String>>(1)?.filter(|p| !p.is_empty()).map(PathBuf::from),
        title: row.get(2)?,
        content: String::new(),
        saved_hash: row.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default(),
        bom: row.get::<_, i64>(4)? != 0,
        modified: row.get::<_, i64>(5)? != 0,
        starred: row.get::<_, i64>(6)? != 0,
        open: row.get::<_, i64>(7)? != 0,
        caret: row.get::<_, i64>(8)?.max(0) as usize,
        first_line: row.get::<_, i64>(9)?.max(0) as usize,
        tab_order: row.get::<_, i64>(10)?.max(0) as usize,
        updated_at: row.get(11)?,
        folder_id: row.get::<_, Option<String>>(12)?.filter(|f| !f.is_empty()),
    })
}

impl Store {
    pub fn open(directory: &Path) -> Result<Store> {
        fs::create_dir_all(directory).map_err(|_| "Could not create the local data directory.".to_string())?;
        owner_only(directory, true);
        let db_path = directory.join("promptpad.sqlite");
        let db = Connection::open(&db_path).map_err(err)?;
        owner_only(&db_path, false);
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;").map_err(err)?;
        let check: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(err)?;
        if check != "ok" {
            return Err(format!(
                "The local database is damaged. Raw draft backups remain in {}/recovery.",
                directory.display()
            ));
        }
        let mut version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(err)?;
        if version > 2 {
            return Err("This data folder was created by a newer PromptPad version.".into());
        }
        if version == 0 {
            db.execute_batch(
                "BEGIN;
                 CREATE TABLE drafts (id TEXT PRIMARY KEY, path TEXT, title TEXT NOT NULL, content BLOB, saved_hash BLOB, bom INTEGER NOT NULL DEFAULT 0, modified INTEGER NOT NULL DEFAULT 0, starred INTEGER NOT NULL DEFAULT 0, is_open INTEGER NOT NULL DEFAULT 0, caret INTEGER NOT NULL DEFAULT 0, first_line INTEGER NOT NULL DEFAULT 0, tab_order INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
                 CREATE INDEX drafts_updated ON drafts(updated_at DESC);
                 CREATE TABLE checkpoints (id INTEGER PRIMARY KEY AUTOINCREMENT, draft_id TEXT NOT NULL, name TEXT NOT NULL, created_at INTEGER NOT NULL, content BLOB NOT NULL, FOREIGN KEY(draft_id) REFERENCES drafts(id) ON DELETE CASCADE);
                 CREATE INDEX checkpoints_draft ON checkpoints(draft_id, created_at DESC);
                 CREATE TABLE snippets (id TEXT PRIMARY KEY, title TEXT NOT NULL, path TEXT NOT NULL);
                 PRAGMA user_version=1;
                 COMMIT;",
            )
            .map_err(err)?;
            version = 1;
        }
        if version == 1 {
            db.execute_batch(
                "BEGIN;
                 CREATE TABLE folders (id TEXT PRIMARY KEY, title TEXT NOT NULL UNIQUE COLLATE NOCASE);
                 ALTER TABLE drafts ADD COLUMN folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL;
                 CREATE INDEX drafts_folder ON drafts(folder_id);
                 CREATE TABLE templates (id TEXT PRIMARY KEY, title TEXT NOT NULL, folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL, content BLOB NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE INDEX templates_updated ON templates(updated_at DESC);
                 PRAGMA user_version=2;
                 COMMIT;",
            )
            .map_err(err)?;
        }
        Ok(Store { db, directory: directory.to_path_buf() })
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    fn recovery_path(&self, id: &str) -> PathBuf {
        self.directory.join("recovery").join(format!("{id}.md"))
    }

    /// Backs a draft up locally. This is recovery storage, never the user's file.
    pub fn save_draft(&self, draft: &DraftRecord) -> Result<()> {
        let recovery = self.recovery_path(&draft.id);
        if draft.modified || draft.path.is_none() {
            let folder = self.directory.join("recovery");
            fs::create_dir_all(&folder).map_err(|_| "Could not create recovery directory.".to_string())?;
            owner_only(&folder, true);
            fileio::write_private(&recovery, draft.content.as_bytes()).map_err(|e| e.to_string())?;
        }
        let content: Option<&[u8]> =
            if draft.modified || draft.path.is_none() { Some(draft.content.as_bytes()) } else { None };
        self.db
            .execute(
                "INSERT INTO drafts (id,path,title,content,saved_hash,bom,modified,starred,is_open,caret,first_line,tab_order,updated_at,folder_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
                 ON CONFLICT(id) DO UPDATE SET path=excluded.path,title=excluded.title,content=excluded.content,saved_hash=excluded.saved_hash,bom=excluded.bom,modified=excluded.modified,starred=excluded.starred,is_open=excluded.is_open,caret=excluded.caret,first_line=excluded.first_line,tab_order=excluded.tab_order,updated_at=excluded.updated_at,folder_id=excluded.folder_id",
                params![
                    draft.id,
                    draft.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    draft.title,
                    content,
                    draft.saved_hash,
                    draft.bom as i64,
                    draft.modified as i64,
                    draft.starred as i64,
                    draft.open as i64,
                    draft.caret as i64,
                    draft.first_line as i64,
                    draft.tab_order as i64,
                    now(),
                    draft.folder_id,
                ],
            )
            .map_err(err)?;
        if !draft.modified && draft.path.is_some() {
            let _ = fs::remove_file(recovery);
        }
        Ok(())
    }

    pub fn remove_draft(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM drafts WHERE id=?1", [id]).map_err(err)?;
        let _ = fs::remove_file(self.recovery_path(id));
        Ok(())
    }

    pub fn set_open(&self, id: &str, open: bool) -> Result<()> {
        self.db.execute("UPDATE drafts SET is_open=?1 WHERE id=?2", params![open as i64, id]).map_err(err)?;
        Ok(())
    }

    pub fn set_starred(&self, id: &str, starred: bool) -> Result<()> {
        self.db.execute("UPDATE drafts SET starred=?1 WHERE id=?2", params![starred as i64, id]).map_err(err)?;
        Ok(())
    }

    pub fn list_drafts(&self, only_open: bool, search: &str) -> Vec<DraftRecord> {
        let mut sql = format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE 1=1");
        if only_open {
            sql.push_str(" AND is_open=1");
        }
        if !search.is_empty() {
            sql.push_str(" AND (title LIKE ?1 OR CAST(content AS TEXT) LIKE ?1)");
        }
        sql.push_str(if only_open { " ORDER BY tab_order" } else { " ORDER BY updated_at DESC LIMIT 200" });
        let Ok(mut stmt) = self.db.prepare(&sql) else { return Vec::new() };
        let pattern = format!("%{search}%");
        let rows = if search.is_empty() {
            stmt.query_map([], draft_from_row)
        } else {
            stmt.query_map([pattern], draft_from_row)
        };
        rows.map(|r| r.filter_map(|d| d.ok()).collect()).unwrap_or_default()
    }

    pub fn load_draft(&self, id: &str) -> Option<DraftRecord> {
        let mut draft = self
            .db
            .query_row(&format!("SELECT {DRAFT_COLUMNS},content FROM drafts WHERE id=?1"), [id], |row| {
                let mut d = draft_from_row(row)?;
                d.content = text_of(row.get(13)?);
                Ok(d)
            })
            .optional()
            .ok()
            .flatten()?;
        if (draft.modified || draft.path.is_none())
            && let Some(text) = fs::read(self.recovery_path(id)).ok().and_then(fileio::decode_text)
        {
            draft.content = text;
        }
        Some(draft)
    }

    pub fn save_checkpoint(&mut self, draft_id: &str, name: &str, content: &str) -> Result<()> {
        let tx = self.db.transaction().map_err(err)?;
        tx.execute(
            "INSERT INTO checkpoints(draft_id,name,created_at,content) VALUES(?1,?2,?3,?4)",
            params![draft_id, name, now(), content.as_bytes()],
        )
        .map_err(err)?;
        tx.execute(
            "DELETE FROM checkpoints WHERE draft_id=?1 AND id NOT IN (SELECT id FROM checkpoints WHERE draft_id=?1 ORDER BY id DESC LIMIT 20)",
            [draft_id],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }

    pub fn checkpoints(&self, draft_id: &str) -> Vec<CheckpointRecord> {
        let Ok(mut stmt) =
            self.db.prepare("SELECT id,name,created_at FROM checkpoints WHERE draft_id=?1 ORDER BY id DESC")
        else {
            return Vec::new();
        };
        stmt.query_map([draft_id], |r| Ok(CheckpointRecord { id: r.get(0)?, name: r.get(1)?, created_at: r.get(2)? }))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    pub fn load_checkpoint(&self, id: i64) -> String {
        self.db
            .query_row("SELECT content FROM checkpoints WHERE id=?1", [id], |r| r.get::<_, Option<Vec<u8>>>(0))
            .map(text_of)
            .unwrap_or_default()
    }

    pub fn clear_history(&self) -> Result<()> {
        self.db.execute("DELETE FROM checkpoints", []).map_err(err)?;
        Ok(())
    }

    pub fn clear_closed_drafts(&self) -> Result<()> {
        let ids: Vec<String> = {
            let mut stmt = self.db.prepare("SELECT id FROM drafts WHERE is_open=0").map_err(err)?;
            let rows = stmt.query_map([], |r| r.get(0)).map_err(err)?;
            rows.filter_map(|r| r.ok()).collect()
        };
        self.db.execute("DELETE FROM drafts WHERE is_open=0", []).map_err(err)?;
        for id in ids {
            let _ = fs::remove_file(self.recovery_path(&id));
        }
        Ok(())
    }

    pub fn save_snippet(&self, snippet: &SnippetRecord) -> Result<()> {
        self.db
            .execute(
                "INSERT INTO snippets(id,title,path) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET title=excluded.title,path=excluded.path",
                params![snippet.id, snippet.title, snippet.path.to_string_lossy()],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn snippets(&self) -> Vec<SnippetRecord> {
        let Ok(mut stmt) = self.db.prepare("SELECT id,title,path FROM snippets ORDER BY title COLLATE NOCASE") else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok(SnippetRecord { id: r.get(0)?, title: r.get(1)?, path: PathBuf::from(r.get::<_, String>(2)?) })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn remove_snippet(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM snippets WHERE id=?1", [id]).map_err(err)?;
        Ok(())
    }

    pub fn save_folder(&self, folder: &FolderRecord) -> Result<()> {
        self.db
            .execute(
                "INSERT INTO folders(id,title) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET title=excluded.title",
                params![folder.id, folder.title],
            )
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                    "A folder with this name already exists.".to_string()
                }
                other => other.to_string(),
            })?;
        Ok(())
    }

    pub fn remove_folder(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM folders WHERE id=?1", [id]).map_err(err)?;
        Ok(())
    }

    pub fn folders(&self) -> Vec<FolderRecord> {
        let Ok(mut stmt) = self.db.prepare("SELECT id,title FROM folders ORDER BY title COLLATE NOCASE") else {
            return Vec::new();
        };
        stmt.query_map([], |r| Ok(FolderRecord { id: r.get(0)?, title: r.get(1)? }))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    pub fn set_draft_folder(&self, id: &str, folder_id: Option<&str>) -> Result<()> {
        self.db.execute("UPDATE drafts SET folder_id=?1 WHERE id=?2", params![folder_id, id]).map_err(err)?;
        Ok(())
    }

    pub fn save_template(&self, item: &TemplateRecord) -> Result<()> {
        self.db
            .execute(
                "INSERT INTO templates(id,title,folder_id,content,updated_at) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(id) DO UPDATE SET title=excluded.title,folder_id=excluded.folder_id,content=excluded.content,updated_at=excluded.updated_at",
                params![item.id, item.title, item.folder_id, item.content.as_bytes(), now()],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn remove_template(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM templates WHERE id=?1", [id]).map_err(err)?;
        Ok(())
    }

    pub fn set_template_folder(&self, id: &str, folder_id: Option<&str>) -> Result<()> {
        self.db.execute("UPDATE templates SET folder_id=?1 WHERE id=?2", params![folder_id, id]).map_err(err)?;
        Ok(())
    }

    pub fn templates(&self, search: &str) -> Vec<TemplateRecord> {
        let mut sql = "SELECT id,title,folder_id,updated_at FROM templates".to_string();
        if !search.is_empty() {
            sql.push_str(" WHERE title LIKE ?1 OR CAST(content AS TEXT) LIKE ?1");
        }
        sql.push_str(" ORDER BY updated_at DESC LIMIT 200");
        let Ok(mut stmt) = self.db.prepare(&sql) else { return Vec::new() };
        let map = |r: &rusqlite::Row| {
            Ok(TemplateRecord {
                id: r.get(0)?,
                title: r.get(1)?,
                folder_id: r.get::<_, Option<String>>(2)?.filter(|f| !f.is_empty()),
                content: String::new(),
                updated_at: r.get(3)?,
            })
        };
        let rows =
            if search.is_empty() { stmt.query_map([], map) } else { stmt.query_map([format!("%{search}%")], map) };
        rows.map(|r| r.filter_map(|t| t.ok()).collect()).unwrap_or_default()
    }

    pub fn load_template(&self, id: &str) -> Option<TemplateRecord> {
        self.db
            .query_row("SELECT id,title,folder_id,content,updated_at FROM templates WHERE id=?1", [id], |r| {
                Ok(TemplateRecord {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    folder_id: r.get::<_, Option<String>>(2)?.filter(|f| !f.is_empty()),
                    content: text_of(r.get(3)?),
                    updated_at: r.get(4)?,
                })
            })
            .optional()
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("promptpad-store-{}", uuid::Uuid::new_v4().simple()));
        (Store::open(&dir).unwrap(), dir)
    }

    #[test]
    fn draft_round_trip_and_recovery_file() {
        let (store, dir) = temp_store();
        let draft = DraftRecord {
            id: "d1".into(),
            title: "New prompt".into(),
            content: "# Synthetic prompt\n".into(),
            open: true,
            caret: 3,
            ..Default::default()
        };
        store.save_draft(&draft).unwrap();
        assert!(dir.join("recovery/d1.md").exists());
        let loaded = store.load_draft("d1").unwrap();
        assert_eq!(loaded.content, "# Synthetic prompt\n");
        assert_eq!(loaded.caret, 3);
        assert_eq!(store.list_drafts(true, "").len(), 1);
        assert_eq!(store.list_drafts(false, "Synthetic").len(), 1);
        store.set_open("d1", false).unwrap();
        store.clear_closed_drafts().unwrap();
        assert!(store.load_draft("d1").is_none());
        assert!(!dir.join("recovery/d1.md").exists());
        drop(store); // Windows can't delete the database while it's open.
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_file_wins_over_database_copy() {
        let (store, dir) = temp_store();
        let draft = DraftRecord {
            id: "d2".into(),
            title: "t".into(),
            content: "old".into(),
            modified: true,
            ..Default::default()
        };
        store.save_draft(&draft).unwrap();
        fs::write(dir.join("recovery/d2.md"), "newer").unwrap();
        assert_eq!(store.load_draft("d2").unwrap().content, "newer");
        drop(store); // Windows can't delete the database while it's open.
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn checkpoints_are_pruned_to_twenty() {
        let (mut store, dir) = temp_store();
        store.save_draft(&DraftRecord { id: "d3".into(), title: "t".into(), ..Default::default() }).unwrap();
        for i in 0..25 {
            store.save_checkpoint("d3", &format!("c{i}"), "text").unwrap();
        }
        let list = store.checkpoints("d3");
        assert_eq!(list.len(), 20);
        assert_eq!(list[0].name, "c24");
        assert_eq!(store.load_checkpoint(list[0].id), "text");
        drop(store); // Windows can't delete the database while it's open.
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folders_and_templates() {
        let (store, dir) = temp_store();
        store.save_folder(&FolderRecord { id: "f".into(), title: "Coding".into() }).unwrap();
        assert!(store.save_folder(&FolderRecord { id: "g".into(), title: "coding".into() }).is_err());
        store
            .save_template(&TemplateRecord {
                id: "t".into(),
                title: "Bug report".into(),
                folder_id: Some("f".into()),
                content: "x".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(store.templates("Bug").len(), 1);
        store.remove_folder("f").unwrap();
        assert_eq!(store.load_template("t").unwrap().folder_id, None);
        drop(store); // Windows can't delete the database while it's open.
        fs::remove_dir_all(dir).unwrap();
    }
}
