//! 검색 엔진.
//!
//! 1단계(정확): 대소문자·띄어쓰기·하이픈·쉼표 차이를 무시하고 찾는다. 초성과
//!   은행/업무 약어도 여기서 처리한다.
//! 2단계(유사): 1단계 결과가 하나도 없을 때만 입력 중인 글자와 오타를 허용한다.
//!   이름처럼 한 글자 차이가 중요한 검색에 엉뚱한 결과가 섞이지 않게 하기 위해서다.

use crate::dict::dict;
use crate::extract::{digits_of, parse_amount, Analysis};
use chrono::{Datelike, Days, Months, NaiveDate};
use serde::Serialize;

// ─────────────────────────── 색인 대상 ───────────────────────────

pub struct Doc {
    pub id: i64,
    pub sticky: bool,
    pub memo_date: String,
    pub created_at: String,
    pub info: Analysis,
    text: Text,
}

/// 검색용으로 소문자화한 글자와 원문(UTF-16) 위치
struct Text {
    chars: Vec<char>,
    pos: Vec<u32>,
    /// 제목(첫 줄)이 끝나는 글자 위치
    title_end: usize,
}

impl Text {
    fn new(text: &str) -> Self {
        let mut chars = Vec::with_capacity(text.len() / 2);
        let mut pos = Vec::with_capacity(text.len() / 2 + 1);
        let mut n = 0u32;
        for c in text.chars() {
            chars.push(c.to_lowercase().next().unwrap_or(c));
            pos.push(n);
            n += c.len_utf16() as u32;
        }
        pos.push(n);
        let first = chars.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
        let title_end = chars[first..].iter().position(|&c| c == '\n').map_or(chars.len(), |p| first + p);
        Text { chars, pos, title_end }
    }
}

impl Doc {
    pub fn new(id: i64, sticky: bool, text: &str, memo_date: &str, created_at: &str) -> Self {
        Doc {
            id,
            sticky,
            memo_date: memo_date.to_string(),
            created_at: created_at.to_string(),
            info: crate::extract::analyze(text),
            text: Text::new(text),
        }
    }
}

// ─────────────────────────── 검색어 해석 ───────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Atom {
    /// 일반 단어. `exact`면 따옴표로 묶은 구문
    Word { text: Vec<char>, exact: bool },
    Account { digits: String, bank: String, kind: AccountKind },
    Customer(String),
    Title(Vec<char>),
    Date { from: NaiveDate, to: NaiveDate, created_only: bool },
    Amount { min: u64, max: u64 },
    /// 값을 해석하지 못한 필터
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum AccountKind {
    Any,
    Postal,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
struct Clause {
    negate: bool,
    any_of: Vec<Atom>,
}

pub struct Query {
    clauses: Vec<Clause>,
    /// 해석하지 못한 필터 (화면에 알려 준다)
    pub invalid: Vec<String>,
}

impl Query {
    pub fn parse(input: &str, today: NaiveDate) -> Self {
        let mut clauses: Vec<Clause> = Vec::new();
        let mut invalid = Vec::new();
        let mut join_next = false;
        for tok in tokenize(input) {
            if !tok.quoted && (tok.text == "|" || tok.text == "OR") {
                join_next = !clauses.is_empty();
                continue;
            }
            let mut atoms = Vec::new();
            let parts: Vec<&str> = if tok.quoted || tok.key.is_some() {
                vec![&tok.text]
            } else {
                tok.text.split('|').filter(|s| !s.is_empty()).collect()
            };
            for p in parts {
                let atom = make_atom(tok.key.as_deref(), p, tok.quoted, today);
                if atom == Atom::Invalid {
                    invalid.push(format!("{}:{}", tok.key.as_deref().unwrap_or(""), p));
                } else {
                    atoms.push(atom);
                }
            }
            if atoms.is_empty() {
                continue;
            }
            match clauses.last_mut() {
                Some(prev) if join_next && !tok.negate => prev.any_of.extend(atoms),
                _ => clauses.push(Clause { negate: tok.negate, any_of: atoms }),
            }
            join_next = false;
        }
        Query { clauses, invalid }
    }

    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }
}

struct Token {
    negate: bool,
    key: Option<String>,
    text: String,
    quoted: bool,
}

const KEYS: [&str; 9] = ["계좌", "우체국", "상대", "고객", "제목", "날짜", "작성", "금액", "이름"];

