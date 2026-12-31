//! SQLite 저장소. 검색 색인(Doc)은 메모리에 두고 저장할 때마다 함께 갱신한다.

use crate::clock::Clock;
use crate::extract::{Account, Keyword};
use crate::search::Doc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl<E: std::error::Error> From<E> for Error {
    fn from(e: E) -> Self {
        Error(e.to_string())
    }
}

const BACKUPS_KEPT: usize = 14;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS memos (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    html       TEXT NOT NULL DEFAULT '',
    text       TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,              -- 처음 작성한 시각 (바뀌지 않음)
    memo_date  TEXT NOT NULL,              -- 메모 날짜 (내용을 저장하면 현재 시각으로 바뀜)
    date_fixed INTEGER NOT NULL DEFAULT 0, -- 1이면 memo_date를 자동으로 바꾸지 않음
    updated_at TEXT NOT NULL,
    pinned     INTEGER NOT NULL DEFAULT 0,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_memos_date ON memos(memo_date);
CREATE TABLE IF NOT EXISTS stickies (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    content    TEXT NOT NULL DEFAULT '',
    color      TEXT NOT NULL DEFAULT 'yellow',
    x INTEGER, y INTEGER,
    w INTEGER NOT NULL DEFAULT 260,
    h INTEGER NOT NULL DEFAULT 220,
    on_top     INTEGER NOT NULL DEFAULT 0,
    is_open    INTEGER NOT NULL DEFAULT 1,
    memo_id    INTEGER REFERENCES memos(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// 목록 한 줄
#[derive(Serialize, Debug, Clone)]
pub struct MemoRow {
    pub id: i64,
    pub title: String,
    pub preview: String,
    pub created_at: String,
    pub memo_date: String,
    pub date_fixed: bool,
    pub updated_at: String,
    pub pinned: bool,
    pub deleted_at: Option<String>,
    pub keywords: Vec<Keyword>,
    pub account: Option<Account>,
    pub stickies: i64,
}

#[derive(Serialize)]
pub struct Memo {
    #[serde(flatten)]
    pub row: MemoRow,
    pub html: String,
    pub text: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct Sticky {
    pub id: i64,
    pub content: String,
    pub color: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub w: i32,
    pub h: i32,
    pub on_top: bool,
    pub is_open: bool,
    pub memo_id: Option<i64>,
    pub memo_title: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Deserialize, Default)]
pub struct StickyPatch {
    pub content: Option<String>,
    pub color: Option<String>,
    pub on_top: Option<bool>,
    pub is_open: Option<bool>,
}

pub struct Store {
    pub clock: Arc<Clock>,
    pub path: PathBuf,
    /// 이번 실행에서 DB를 새로 만들었는지 (기존 메모 가져오기 안내에 사용)
    pub is_new: bool,
    inner: Mutex<Inner>,
}

pub struct Inner {
    pub conn: Connection,
    pub docs: HashMap<i64, Doc>,
    pub sticky_docs: HashMap<i64, Doc>,
}

pub fn title_of(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(80).collect()
}

fn preview_of(text: &str) -> String {
    let rest = text.lines().map(str::trim).filter(|l| !l.is_empty()).skip(1);
    rest.collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

const ROW_COLS: &str = "m.id, substr(m.text,1,600), m.created_at, m.memo_date, m.date_fixed, m.updated_at,
    m.pinned, m.deleted_at, (SELECT count(*) FROM stickies s WHERE s.memo_id = m.id)";

fn read_row(r: &Row) -> rusqlite::Result<MemoRow> {
    let head: String = r.get(1)?;
    Ok(MemoRow {
        id: r.get(0)?,
        title: title_of(&head),
        preview: preview_of(&head),
        created_at: r.get(2)?,
        memo_date: r.get(3)?,
        date_fixed: r.get(4)?,
        updated_at: r.get(5)?,
        pinned: r.get(6)?,
        deleted_at: r.get(7)?,
        keywords: vec![],
        account: None,
        stickies: r.get(8)?,
    })
}

impl Inner {
    /// 목록에 보여 줄 키워드(중복 제거)와 대표 계좌를 채운다.
    fn decorate(&self, mut row: MemoRow) -> MemoRow {
        if let Some(d) = self.docs.get(&row.id) {
            for k in &d.info.keywords {
                if !row.keywords.iter().any(|x| x.label == k.label) {
                    row.keywords.push(k.clone());
                }
            }
            let acc = &d.info.accounts;
            row.account = acc.iter().find(|a| a.postal).or(acc.first()).cloned();
        }
        row
    }

    fn row(&self, id: i64) -> Result<MemoRow> {
        let row = self.conn.query_row(
            &format!("SELECT {ROW_COLS} FROM memos m WHERE m.id = ?1"),
            [id],
            read_row,
        )?;
        Ok(self.decorate(row))
    }

    fn reindex(&mut self, id: i64) -> Result<()> {
        let found = self
            .conn
            .query_row(
                "SELECT text, memo_date, created_at FROM memos WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| Ok(Doc::new(id, false, &r.get::<_, String>(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?)),
            )
            .optional()?;
        match found {
            Some(d) => self.docs.insert(id, d),
            None => self.docs.remove(&id),
        };
        Ok(())
    }

    fn reindex_sticky(&mut self, id: i64) -> Result<()> {
        let found = self
            .conn
            .query_row("SELECT content, updated_at, created_at FROM stickies WHERE id = ?1", [id], |r| {
                Ok(Doc::new(id, true, &r.get::<_, String>(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?))
            })
            .optional()?;
        match found {
            Some(d) => self.sticky_docs.insert(id, d),
            None => self.sticky_docs.remove(&id),
        };
        Ok(())
    }

    fn ids(&self, sql: &str) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare(sql)?;
        let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn reload(&mut self) -> Result<()> {
        self.docs.clear();
        self.sticky_docs.clear();
        for id in self.ids("SELECT id FROM memos WHERE deleted_at IS NULL")? {
            self.reindex(id)?;
        }
        for id in self.ids("SELECT id FROM stickies")? {
            self.reindex_sticky(id)?;
        }
        Ok(())
    }

    pub fn text(&self, id: i64, sticky: bool) -> String {
        let sql = if sticky { "SELECT content FROM stickies WHERE id=?1" } else { "SELECT text FROM memos WHERE id=?1" };
        self.conn.query_row(sql, [id], |r| r.get(0)).unwrap_or_default()
    }
}

impl Store {
    pub fn open(path: &Path, clock: Arc<Clock>) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let is_new = !path.exists();
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        conn.execute_batch(SCHEMA)?;
        let mut inner = Inner { conn, docs: HashMap::new(), sticky_docs: HashMap::new() };
        inner.reload()?;
        Ok(Store { clock, path: path.to_path_buf(), is_new, inner: Mutex::new(inner) })
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ── 메모 ──────────────────────────────────────────

    pub fn list(&self, trash: bool) -> Result<Vec<MemoRow>> {
        let g = self.lock();
        let sql = format!(
            "SELECT {ROW_COLS} FROM memos m WHERE m.deleted_at IS {} ORDER BY m.pinned DESC, m.memo_date DESC, m.id DESC",
            if trash { "NOT NULL" } else { "NULL" }
        );
        let mut st = g.conn.prepare(&sql)?;
        let rows = st.query_map([], read_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(|r| g.decorate(r)).collect())
    }

    pub fn get(&self, id: i64) -> Result<Memo> {
        let g = self.lock();
        let (html, text) = g.conn.query_row("SELECT html, text FROM memos WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        Ok(Memo { row: g.row(id)?, html, text })
    }

    /// 내용을 저장한다. 내용이 실제로 바뀌었을 때만 메모 날짜를 현재 시각으로 옮긴다.
    pub fn save(&self, id: Option<i64>, html: &str, text: &str) -> Result<MemoRow> {
        let now = self.clock.now_str();
        let mut g = self.lock();
        let id = match id {
            Some(id) => {
                let changed = g.conn.execute(
                    "UPDATE memos SET html=?2, text=?3, updated_at=?4,
                         memo_date = CASE WHEN date_fixed THEN memo_date ELSE ?4 END
                     WHERE id=?1 AND (html <> ?2 OR text <> ?3)",
                    params![id, html, text, now],
                )?;
                if changed == 0 {
                    return g.row(id);
                }
                id
            }
            None => {
                g.conn.execute(
                    "INSERT INTO memos (html, text, created_at, memo_date, updated_at) VALUES (?1,?2,?3,?3,?3)",
                    params![html, text, now],
                )?;
                g.conn.last_insert_rowid()
            }
        };
        g.reindex(id)?;
        g.row(id)
    }

    /// `date`가 있으면 그 날짜로 고정하고, 없으면 자동으로 되돌린다.
    pub fn set_date(&self, id: i64, date: Option<&str>) -> Result<MemoRow> {
        let mut g = self.lock();
        match date {
            Some(d) => {
                let day = chrono::NaiveDate::parse_from_str(d.get(..10).unwrap_or(d), "%Y-%m-%d")
                    .map_err(|_| Error(format!("날짜 형식이 올바르지 않습니다: {d}")))?;
                // 시각은 유지하고 날짜만 바꾼다.
                g.conn.execute(
                    "UPDATE memos SET memo_date = ?2 || substr(memo_date, 11), date_fixed = 1 WHERE id=?1",
                    params![id, day.to_string()],
                )?;
            }
            None => {
                g.conn.execute("UPDATE memos SET memo_date = updated_at, date_fixed = 0 WHERE id=?1", [id])?;
            }
        }
        g.reindex(id)?;
        g.row(id)
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<MemoRow> {
        let g = self.lock();
        g.conn.execute("UPDATE memos SET pinned=?2 WHERE id=?1", params![id, pinned])?;
        g.row(id)
    }

    pub fn trash(&self, id: i64, deleted: bool) -> Result<()> {
        let at = deleted.then(|| self.clock.now_str());
        let mut g = self.lock();
        g.conn.execute("UPDATE memos SET deleted_at=?2 WHERE id=?1", params![id, at])?;
        g.reindex(id)
    }

    /// 휴지통의 메모를 완전히 지운다. `id`가 없으면 휴지통 전체.
    pub fn purge(&self, id: Option<i64>) -> Result<usize> {
        let g = self.lock();
        Ok(g.conn.execute(
            "DELETE FROM memos WHERE deleted_at IS NOT NULL AND (?1 IS NULL OR id = ?1)",
            [id],
        )?)
    }

    // ── 포스트잇 ──────────────────────────────────────

    pub fn stickies(&self) -> Result<Vec<Sticky>> {
        let g = self.lock();
        let mut st = g.conn.prepare(
            "SELECT s.id, s.content, s.color, s.x, s.y, s.w, s.h, s.on_top, s.is_open, s.memo_id,
                    s.created_at, s.updated_at, substr(m.text,1,300)
             FROM stickies s LEFT JOIN memos m ON m.id = s.memo_id
             ORDER BY s.updated_at DESC, s.id DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Sticky {
                id: r.get(0)?,
                content: r.get(1)?,
                color: r.get(2)?,
                x: r.get(3)?,
                y: r.get(4)?,
                w: r.get(5)?,
                h: r.get(6)?,
                on_top: r.get(7)?,
                is_open: r.get(8)?,
                memo_id: r.get(9)?,
                created_at: r.get(10)?,
                updated_at: r.get(11)?,
                memo_title: r.get::<_, Option<String>>(12)?.map(|t| title_of(&t)),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn sticky(&self, id: i64) -> Result<Sticky> {
        self.stickies()?.into_iter().find(|s| s.id == id).ok_or(Error("포스트잇을 찾을 수 없습니다.".into()))
    }

    pub fn create_sticky(&self, memo_id: Option<i64>) -> Result<Sticky> {
        let now = self.clock.now_str();
        let id = {
            let mut g = self.lock();
            g.conn.execute(
                "INSERT INTO stickies (memo_id, created_at, updated_at) VALUES (?1,?2,?2)",
                params![memo_id, now],
            )?;
            let id = g.conn.last_insert_rowid();
            g.reindex_sticky(id)?;
            id
        };
        self.sticky(id)
    }

    pub fn update_sticky(&self, id: i64, p: &StickyPatch) -> Result<()> {
        let now = self.clock.now_str();
        let mut g = self.lock();
        g.conn.execute(
            "UPDATE stickies SET
                updated_at = CASE WHEN ?2 IS NOT NULL AND ?2 <> content THEN ?6 ELSE updated_at END,
                content = coalesce(?2, content), color = coalesce(?3, color),
                on_top = coalesce(?4, on_top), is_open = coalesce(?5, is_open)
             WHERE id=?1",
            params![id, p.content, p.color, p.on_top, p.is_open, now],
        )?;
        g.reindex_sticky(id)
    }

    pub fn move_sticky(&self, id: i64, x: i32, y: i32, w: i32, h: i32) -> Result<()> {
        self.lock().conn.execute("UPDATE stickies SET x=?2, y=?3, w=?4, h=?5 WHERE id=?1", params![id, x, y, w, h])?;
        Ok(())
    }

    pub fn delete_sticky(&self, id: i64) -> Result<()> {
        let mut g = self.lock();
        g.conn.execute("DELETE FROM stickies WHERE id=?1", [id])?;
        g.reindex_sticky(id)
    }

    // ── 설정 ──────────────────────────────────────────

    pub fn settings(&self) -> Result<HashMap<String, String>> {
        let g = self.lock();
        let mut st = g.conn.prepare("SELECT key, value FROM settings")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.lock().conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    // ── 백업 ──────────────────────────────────────────

    /// 하루 한 번 backups 폴더에 사본을 만들고 최근 것만 남긴다.
    pub fn backup_daily(&self) -> Result<Option<PathBuf>> {
        let dir = self.path.parent().unwrap_or(Path::new(".")).join("backups");
        let file = dir.join(format!("fds_memo_{}.db", self.clock.now().format("%Y%m%d")));
        if file.exists() {
            return Ok(None);
        }
        let g = self.lock();
        if g.conn.query_row("SELECT NOT EXISTS(SELECT 1 FROM memos) AND NOT EXISTS(SELECT 1 FROM stickies)", [], |r| r.get(0))? {
            return Ok(None);
        }
        std::fs::create_dir_all(&dir)?;
        g.conn.execute("VACUUM INTO ?1", [file.to_string_lossy()])?;
        drop(g);
        let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                n.len() == "fds_memo_20260101.db".len() && n.starts_with("fds_memo_") && n.ends_with(".db")
            })
            .collect();
        old.sort();
        for p in old.iter().rev().skip(BACKUPS_KEPT) {
            let _ = std::fs::remove_file(p);
        }
        Ok(Some(file))
    }
}
