//! 화면(JS)이 부르는 명령 모음. EXE와 개발 서버(examples/devserver.rs)가 같은 함수를 쓴다.

use crate::db::{Error, Result, Store, StickyPatch};
use crate::dict::DICT_JSON;
use crate::extract::analyze;
use crate::legacy;
use crate::search::{self, Query};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T> {
    serde_json::from_value(args.get(name).cloned().unwrap_or(Value::Null))
        .map_err(|e| Error(format!("인자 '{name}' 오류: {e}")))
}

fn to<T: Serialize>(v: &T) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}

pub fn dispatch(store: &Store, cmd: &str, args: &Value) -> Result<Value> {
    let id = || arg::<i64>(args, "id");
    Ok(match cmd {
        "bootstrap" => json!({
            "dict": serde_json::from_str::<Value>(DICT_JSON)?,
            "settings": store.settings()?,
            "clock": store.clock.info(),
            "memos": store.list(false)?,
            "data_path": store.path.to_string_lossy(),
            "version": env!("CARGO_PKG_VERSION"),
        }),
        "clock" => to(&store.clock.info())?,
        "sync_clock" => {
            store.clock.sync();
            to(&store.clock.info())?
        }

        "list" => to(&store.list(arg::<Option<bool>>(args, "trash")?.unwrap_or(false))?)?,
        "get" => to(&store.get(id()?)?)?,
        "save" => to(&store.save(arg(args, "id")?, &arg::<String>(args, "html")?, &arg::<String>(args, "text")?)?)?,
        "set_date" => to(&store.set_date(id()?, arg::<Option<String>>(args, "date")?.as_deref())?)?,
        "set_pinned" => to(&store.set_pinned(id()?, arg(args, "pinned")?)?)?,
        "trash" => to(&store.trash(id()?, true)?)?,
        "restore" => to(&store.trash(id()?, false)?)?,
        "purge" => to(&store.purge(arg(args, "id")?)?)?,

        "analyze" => analyze_memo(store, arg(args, "id")?, &arg::<String>(args, "text")?)?,
        "search" => {
            let q = Query::parse(&arg::<String>(args, "query")?, store.clock.now().date());
            let by_date = arg::<Option<String>>(args, "sort")?.as_deref() == Some("date");
            let limit = arg::<Option<usize>>(args, "limit")?.unwrap_or(200);
            let g = store.lock();
            let docs = g.docs.values().chain(g.sticky_docs.values());
            to(&search::search(&q, docs, by_date, limit, |id, sticky| g.text(id, sticky)))?
        }
        "find" => {
            let q = Query::parse(&arg::<String>(args, "query")?, store.clock.now().date());
            to(&search::find_ranges(&q, &arg::<String>(args, "text")?))?
        }
        "resolve_link" => to(&resolve_link(store, &arg::<String>(args, "target")?))?,
        "graph" => graph(store)?,

        "stickies" => to(&store.stickies()?)?,
        "sticky" => to(&store.sticky(id()?)?)?,
        "sticky_create" => to(&store.create_sticky(arg(args, "memo_id")?)?)?,
        "sticky_update" => to(&store.update_sticky(id()?, &arg::<StickyPatch>(args, "patch")?)?)?,
        "sticky_delete" => to(&store.delete_sticky(id()?)?)?,

        "set_setting" => to(&store.set_setting(&arg::<String>(args, "key")?, &arg::<String>(args, "value")?)?)?,
        "import_legacy" => to(&legacy::import(store, Path::new(&arg::<String>(args, "path")?))?)?,
        _ => return Err(Error(format!("알 수 없는 명령: {cmd}"))),
    })
}

/// 본문 분석 결과에 '같은 계좌가 나온 다른 메모 수'와 '이 메모를 링크한 메모'를 더한다.
fn analyze_memo(store: &Store, id: Option<i64>, text: &str) -> Result<Value> {
    let info = analyze(text);
    let g = store.lock();
    let others = || g.docs.values().filter(|d| Some(d.id) != id);
    let seen: HashMap<&str, usize> = info
        .accounts
        .iter()
        .map(|a| {
            let n = others().filter(|d| d.info.accounts.iter().any(|b| b.digits == a.digits)).count();
            (a.digits.as_str(), n)
        })
        .collect();
    let title = crate::db::title_of(text);
    let backlinks: Vec<Value> = others()
        .filter(|d| !title.is_empty() && d.info.links.iter().any(|l| link_matches(&l.raw, &title)))
        .map(|d| json!({ "id": d.id, "title": crate::db::title_of(&g.text(d.id, false)) }))
        .collect();
    let mut v = serde_json::to_value(&info)?;
    v["seen"] = json!(seen);
    v["backlinks"] = json!(backlinks);
    Ok(v)
}

fn link_matches(target: &str, title: &str) -> bool {
    title.to_lowercase().contains(&target.to_lowercase())
}

/// [[대상]] → 제목이 같은 메모, 없으면 제목에 포함된 메모 중 최근 것
fn resolve_link(store: &Store, target: &str) -> Option<i64> {
    let rows = store.list(false).ok()?;
    let same = |t: &str| t.to_lowercase() == target.trim().to_lowercase();
    rows.iter()
        .find(|r| same(&r.title))
        .or_else(|| rows.iter().find(|r| link_matches(target.trim(), &r.title)))
        .map(|r| r.id)
}

fn graph(store: &Store) -> Result<Value> {
    let rows = store.list(false)?;
    let g = store.lock();
    let titles: Vec<(i64, String)> = rows.iter().map(|r| (r.id, r.title.to_lowercase())).collect();
    let mut edges = Vec::new();
    for r in &rows {
        let Some(d) = g.docs.get(&r.id) else { continue };
        let mut seen = Vec::new();
        for l in &d.info.links {
            let t = l.raw.to_lowercase();
            if seen.contains(&t) {
                continue;
            }
            let others = || titles.iter().filter(|(id, _)| *id != r.id);
            let hit = others().find(|(_, x)| *x == t).or_else(|| others().find(|(_, x)| x.contains(&t)));
            edges.push(match hit {
                Some((id, _)) => json!({ "from": r.id, "to": id }),
                None => json!({ "from": r.id, "word": l.raw }),
            });
            seen.push(t);
        }
    }
    let nodes: Vec<Value> = rows.iter().map(|r| json!({ "id": r.id, "title": r.title, "date": r.memo_date })).collect();
    Ok(json!({ "nodes": nodes, "edges": edges }))
}