fn tokenize(input: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut it = input.chars().peekable();
    loop {
        while it.peek().is_some_and(|c| c.is_whitespace()) {
            it.next();
        }
        if it.peek().is_none() {
            return out;
        }
        let mut negate = false;
        if it.peek() == Some(&'-') {
            let mut ahead = it.clone();
            ahead.next();
            // '-단어'만 제외로 본다. '-' 단독이나 '-123'(번호 조각)은 그대로 검색한다.
            if ahead.peek().is_some_and(|c| !c.is_whitespace() && !c.is_ascii_digit() && *c != '-') {
                negate = true;
                it.next();
            }
        }
        let (mut key, mut text, mut quoted) = (None, String::new(), false);
        while let Some(&c) = it.peek() {
            if c.is_whitespace() {
                break;
            }
            it.next();
            if c == '"' && text.is_empty() {
                quoted = true;
                for q in it.by_ref() {
                    if q == '"' {
                        break;
                    }
                    text.push(q);
                }
                break;
            }
            if (c == ':' || c == '：') && key.is_none() && KEYS.contains(&text.as_str()) {
                key = Some(std::mem::take(&mut text));
                continue;
            }
            text.push(c);
        }
        // '날짜:' 처럼 값이 아직 없는 필터와 빈 따옴표는 입력 중으로 보고 무시한다.
        if !text.trim().is_empty() {
            out.push(Token { negate, key, text: text.trim().to_string(), quoted });
        }
    }
}

fn lower(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn make_atom(key: Option<&str>, value: &str, quoted: bool, today: NaiveDate) -> Atom {
    let account = |kind| {
        let digits = digits_of(value);
        let bank = if digits.is_empty() { value.to_lowercase() } else { String::new() };
        Atom::Account { digits, bank, kind }
    };
    match key {
        Some("계좌") => account(AccountKind::Any),
        Some("우체국") => match digits_of(value) {
            d if d.is_empty() => Atom::Invalid,
            digits => Atom::Account { digits, bank: String::new(), kind: AccountKind::Postal },
        },
        Some("상대") => account(AccountKind::Other),
        Some("고객") => match digits_of(value) {
            d if d.is_empty() => Atom::Invalid,
            d => Atom::Customer(d),
        },
        Some("제목") => Atom::Title(lower(value)),
        Some(k @ ("날짜" | "작성")) => match parse_dates(value, today) {
            Some((from, to)) => Atom::Date { from, to, created_only: k == "작성" },
            None => Atom::Invalid,
        },
        Some("금액") => match parse_amounts(value) {
            Some((min, max)) => Atom::Amount { min, max },
            None => Atom::Invalid,
        },
        _ => Atom::Word { text: lower(value), exact: quoted },
    }
}

/// 오늘, 어제, 이번주, 지난달, 7일, 2026, 2026-12, 2026-12-01~2026-12-27, 2026-12-01~, 12-25
pub fn parse_dates(v: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let v = v.trim();
    if let Some((a, b)) = v.split_once('~') {
        let from = if a.trim().is_empty() { NaiveDate::MIN } else { parse_dates(a, today)?.0 };
        let to = if b.trim().is_empty() { NaiveDate::MAX } else { parse_dates(b, today)?.1 };
        return (from <= to).then_some((from, to));
    }
    let month = |d: NaiveDate| {
        let first = d.with_day(1)?;
        Some((first, first.checked_add_months(Months::new(1))?.pred_opt()?))
    };
    let monday = today - Days::new(today.weekday().num_days_from_monday() as u64);
    match v {
        "오늘" => return Some((today, today)),
        "어제" => return today.pred_opt().map(|d| (d, d)),
        "그제" | "그저께" => return Some((today - Days::new(2), today - Days::new(2))),
        "이번주" => return Some((monday, monday + Days::new(6))),
        "지난주" => return Some((monday - Days::new(7), monday - Days::new(1))),
        "이번달" => return month(today),
        "지난달" => return month(today.checked_sub_months(Months::new(1))?),
        "올해" => return parse_dates(&today.year().to_string(), today),
        "작년" => return parse_dates(&(today.year() - 1).to_string(), today),
        _ => {}
    }
    if let Some(n) = v.strip_suffix('일').and_then(|n| n.parse::<u64>().ok()) {
        return (1..=3650).contains(&n).then(|| (today - Days::new(n - 1), today));
    }
    let nums: Vec<&str> = v.split(['-', '.', '/']).filter(|s| !s.is_empty()).collect();
    let n = |i: usize| nums.get(i).and_then(|s| s.parse::<u32>().ok());
    match (nums.len(), nums.first().map_or(0, |s| s.len())) {
        (1, 8) => NaiveDate::parse_from_str(nums[0], "%Y%m%d").ok().map(|d| (d, d)),
        (1, 6) => month(NaiveDate::parse_from_str(&format!("{}01", nums[0]), "%Y%m%d").ok()?),
        (1, 4) => {
            let y = n(0)? as i32;
            Some((NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y, 12, 31)?))
        }
        (2, 4) => month(NaiveDate::from_ymd_opt(n(0)? as i32, n(1)?, 1)?),
        (2, 1 | 2) => NaiveDate::from_ymd_opt(today.year(), n(0)?, n(1)?).map(|d| (d, d)),
        (3, 4) => NaiveDate::from_ymd_opt(n(0)? as i32, n(1)?, n(2)?).map(|d| (d, d)),
        _ => None,
    }
}

