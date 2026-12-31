//! 어떤 글이 들어 있어도 시작하다 죽지 않는지 확인한다. (메모는 시작할 때 모두 분석한다)
use fds_memo_core::{clock::Clock, db::Store, legacy};
use std::sync::Arc;

/// 재현할 수 있는 난수 (xorshift)
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "국민은행", "국민", "신한 ", "우체국 ", "카뱅", "110-123-456789", "110123456789", "123456-04-998877", "010-1234-5678", "50만원", "1억 2천만",
    "1,500,000원", "0", "9999999999999999999999", "20261201093000", "계좌", "고객번호 ", "대포통장", "이영희", "ㅇㅇㅎ", "ㅏ", "각", "힣", "https://", "www.a.b/",
    "a@b.c", "İ", "ß", "ﬁ", "Ⅳ", "①", "👨‍👩‍👧", "é", "\u{301}", "\u{200b}", "\u{feff}", "\u{a0}", "\u{3000}", "\u{0}", "\t", "\r\n", "\n", "\n\n", " ", "(", ")", "[", "-", "–", ".", ",",
    "<b>", "&amp;", "\"", "══════ 2026-12-01 09:30:00 ══════", "══ 9999-99-99 99:99 ══", "══════", "{\"text\":", "}", "만", "천", "원", "억",
];

fn babble(r: &mut Rng) -> String {
    (0..r.below(25)).map(|_| PIECES[r.below(PIECES.len())]).collect()
}

#[test]
fn 이상한_이전_메모도_가져오고_다시_열린다() {
    let dir = std::env::temp_dir().join(format!("fdsmemo-robust-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Rng(std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(20261231));
    for round in 0..std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(8) {
        let (old, new) = (dir.join(format!("{round}-old.db")), dir.join(format!("{round}-new.db")));
        let text = (0..60).map(|_| babble(&mut r)).collect::<Vec<_>>().join("\n");
        let tags: Vec<_> = (0..30)
            .map(|_| {
                let tag = ["bold", "italic", "clr_ff0000", "clr_가나", "clr_", "x"][r.below(6)];
                let mut at = || ["1.0", "0.0", "3.99999", "", "a.b", "-1.5", "999.1", "2.3", "7.1"][r.below(9)];
                serde_json::json!({ "tag": tag, "start": at(), "end": at() })
            })
            .collect();
        let content = match r.below(4) {
            0 => text,
            _ => serde_json::json!({ "text": text, "tags": tags }).to_string(),
        };
        let c = rusqlite::Connection::open(&old).unwrap();
        c.execute_batch(
            "CREATE TABLE free_memo (id INTEGER PRIMARY KEY, content TEXT, updated TEXT);
             CREATE TABLE sticky_notes (id INTEGER PRIMARY KEY, content TEXT, color TEXT, pos_x INTEGER, pos_y INTEGER,
                 width INTEGER, height INTEGER, is_pinned INTEGER, created_at TEXT, updated_at TEXT);
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);",
        )
        .unwrap();
        c.execute("INSERT INTO free_memo VALUES (1, ?1, ?2)", [&content, &babble(&mut r)]).unwrap();
        for _ in 0..5 {
            c.execute("INSERT INTO sticky_notes (content, color, pos_x) VALUES (?1, ?2, ?3)",
                rusqlite::params![babble(&mut r), babble(&mut r), r.below(9) as i64 * 1000 - 4000]).unwrap();
        }
        drop(c);

        let store = Store::open(&new, Arc::new(Clock::default())).unwrap();
        legacy::import(&store, &old).unwrap();
        let count = store.list(false).unwrap().len();
        drop(store);
        let store = Store::open(&new, Arc::new(Clock::default())).unwrap();
        assert_eq!(store.list(false).unwrap().len(), count);
        for _ in 0..20 {
            let q = babble(&mut r);
            let _ = fds_memo_core::api::dispatch(&store, "search", &serde_json::json!({ "query": q, "q": q }));
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
