use fds_memo_core::{api::dispatch, clock::Clock, db::Store, legacy};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("fdsmemo-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
    fn store(&self) -> Store {
        Store::open(&self.0.join("fds_memo.db"), Arc::new(Clock::default())).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(s: &Store, cmd: &str, args: Value) -> Value {
    dispatch(s, cmd, &args).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}
fn save(s: &Store, id: Option<i64>, text: &str) -> Value {
    call(s, "save", json!({ "id": id, "html": format!("<div>{text}</div>"), "text": text }))
}
fn backdate(s: &Store, id: i64) {
    let sql = "UPDATE memos SET created_at='2026-01-05 09:00:00', memo_date='2026-01-05 09:00:00', updated_at='2026-01-05 09:00:00' WHERE id=?1";
    s.lock().conn.execute(sql, [id]).unwrap();
}

#[test]
fn saving_an_edit_moves_the_date_to_today_but_keeps_created_at() {
    let t = Temp::new("date");
    let s = t.store();
    let id = save(&s, None, "처음")["id"].as_i64().unwrap();
    backdate(&s, id);

    // 내용이 그대로면 날짜도 그대로
    assert_eq!(save(&s, Some(id), "처음")["memo_date"], "2026-01-05 09:00:00");

    let today = s.clock.now().date().to_string();
    let row = save(&s, Some(id), "수정함");
    assert!(row["memo_date"].as_str().unwrap().starts_with(&today));
    assert_eq!(row["created_at"], "2026-01-05 09:00:00");
}

#[test]
fn fixed_date_stays_until_released() {
    let t = Temp::new("fixed");
    let s = t.store();
    let id = save(&s, None, "메모")["id"].as_i64().unwrap();
    call(&s, "set_date", json!({ "id": id, "date": "2026-03-01" }));
    let row = save(&s, Some(id), "수정");
    assert!(row["memo_date"].as_str().unwrap().starts_with("2026-03-01"));
    let row = call(&s, "set_date", json!({ "id": id, "date": null }));
    assert_eq!(row["memo_date"], row["updated_at"]);
    assert!(dispatch(&s, "set_date", &json!({ "id": id, "date": "어제" })).is_err());
}

#[test]
fn memos_survive_reopen() {
    let t = Temp::new("reopen");
    save(&t.store(), None, "남아 있어야 하는 메모");
    let s = t.store();
    assert_eq!(call(&s, "search", json!({ "query": "남아" }))["items"].as_array().unwrap().len(), 1);
}

#[test]
fn trash_hides_from_search_and_can_be_restored() {
    let t = Temp::new("trash");
    let s = t.store();
    let id = save(&s, None, "지울 메모")["id"].as_i64().unwrap();
    let hits = |s: &Store| call(s, "search", json!({ "query": "지울" }))["items"].as_array().unwrap().len();
    call(&s, "trash", json!({ "id": id }));
    assert_eq!(hits(&s), 0);
    assert_eq!(call(&s, "list", json!({ "trash": true })).as_array().unwrap().len(), 1);
    call(&s, "restore", json!({ "id": id }));
    assert_eq!(hits(&s), 1);
    // 휴지통에 없는 메모는 완전 삭제되지 않는다
    assert_eq!(call(&s, "purge", json!({ "id": id })), json!(0));
    call(&s, "trash", json!({ "id": id }));
    assert_eq!(call(&s, "purge", json!({ "id": null })), json!(1));
}

#[test]
fn analysis_links_related_memos() {
    let t = Temp::new("analyze");
    let s = t.store();
    let a = save(&s, None, "김민수 건\n국민 123456-04-123456")["id"].as_i64().unwrap();
    let b = save(&s, None, "추가 피해\nKB 12345604123456\n[[김민수]] 참고")["id"].as_i64().unwrap();
    let text = call(&s, "get", json!({ "id": a }))["text"].clone();
    let v = call(&s, "analyze", json!({ "id": a, "text": text }));
    assert_eq!(v["seen"]["12345604123456"], 1);
    assert_eq!(v["backlinks"][0]["id"], b);
    assert_eq!(call(&s, "resolve_link", json!({ "target": "김민수" })), json!(a));
    assert_eq!(call(&s, "graph", json!({}))["edges"], json!([{ "from": b, "to": a }]));
}

#[test]
fn stickies_are_saved_and_searchable() {
    let t = Temp::new("sticky");
    let s = t.store();
    let memo = save(&s, None, "메모")["id"].as_i64().unwrap();
    let id = call(&s, "sticky_create", json!({ "memo_id": memo }))["id"].as_i64().unwrap();
    call(&s, "sticky_update", json!({ "id": id, "patch": { "content": "회신 대기", "color": "pink" } }));
    s.move_sticky(id, -50, 20, 300, 200).unwrap();
    let v = call(&s, "sticky", json!({ "id": id }));
    assert_eq!((&v["content"], &v["color"], &v["x"], &v["memo_title"]), (&json!("회신 대기"), &json!("pink"), &json!(-50), &json!("메모")));
    assert_eq!(call(&s, "search", json!({ "query": "회신" }))["items"][0]["sticky"], true);
    // 메모를 완전히 지워도 포스트잇은 남는다
    call(&s, "trash", json!({ "id": memo }));
    call(&s, "purge", json!({ "id": null }));
    assert_eq!(call(&s, "sticky", json!({ "id": id }))["memo_id"], Value::Null);
}

#[test]
fn daily_backup_once_and_keeps_recent() {
    let t = Temp::new("backup");
    let s = t.store();
    assert!(s.backup_daily().unwrap().is_none(), "빈 DB는 백업하지 않는다");
    save(&s, None, "백업 대상");
    let dir = t.0.join("backups");
    std::fs::create_dir_all(&dir).unwrap();
    for d in 1..=20 {
        std::fs::write(dir.join(format!("fds_memo_202001{d:02}.db")), "").unwrap();
    }
    std::fs::write(dir.join("내 백업.db"), "").unwrap();
    let file = s.backup_daily().unwrap().unwrap();
    assert!(s.backup_daily().unwrap().is_none());
    let n: i64 = Connection::open(file).unwrap().query_row("SELECT count(*) FROM memos", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 15, "최근 14개 + 사용자가 둔 파일");
}

#[test]
fn imports_python_version() {
    let t = Temp::new("legacy");
    let old = t.0.join("lite_memo.db");
    let text = "구분선 없는 첫 메모\n\n══════ 2026-02-03 10:20:30 ══════\n\n홍길동 <사기>\n국민 123456-04-123456\n\n══════ 2026-02-04 11:00:00 ══════\n\n\n══════ 2026-02-05 12:00 ══════\n마지막";
    let doc = json!({ "text": text, "tags": [
        { "tag": "bold", "start": "5.0", "end": "5.3" },
        { "tag": "clr_FF1744", "start": "5.2", "end": "6.2" },
        { "tag": "kw_red", "start": "5.5", "end": "5.7" },
        { "tag": "clr_<script>", "start": "5.0", "end": "5.1" }
    ]});
    let c = Connection::open(&old).unwrap();
    c.execute_batch("CREATE TABLE free_memo (id INTEGER PRIMARY KEY, content TEXT, updated TEXT);
        CREATE TABLE sticky_notes (id INTEGER PRIMARY KEY, content TEXT, color TEXT, pos_x INTEGER, pos_y INTEGER,
            width INTEGER, height INTEGER, is_pinned INTEGER, linked_block_id INTEGER, created_at TEXT, updated_at TEXT);
        CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
        INSERT INTO settings VALUES ('theme','Dark'),('font_size','15');
        INSERT INTO sticky_notes VALUES (1,'전화하기','#F8BBD0',10,20,220,160,1,NULL,'2026-02-01 09:00:00','2026-02-01 09:00:00'),
            (2,'','#FFEB3B',0,0,220,160,0,NULL,'2026-02-01 09:00:00','2026-02-01 09:00:00');").unwrap();
    c.execute("INSERT INTO free_memo VALUES (1, ?1, '2026-02-06 08:00:00')", [doc.to_string()]).unwrap();
    drop(c);

    let s = t.store();
    let r = legacy::import(&s, &old).unwrap();
    assert_eq!((r.memos, r.stickies, r.skipped), (3, 1, 0));
    let again = legacy::import(&s, &old).unwrap();
    assert_eq!((again.memos, again.stickies, again.skipped), (0, 0, 4), "두 번 가져와도 중복되지 않는다");

    let rows = s.list(false).unwrap();
    assert_eq!(rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["구분선 없는 첫 메모", "마지막", "홍길동 <사기>"]);
    assert_eq!(rows[0].created_at, "2026-02-06 08:00:00");
    assert_eq!(rows[1].created_at, "2026-02-05 12:00:00");
    let m = s.get(rows[2].id).unwrap();
    assert_eq!(m.html, "<div><b>홍길</b><b><font color=\"#ff1744\">동</font></b><font color=\"#ff1744\"> &lt;사기&gt;</font></div><div><font color=\"#ff1744\">국민</font> 123456-04-123456</div>");
    assert_eq!(m.row.account.unwrap().bank, "국민은행");
    let st = &s.stickies().unwrap()[0];
    assert_eq!((st.color.as_str(), st.on_top, st.x), ("pink", true, Some(10)));
    assert!(!s.settings().unwrap().contains_key("theme")); // 테마는 새 프로그램의 기본값을 쓴다
}

/// 많은 메모에서도 색인과 검색이 빠른지 확인한다. (측정값은 `--release -- --nocapture`로 본다)
#[test]
fn search_stays_fast_with_many_memos() {
    let t = Temp::new("speed");
    let s = t.store();
    let count = if cfg!(debug_assertions) { 300 } else { 5000 };
    let time = |what: &str, f: &mut dyn FnMut()| {
        let at = std::time::Instant::now();
        f();
        eprintln!("{count}건 {what}: {:?}", at.elapsed());
        assert!(at.elapsed().as_secs() < 5, "{what}이 너무 느림");
    };
    {
        let mut g = s.lock();
        let tx = g.conn.transaction().unwrap();
        let body = "보이스피싱 피해 접수 국민은행 123456-04-123456 홍길동 3,000,000원 이체 확인중\n".repeat(12);
        for i in 0..count {
            tx.execute(
                "INSERT INTO memos (html,text,created_at,memo_date,updated_at) VALUES ('',?1,?2,?2,?2)",
                (format!("사건 {i}\n{body}"), "2026-05-01 10:00:00"),
            )
            .unwrap();
        }
        tx.commit().unwrap();
        time("색인", &mut || g.reload().unwrap());
    }
    for q in ["사건 299", "ㅂㅇㅅㅍㅅ", "12345604", "없는오타단어"] {
        time(q, &mut || drop(call(&s, "search", json!({ "query": q }))));
    }
    time("목록", &mut || drop(call(&s, "list", json!({}))));
}