/// 100만, 100만~500만, >=100만, 100만~, ~50만
fn parse_amounts(v: &str) -> Option<(u64, u64)> {
    if let Some((a, b)) = v.split_once('~') {
        let min = if a.trim().is_empty() { 0 } else { parse_amount(a)? };
        let max = if b.trim().is_empty() { u64::MAX } else { parse_amount(b)? };
        return (min <= max).then_some((min, max));
    }
    for (op, f) in [
        (">=", (|x| (x, u64::MAX)) as fn(u64) -> (u64, u64)),
        ("<=", |x| (0, x)),
        (">", |x| (x + 1, u64::MAX)),
        ("<", |x| (0, x.saturating_sub(1))),
    ] {
        if let Some(rest) = v.strip_prefix(op) {
            return parse_amount(rest).map(f);
        }
    }
    parse_amount(v).map(|x| (x, x))
}

// ─────────────────────────── 한글 처리 ───────────────────────────

const CHO: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];
const JUNG: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ', 'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];
const JONG: [char; 28] = [
    ' ', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ', 'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ',
    'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

/// 음절 번호 (한글 음절이 아니면 None)
#[inline]
fn syllable(c: char) -> Option<usize> {
    (c as u32).checked_sub(0xAC00).filter(|&i| i < 11172).map(|i| i as usize)
}

/// (초성, 중성, 종성) 호환 자모. 종성이 없으면 ' '
fn decompose(c: char) -> Option<(char, char, char)> {
    let i = syllable(c)?;
    Some((CHO[i / 588], JUNG[i % 588 / 28], JONG[i % 28]))
}

#[inline]
fn cho_of(c: char) -> Option<char> {
    syllable(c).map(|i| CHO[i / 588])
}

#[inline]
fn is_cho(c: char) -> bool {
    ('ㄱ'..='ㅎ').contains(&c) && CHO.contains(&c)
}

/// 겹모음·겹받침을 낱자로 나눈다. (ㅘ → ㅗㅏ, ㄳ → ㄱㅅ)
fn split_jamo(c: char) -> &'static str {
    match c {
        'ㅘ' => "ㅗㅏ", 'ㅙ' => "ㅗㅐ", 'ㅚ' => "ㅗㅣ", 'ㅝ' => "ㅜㅓ", 'ㅞ' => "ㅜㅔ", 'ㅟ' => "ㅜㅣ",
        'ㅢ' => "ㅡㅣ", 'ㄳ' => "ㄱㅅ", 'ㄵ' => "ㄴㅈ", 'ㄶ' => "ㄴㅎ", 'ㄺ' => "ㄹㄱ", 'ㄻ' => "ㄹㅁ",
        'ㄼ' => "ㄹㅂ", 'ㄽ' => "ㄹㅅ", 'ㄾ' => "ㄹㅌ", 'ㄿ' => "ㄹㅍ", 'ㅀ' => "ㄹㅎ", 'ㅄ' => "ㅂㅅ",
        _ => "",
    }
}

fn push_jamo(c: char, out: &mut Vec<char>) {
    let mut push = |j: char| match split_jamo(j) {
        "" if j == ' ' => {}
        "" => out.push(j),
        two => out.extend(two.chars()),
    };
    match decompose(c) {
        Some((a, b, d)) => {
            push(a);
            push(b);
            push(d);
        }
        None => push(c),
    }
}

/// 검색 글자 하나가 본문 글자와 맞는가. 초성 자음은 그 초성의 모든 글자와 맞는다.
#[inline]
fn char_eq(p: char, t: char) -> bool {
    p == t || (is_cho(p) && cho_of(t) == Some(p))
}

// ─────────────────────────── 낱말 찾기 ───────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    s: usize,
    e: usize,
    /// 일치 품질 (클수록 정확)
    q: i32,
}

