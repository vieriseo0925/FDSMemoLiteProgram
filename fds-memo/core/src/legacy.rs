//! 기존 파이썬판(lite_memo.db)의 메모와 포스트잇을 가져온다.
//!
//! 기존 DB는 읽기 전용으로만 연다. `memo_blocks`는 자동 저장마다 중복으로 쌓인
//! 색인이므로 쓰지 않고, 원본인 `free_memo` 문서를 구분선 기준으로 나눈다.

use crate::db::{Result, Store};
use regex::Regex;
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::LazyLock;

static SEPARATOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^══+\s+(\d{4}-\d{2}-\d{2})\s+(\d{2}:\d{2}(?::\d{2})?).*══+$").unwrap());

#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    text: String,
    #[serde(default)]
    tags: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    tag: String,
    start: String,
    end: String,
}

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Imported {
    pub memos: usize,
    pub stickies: usize,
    pub skipped: usize,
}

pub struct Case {
    pub date: Option<String>,
    pub html: String,
    pub text: String,
}

/// Tk 텍스트 위치 "줄.칸" (줄은 1부터)
fn tk_index(s: &str) -> Option<(usize, usize)> {
    let (l, c) = s.split_once('.')?;
    Some((l.parse::<usize>().ok()?.checked_sub(1)?, c.parse().ok()?))
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 태그 이름 → (여는 태그, 닫는 태그). 키워드 색은 새 프로그램이 자동으로 입히므로 버린다.
fn markup(tag: &str) -> Option<(String, &'static str)> {
    match tag {
        "bold" => Some(("<b>".into(), "</b>")),
        "italic" => Some(("<i>".into(), "</i>")),
        "underline" => Some(("<u>".into(), "</u>")),
        _ => {
            let hex = tag.strip_prefix("clr_")?;
            (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (format!("<font color=\"#{}\">", hex.to_lowercase()), "</font>"))
        }
    }
}

pub fn split_document(content: &str) -> Vec<Case> {
    let doc: Document = serde_json::from_str(content)
        .unwrap_or_else(|_| Document { text: content.to_string(), tags: vec![] });
    let tags: Vec<_> = doc
        .tags
        .iter()
        .filter_map(|t| Some((markup(&t.tag)?, tk_index(&t.start)?, tk_index(&t.end)?)))
        .collect();

    let mut cases: Vec<(Option<String>, Vec<(String, String)>)> = vec![(None, vec![])];
    for (no, line) in doc.text.split('\n').enumerate() {
        if let Some(c) = SEPARATOR.captures(line.trim_end()) {
            let time = if c[2].len() == 5 { format!("{}:00", &c[2]) } else { c[2].to_string() };
            cases.push((Some(format!("{} {}", &c[1], time)), vec![]));
            continue;
        }
        let html = line_html(line, no, &tags);
        cases.last_mut().unwrap().1.push((line.to_string(), html));
    }

    cases
        .into_iter()
        .filter_map(|(date, lines)| {
            let filled = |l: &(String, String)| !l.0.trim().is_empty();
            let from = lines.iter().position(filled)?;
            let to = lines.iter().rposition(filled)?;
            let lines = &lines[from..=to];
            let text = lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n");
            let html = lines
                .iter()
                .map(|l| format!("<div>{}</div>", if l.1.is_empty() { "<br>" } else { &l.1 }))
                .collect();
            Some(Case { date, html, text })
        })
        .collect()
}

type Styled = ((String, &'static str), (usize, usize), (usize, usize));

fn line_html(line: &str, no: usize, tags: &[Styled]) -> String {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    // 이 줄에 걸친 서식의 [시작, 끝) 칸
    let spans: Vec<(usize, usize, &(String, &str))> = tags
        .iter()
        .filter(|(_, s, e)| s.0 <= no && no <= e.0)
        .map(|(m, s, e)| {
            let a = if s.0 == no { s.1.min(len) } else { 0 };
            let b = if e.0 == no { e.1.min(len) } else { len };
            (a, b, m)
        })
        .filter(|(a, b, _)| a < b)
        .collect();
    let mut cuts: Vec<usize> = spans.iter().flat_map(|s| [s.0, s.1]).chain([0, len]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = String::new();
    for w in cuts.windows(2) {
        let active: Vec<_> = spans.iter().filter(|s| s.0 <= w[0] && w[1] <= s.1).collect();
        active.iter().for_each(|s| out.push_str(&s.2 .0));
        out.push_str(&escape(&chars[w[0]..w[1]].iter().collect::<String>()));
        active.iter().rev().for_each(|s| out.push_str(s.2 .1));
    }
    out
}

fn color_name(hex: &str) -> &'static str {
    match hex.to_uppercase().as_str() {
        "#B3E5FC" => "sky",
        "#F8BBD0" => "pink",
        "#C8E6C9" => "green",
        "#FFE0B2" => "orange",
        "#E1BEE7" => "purple",
        "#FAFAFA" => "white",
        "#FFCDD2" => "red",
        _ => "yellow",
    }
}

fn valid_stamp(s: &str) -> bool {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").is_ok()
}

/// 같은 내용·같은 날짜의 메모는 건너뛰므로 여러 번 실행해도 중복되지 않는다.
pub fn import(store: &Store, path: &Path) -> Result<Imported> {
    let old = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let (content, updated): (String, String) = old.query_row(
        "SELECT coalesce(content,''), coalesce(updated,'') FROM free_memo WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let now = store.clock.now_str();
    let fallback = if valid_stamp(&updated) { updated } else { now.clone() };
    let mut out = Imported::default();
    {
        let mut g = store.lock();
        let tx = g.conn.transaction()?;
        for c in split_document(&content) {
            let date = c.date.filter(|d| valid_stamp(d)).unwrap_or_else(|| fallback.clone());
            let n = tx.execute(
                "INSERT INTO memos (html, text, created_at, memo_date, updated_at)
                 SELECT ?1, ?2, ?3, ?3, ?3
                 WHERE NOT EXISTS (SELECT 1 FROM memos WHERE text = ?2 AND created_at = ?3)",
                params![c.html, c.text, date],
            )?;
            out.memos += n;
            out.skipped += 1 - n;
        }
        let mut st = old.prepare(
            "SELECT coalesce(content,''), coalesce(color,''), pos_x, pos_y, width, height,
                    coalesce(is_pinned,0), coalesce(created_at,''), coalesce(updated_at,'')
             FROM sticky_notes ORDER BY id",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let content: String = r.get(0)?;
            if content.trim().is_empty() {
                continue;
            }
            let stamp = |s: String| if valid_stamp(&s) { s } else { now.clone() };
            let (created, updated) = (stamp(r.get(7)?), stamp(r.get(8)?));
            let (x, y, w, h): (Option<i32>, Option<i32>, Option<i32>, Option<i32>) =
                (r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            let n = tx.execute(
                "INSERT INTO stickies (content, color, x, y, w, h, on_top, created_at, updated_at)
                 SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9
                 WHERE NOT EXISTS (SELECT 1 FROM stickies WHERE content = ?1 AND created_at = ?8)",
                params![
                    content,
                    color_name(&r.get::<_, String>(1)?),
                    x,
                    y,
                    w.unwrap_or(260).max(220),
                    h.unwrap_or(220).max(160),
                    r.get::<_, i64>(6)? != 0,
                    created,
                    updated
                ],
            )?;
            out.stickies += n;
            out.skipped += 1 - n;
        }
        tx.commit()?;
        g.reload()?;
    }
    for (key, value) in old
        .prepare("SELECT key, value FROM settings WHERE key IN ('theme','font_size','font_family')")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .flatten()
    {
        if !store.settings()?.contains_key(&key) {
            let value = if key == "theme" { value.to_lowercase() } else { value };
            store.set_setting(&key, &value)?;
        }
    }
    Ok(out)
}