/// 본문의 띄어쓰기를 무시하고 s부터 맞춰 본다. (끝 위치, 띄어쓰기를 건너뛰었는지)
fn match_at(p: &[char], t: &[char], s: usize, skip_space: bool) -> Option<(usize, bool)> {
    let (mut j, mut skipped) = (s, false);
    for (k, &pc) in p.iter().enumerate() {
        while skip_space && k > 0 && j < t.len() && (t[j] == ' ' || t[j] == '\u{a0}') && pc != ' ' {
            j += 1;
            skipped = true;
        }
        if j >= t.len() || !char_eq(pc, t[j]) {
            return None;
        }
        j += 1;
    }
    Some((j, skipped))
}

fn find_literal(p: &[char], t: &[char], skip_space: bool, q: i32, out: &mut Vec<Hit>) {
    if p.is_empty() {
        return;
    }
    let mut i = 0;
    while i < t.len() {
        match match_at(p, t, i, skip_space) {
            Some((e, skipped)) => {
                out.push(Hit { s: i, e, q: if skipped { q / 2 } else { q } });
                i = e;
            }
            None => i += 1,
        }
    }
}

/// 하이픈·쉼표·공백을 무시하고 숫자를 찾는다.
fn find_digits(p: &[char], t: &[char], out: &mut Vec<Hit>) {
    let mut i = 0;
    while i < t.len() {
        if t[i] != p[0] {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut ok = true;
        for (k, &pc) in p.iter().enumerate() {
            if k > 0 && j + 1 < t.len() && matches!(t[j], '-' | ',' | ' ') && t[j + 1].is_ascii_digit() {
                j += 1;
            }
            if j >= t.len() || t[j] != pc {
                ok = false;
                break;
            }
            j += 1;
        }
        if ok {
            let edge = |c: Option<&char>| !c.is_some_and(|c| c.is_ascii_digit());
            let whole = edge(i.checked_sub(1).and_then(|k| t.get(k))) && edge(t.get(j));
            out.push(Hit { s: i, e: j, q: if whole { 50 } else { 40 } });
            i = j;
        } else {
            i += 1;
        }
    }
}

/// 마지막 글자가 아직 조합 중인 것으로 보고 찾는다. ("보잇" → 보이스, "사기으" → 사기의)
fn find_composing(p: &[char], t: &[char], out: &mut Vec<Hit>) {
    let Some((&last, head)) = p.split_last() else { return };
    let Some((cho, jung, jong)) = decompose(last) else { return };
    let grows = |a: char, b: char| a == b || split_jamo(b).starts_with(a);
    for s in 0..t.len() {
        let Some((j, _)) = match_at(head, t, s, true) else { continue };
        let Some((c, v, f)) = t.get(j).and_then(|&c| decompose(c)) else { continue };
        if c != cho {
            continue;
        }
        let end = if jong == ' ' {
            grows(jung, v).then_some(j + 1)
        } else if v != jung {
            None
        } else if f != ' ' && grows(jong, f) {
            Some(j + 1)
        } else {
            // 받침이 다음 글자의 초성으로 넘어간 경우
            let next = t.get(j + 1).and_then(|&c| cho_of(c));
            let two: Vec<char> = split_jamo(jong).chars().collect();
            match two[..] {
                [a, b] => (f == a && next == Some(b)).then_some(j + 2),
                _ => (f == ' ' && next == Some(jong)).then_some(j + 2),
            }
        };
        if let Some(e) = end {
            out.push(Hit { s, e, q: 15 });
        }
    }
}

/// 자모 단위로 오타를 허용한다. (Sellers 근사 문자열 검색)
fn find_fuzzy(p: &[char], t: &[char], out: &mut Vec<Hit>) {
    if p.len() < 3 || p.iter().any(|&c| is_cho(c)) {
        return;
    }
    let mut pj = Vec::new();
    p.iter().for_each(|&c| push_jamo(c, &mut pj));
    let limit = if pj.len() < 10 { 1 } else { 2 };
    let (mut tj, mut at) = (Vec::new(), Vec::new());
    for (i, &c) in t.iter().enumerate() {
        push_jamo(c, &mut tj);
        at.resize(tj.len(), i);
    }
    // cost[k] = (편집 거리, 시작 위치)
    let mut cost: Vec<(usize, usize)> = (0..=pj.len()).map(|k| (k, 0)).collect();
    let mut found: Vec<(usize, Hit)> = Vec::new();
    for j in 0..tj.len() {
        let mut diag = cost[0];
        cost[0] = (0, j + 1);
        for k in 1..=pj.len() {
            let up = cost[k];
            let sub = (diag.0 + usize::from(pj[k - 1] != tj[j]), diag.1);
            let best = [sub, (up.0 + 1, up.1), (cost[k - 1].0 + 1, cost[k - 1].1)];
            cost[k] = *best.iter().min_by_key(|c| c.0).unwrap();
            diag = up;
        }
        let (d, s) = cost[pj.len()];
        if d <= limit && s <= j {
            let h = Hit { s: at[s], e: at[j] + 1, q: 10 - d as i32 };
            match found.last_mut() {
                Some((pd, prev)) if h.s < prev.e => {
                    if d < *pd {
                        (*pd, *prev) = (d, h);
                    }
                }
                _ => found.push((d, h)),
            }
        }
    }
    out.extend(found.into_iter().map(|(_, h)| h));
}

fn find_word(text: &[char], exact: bool, doc: &Doc, relaxed: bool) -> Vec<Hit> {
    let t = &doc.text.chars;
    let mut out = Vec::new();
    if exact {
        find_literal(text, t, false, 40, &mut out);
        return out;
    }
    let term: String = text.iter().collect();
    let digits: Vec<char> = text.iter().copied().filter(char::is_ascii_digit).collect();
    if digits.len() >= 3 && text.iter().all(|c| c.is_ascii_digit() || matches!(c, '-' | ',')) {
        find_digits(&digits, t, &mut out);
    } else {
        // 짧은 낱말까지 띄어쓰기를 무시하면 '회의 사항'이 '의사'로 걸린다.
        find_literal(text, t, text.len() >= 3, 40, &mut out);
        for syn in dict().synonyms(&term) {
            find_literal(&lower(&syn), t, true, 20, &mut out);
        }
        if relaxed && out.is_empty() {
            find_composing(text, t, &mut out);
            if out.is_empty() {
                find_fuzzy(text, t, &mut out);
            }
        }
    }
    // 1000000 ↔ 100만원 처럼 표기가 다른 같은 금액
    if let Some(v) = parse_amount(&term).filter(|&v| v >= 1000) {
        let near = |x: u32| doc.text.pos.partition_point(|&p| p < x);
        out.extend(doc.info.amounts.iter().filter(|a| a.value == v).map(|a| Hit { s: near(a.s), e: near(a.e), q: 45 }));
    }
    out
}

// ─────────────────────────── 문서 평가 ───────────────────────────

/// 조건이 맞으면 찾은 위치(위치가 없는 조건이면 빈 목록), 아니면 None
fn eval(atom: &Atom, doc: &Doc, relaxed: bool) -> Option<Vec<Hit>> {
    let at = |s: u32, e: u32, q: i32| {
        let near = |x: u32| doc.text.pos.partition_point(|&p| p < x);
        Hit { s: near(s), e: near(e), q }
    };
    let some = |v: Vec<Hit>| (!v.is_empty()).then_some(v);
    match atom {
        Atom::Word { text, exact } => {
            let hits = find_word(text, *exact, doc, relaxed);
            if hits.is_empty() && !exact {
                // 2026-12-27 처럼 날짜를 그대로 입력하면 메모 날짜와도 비교한다.
                let term: String = text.iter().collect();
                if term.len() >= 7 && term.starts_with(|c: char| c.is_ascii_digit()) && term.contains('-')
                    && (doc.memo_date.starts_with(&term) || doc.created_at.starts_with(&term))
                {
                    return Some(vec![]);
                }
            }
            some(hits)
        }
        Atom::Title(p) => {
            let mut v = Vec::new();
            find_literal(p, &doc.text.chars[..doc.text.title_end], true, 40, &mut v);
            some(v)
        }
        Atom::Account { digits, bank, kind } => some(
            doc.info.accounts.iter()
                .filter(|a| match kind {
                    AccountKind::Any => true,
                    AccountKind::Postal => a.postal,
                    AccountKind::Other => !a.postal,
                })
                .filter(|a| {
                    if digits.is_empty() {
                        let b = a.bank.to_lowercase();
                        !b.is_empty() && (b.contains(bank.as_str()) || dict().synonyms(bank).contains(&b))
                    } else {
                        a.digits.contains(digits.as_str())
                    }
                })
                .map(|a| at(a.s, a.e, 50))
                .collect(),
        ),
        Atom::Customer(d) => some(
            doc.info.customers.iter()
                .filter(|c| digits_of(&c.raw).contains(d.as_str()))
                .map(|c| at(c.s, c.e, 50))
                .collect(),
        ),
        Atom::Amount { min, max } => some(
            doc.info.amounts.iter()
                .filter(|a| (*min..=*max).contains(&a.value))
                .map(|a| at(a.s, a.e, 45))
                .collect(),
        ),
        Atom::Date { from, to, created_only } => {
            let inside = |s: &str| {
                s.get(..10)
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                    .is_some_and(|d| *from <= d && d <= *to)
            };
            (inside(&doc.created_at) || (!created_only && inside(&doc.memo_date))).then(Vec::new)
        }
        Atom::Invalid => None,
    }
}

struct Match {
    score: i32,
    hits: Vec<Hit>,
}

fn eval_doc(q: &Query, doc: &Doc, relaxed: bool) -> Option<Match> {
    let (mut score, mut all) = (0, Vec::new());
    for c in &q.clauses {
        if c.negate {
            // 제외 조건은 넓게 해석하면 필요한 메모까지 숨기므로 항상 정확히 비교한다.
            if c.any_of.iter().any(|a| eval(a, doc, false).is_some()) {
                return None;
            }
            continue;
        }
        let mut matched = false;
        for a in &c.any_of {
            let Some(hits) = eval(a, doc, relaxed) else { continue };
            matched = true;
            let best = hits.iter().map(|h| h.q).max().unwrap_or(0);
            let in_title = hits.iter().any(|h| h.e <= doc.text.title_end);
            score += best + (hits.len().min(6) as i32) * 2 + if in_title { 30 } else { 0 };
            all.extend(hits);
        }
        if !matched {
            return None;
        }
    }
    Some(Match { score, hits: merge(all) })
}

fn merge(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by_key(|h| (h.s, std::cmp::Reverse(h.e)));
    let mut out: Vec<Hit> = Vec::new();
    for h in hits {
        match out.last_mut() {
            Some(p) if h.s < p.e => p.e = p.e.max(h.e),
            _ => out.push(h),
        }
    }
    out
}

// ─────────────────────────── 결과 ───────────────────────────

#[derive(Serialize, Debug, PartialEq)]
pub struct Segment {
    pub t: String,
    pub hit: bool,
}

#[derive(Serialize, Debug)]
pub struct Found {
    pub id: i64,
    pub sticky: bool,
    pub score: i32,
    pub count: usize,
    pub title: Vec<Segment>,
    pub snippet: Vec<Segment>,
}

#[derive(Serialize)]
pub struct Outcome {
    /// 앞에서부터 `limit`건
    pub items: Vec<Found>,
    pub total: usize,
    /// 정확한 결과가 없어 비슷한 결과를 보여 주는 중인지
    pub relaxed: bool,
    pub invalid: Vec<String>,
}

/// `source`는 (id, sticky)로 원문을 돌려준다. 결과 문장은 원문 그대로 보여 준다.
pub fn search<'a>(
    q: &Query,
    docs: impl Iterator<Item = &'a Doc> + Clone,
    by_date: bool,
    limit: usize,
    source: impl Fn(i64, bool) -> String,
) -> Outcome {
    let run = |relaxed: bool| -> Vec<(&Doc, Match)> {
        docs.clone().filter_map(|d| eval_doc(q, d, relaxed).map(|m| (d, m))).collect()
    };
    let mut found = run(false);
    let mut relaxed = false;
    if found.is_empty() && !q.is_empty() {
        found = run(true);
        relaxed = !found.is_empty();
    }
    found.sort_by(|(a, x), (b, y)| {
        let score = if by_date { std::cmp::Ordering::Equal } else { y.score.cmp(&x.score) };
        score.then_with(|| b.memo_date.cmp(&a.memo_date)).then(b.id.cmp(&a.id))
    });
    let total = found.len();
    let items = found
        .into_iter()
        .take(limit)
        .map(|(d, m)| {
            let text: Vec<char> = source(d.id, d.sticky).chars().collect();
            Found {
                id: d.id,
                sticky: d.sticky,
                score: m.score,
                count: m.hits.len(),
                title: title_segments(&text, d, &m.hits),
                snippet: snippet(&text, d, &m.hits),
            }
        })
        .collect();
    Outcome { items, total, relaxed, invalid: q.invalid.clone() }
}

fn segments(text: &[char], from: usize, to: usize, hits: &[Hit]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut i = from;
    let mut push = |a: usize, b: usize, hit: bool| {
        if a < b {
            let t: String = text[a..b].iter().map(|&c| if c.is_whitespace() { ' ' } else { c }).collect();
            out.push(Segment { t, hit });
        }
    };
    for h in hits.iter().filter(|h| h.e > from && h.s < to) {
        push(i, h.s.max(from), false);
        push(h.s.max(from), h.e.min(to), true);
        i = h.e.min(to);
    }
    push(i, to, false);
    out
}

fn title_segments(text: &[char], d: &Doc, hits: &[Hit]) -> Vec<Segment> {
    let from = text.iter().position(|c| !c.is_whitespace()).unwrap_or(0);
    segments(text, from, d.text.title_end.min(from + 80).max(from), hits)
}

/// 제목 아래 본문에서 처음 일치한 곳 주변. 멀리 떨어진 두 번째 일치도 이어 보여 준다.
fn snippet(text: &[char], d: &Doc, hits: &[Hit]) -> Vec<Segment> {
    let body = d.text.title_end;
    let mut out = Vec::new();
    let mut shown_to = 0;
    for h in hits.iter().filter(|h| h.s >= body) {
        if h.e <= shown_to {
            continue;
        }
        // 번호나 낱말 중간에서 시작하지 않도록 띄어쓰기 다음부터 보여 준다.
        let start = h.s.saturating_sub(20).max(body).max(shown_to);
        let space = (start > body).then(|| text[start..h.s.max(start)].iter().position(|c| c.is_whitespace())).flatten();
        let from = start + space.map_or(0, |p| p + 1);
        let to = (h.e + 40).min(text.len());
        if from > shown_to.max(body) {
            out.push(Segment { t: "… ".into(), hit: false });
        }
        out.extend(segments(text, from, to, hits));
        shown_to = to;
        if out.len() > 6 {
            break;
        }
    }
    if out.is_empty() {
        let from = text[body..].iter().position(|c| !c.is_whitespace()).map_or(text.len(), |p| body + p);
        out = segments(text, from, (from + 80).min(text.len()), &[]);
    }
    out
}

/// 열려 있는 메모 안에서 강조할 위치 (UTF-16)
pub fn find_ranges(q: &Query, text: &str) -> Vec<(u32, u32)> {
    let doc = Doc::new(0, false, text, "", "");
    let find = |relaxed: bool| {
        let atoms = q.clauses.iter().filter(|c| !c.negate).flat_map(|c| &c.any_of);
        merge(atoms.filter_map(|a| eval(a, &doc, relaxed)).flatten().collect())
    };
    let mut hits = find(false);
    if hits.is_empty() {
        hits = find(true);
    }
    hits.iter().map(|h| (doc.text.pos[h.s], doc.text.pos[h.e])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 27).unwrap() // 일요일
    }

    const NOTES: [(&str, &str); 7] = [
        ("김민수 보이스피싱 피해 접수\n국민은행 123456-04-123456 으로 3,000,000원 이체\n기거래 없음", "2026-12-27"),
        ("김민숙 상담\nKB 계좌 문의, 카뱅 3333-01-1234567", "2026-12-26"),
        ("대포통장 의심 건\n우체국 123456-12-654321, 고객번호 987654321\n금액 100만원", "2026-12-20"),
        ("회의 사항 정리\n국민연금 관련 안내", "2026-11-30"),
        ("신한은행 110-123-456789 세탁계좌\n입금 5백만원", "2026-12-01"),
        ("[[김민수]] 후속 조사\n정상처리", "2025-12-31"),
        ("Phishing URL 확인\nhttp://example.com", "2026-12-27"),
    ];

    fn docs() -> Vec<Doc> {
        NOTES.iter().enumerate()
            .map(|(i, (t, d))| Doc::new(i as i64, false, t, &format!("{d} 10:00:00"), &format!("{d} 10:00:00")))
            .collect()
    }
    fn run(q: &str) -> Outcome {
        let docs = docs();
        search(&Query::parse(q, today()), docs.iter(), false, 100, |id, _| NOTES[id as usize].0.to_string())
    }
    fn ids(q: &str) -> Vec<i64> {
        let mut v: Vec<i64> = run(q).items.iter().map(|f| f.id).collect();
        v.sort();
        v
    }

    #[test]
    fn words_are_anded_and_case_insensitive() {
        assert_eq!(ids("김민수 이체"), [0]);
        assert_eq!(ids("phishing"), [6]);
        assert_eq!(ids(""), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn similar_names_do_not_mix() {
        assert_eq!(ids("김민수"), [0, 5]);
        assert_eq!(ids("김민숙"), [1]);
        assert!(!run("김민수").relaxed);
    }

    #[test]
    fn exclude_or_phrase() {
        assert_eq!(ids("김민수 -이체"), [5]);
        assert_eq!(ids("대포통장|세탁계좌"), [2, 4]);
        assert_eq!(ids("대포통장 | 세탁계좌"), [2, 4]);
        assert_eq!(ids("\"피해 접수\""), [0]);
        assert!(ids("\"접수 피해\"").is_empty());
    }

    #[test]
    fn numbers_ignore_punctuation() {
        assert_eq!(ids("12345604123456"), [0]);
        assert_eq!(ids("123456-12"), [2]);
        assert_eq!(ids("110123"), [4]);
        assert_eq!(ids("3000000"), [0]);
    }

    #[test]
    fn same_amount_in_other_notation() {
        assert_eq!(ids("300만"), [0]);
        assert_eq!(ids("1000000"), [2]);
        assert_eq!(ids("금액:100만~300만"), [0, 2]);
        assert_eq!(ids("금액:>300만"), [4]);
        assert_eq!(ids("금액:~100만"), [2]);
    }

    #[test]
    fn choseong_and_mixed() {
        assert_eq!(ids("ㅂㅇㅅㅍㅅ"), [0]);
        assert_eq!(ids("김ㅁㅅ"), [0, 1, 5]);
        assert_eq!(ids("ㄱㄱㄹㅇㅇ"), [0]);
    }

    #[test]
    fn spacing_is_ignored_for_longer_words_only() {
        assert_eq!(ids("기거래없음"), [0]);
        assert_eq!(ids("의사"), Vec::<i64>::new());
    }

    #[test]
    fn abbreviations_expand_both_ways() {
        assert_eq!(ids("카카오뱅크"), [1]);
        assert_eq!(ids("국민은행"), [0, 1]);
        assert_eq!(ids("기거"), [0]);
    }

    #[test]
    fn half_typed_syllables_and_typos_only_as_fallback() {
        for q in ["보잇", "보이스피시", "사하", "보이스피씽", "세탁게좌", "대포통짱"] {
            let r = run(q);
            if q == "사하" {
                assert!(r.items.iter().all(|i| i.id == 3), "{q}");
                continue;
            }
            assert!(r.relaxed, "{q}");
            assert_eq!(r.items.len(), 1, "{q}");
        }
        assert!(ids("없는낱말").is_empty());
    }

    #[test]
    fn field_filters() {
        assert_eq!(ids("우체국:654321"), [2]);
        assert_eq!(ids("상대:신한"), [4]);
        assert_eq!(ids("상대:카뱅"), [1]);
        assert_eq!(ids("계좌:123456"), [0, 1, 2, 4]);
        assert_eq!(ids("고객:9876"), [2]);
        assert_eq!(ids("제목:상담"), [1]);
        assert_eq!(run("날짜:없는날").invalid, ["날짜:없는날"]);
        assert_eq!(ids("날짜: 김민숙"), [1]);
    }

    #[test]
    fn dates() {
        assert_eq!(ids("날짜:오늘"), [0, 6]);
        assert_eq!(ids("날짜:어제"), [1]);
        assert_eq!(ids("날짜:7일"), [0, 1, 6]);
        assert_eq!(ids("날짜:2026-11"), [3]);
        assert_eq!(ids("날짜:2026-12-01~2026-12-20"), [2, 4]);
        assert_eq!(ids("날짜:~2025"), [5]);
        assert_eq!(ids("날짜:20261220"), [2]);
        assert_eq!(ids("2026-12-20"), [2]);
        let (a, b) = parse_dates("이번주", today()).unwrap();
        assert_eq!((a.to_string(), b.to_string()), ("2026-12-21".into(), "2026-12-27".into()));
        let (a, b) = parse_dates("지난달", today()).unwrap();
        assert_eq!((a.to_string(), b.to_string()), ("2026-11-01".into(), "2026-11-30".into()));
    }

    #[test]
    fn title_hits_rank_first() {
        let r = run("김민수");
        assert_eq!(r.items[0].id, 0);
        assert!(r.items[0].title.iter().any(|s| s.hit && s.t == "김민수"));
    }

    #[test]
    fn snippet_shows_the_match() {
        let r = run("654321");
        assert!(r.items[0].snippet.iter().any(|s| s.hit && s.t == "654321"), "{:?}", r.items[0].snippet);
    }

    #[test]
    fn ranges_are_utf16() {
        let q = Query::parse("피해", today());
        assert_eq!(find_ranges(&q, "😀 사기피해\n피해"), [(5, 7), (8, 10)]);
    }

    #[test]
    fn odd_input_never_panics() {
        for q in ["\"", "-", "--", "|", "| |", "날짜:~", "금액:~", "계좌:", "a:b:c", "ㄱ", "ㅏ", "-\"", "::", "날짜:99999999999일", "😀"] {
            run(q);
            find_ranges(&Query::parse(q, today()), "😀 ㅏ 가\n\n");
        }
        find_ranges(&Query::parse("가나다", today()), "");
    }
}
