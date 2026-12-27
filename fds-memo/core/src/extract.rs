//! 메모 본문에서 계좌번호·금액·고객번호·키워드·[[링크]]를 찾아낸다.
//!
//! 모든 위치(`s`, `e`)는 화면(JS)에서 바로 쓸 수 있도록 UTF-16 단위다.

use crate::dict::dict;
use chrono::NaiveDate;
use regex::Regex;
use serde::Serialize;
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Keyword {
    pub s: u32,
    pub e: u32,
    pub label: String,
    pub tone: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Account {
    pub s: u32,
    pub e: u32,
    pub raw: String,
    pub digits: String,
    /// 앞뒤 문맥에서 알아낸 금융기관 (모르면 빈 문자열)
    pub bank: String,
    pub postal: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Amount {
    pub s: u32,
    pub e: u32,
    pub raw: String,
    pub value: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Piece {
    pub s: u32,
    pub e: u32,
    pub raw: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Analysis {
    pub keywords: Vec<Keyword>,
    pub accounts: Vec<Account>,
    pub customers: Vec<Piece>,
    pub phones: Vec<Piece>,
    pub amounts: Vec<Amount>,
    pub links: Vec<Piece>,
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
re!(CUSTOMER, r"(?i)(?:고객\s*(?:번호|no\.?)|CIF)\s*[:：]?\s*([0-9][0-9\-]{3,19})");
re!(PHONE, r"^(?:01[016789]-?\d{3,4}-?\d{4}|0(?:2|[3-6][1-5]|70|505)-\d{3,4}-\d{4})$");
re!(NUMBER, r"\d(?:[\d\-]*\d)?");
re!(POSTAL_OLD, r"^\d{6}-\d{2}-\d{6}$");
re!(POSTAL_NEW, r"^\d{3}-\d{2}-\d{7}$");
re!(RESIDENT, r"^\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])-[0-9]\d{6}$");
re!(LINK, r"\[\[([^\[\]\n]+)\]\]");
re!(AMOUNT_PART, r"^(\d[\d,]*(?:\.\d+)?)[ ]?(천|백|십)?(억|만)?");
re!(COMMA_GROUPED, r"^\d{1,3}(?:,\d{3})+$");

pub fn digits_of(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// 바이트 위치 → UTF-16 위치
struct Pos(Vec<u32>);

impl Pos {
    fn new(text: &str) -> Self {
        let mut v = vec![0u32; text.len() + 1];
        let mut n = 0;
        for (i, c) in text.char_indices() {
            v[i] = n;
            n += c.len_utf16() as u32;
        }
        v[text.len()] = n;
        Pos(v)
    }
    fn of(&self, r: &Range<usize>) -> (u32, u32) {
        (self.0[r.start], self.0[r.end])
    }
}

pub fn analyze(text: &str) -> Analysis {
    let pos = Pos::new(text);
    let mut out = Analysis::default();
    let piece = |r: Range<usize>, raw: &str| {
        let (s, e) = pos.of(&r);
        Piece { s, e, raw: raw.to_string() }
    };

    for (re, tone) in &dict().keywords {
        for m in re.find_iter(text) {
            // 링크로 적은 다른 메모의 제목은 이 메모의 키워드가 아니다.
            if LINK.find_iter(text).any(|l| overlaps(&l.range(), &m.range())) {
                continue;
            }
            let (s, e) = pos.of(&m.range());
            out.keywords.push(Keyword { s, e, label: m.as_str().to_string(), tone: tone.clone() });
        }
    }
    out.keywords.sort_by_key(|k| k.s);

    for c in LINK.captures_iter(text) {
        let target = c[1].trim();
        if !target.is_empty() {
            out.links.push(piece(c.get(0).unwrap().range(), target));
        }
    }

    // 고객번호 → 전화번호 → 계좌 → 금액 순으로 확정하고, 이미 쓰인 자리는 건너뛴다.
    let mut used: Vec<Range<usize>> = Vec::new();
    for c in CUSTOMER.captures_iter(text) {
        let m = c.get(1).unwrap();
        let raw = m.as_str().trim_end_matches('-');
        let r = m.start()..m.start() + raw.len();
        out.customers.push(piece(r.clone(), raw));
        used.push(r);
    }

    for m in NUMBER.find_iter(text) {
        let (r, raw) = (m.range(), m.as_str());
        if used.iter().any(|u| overlaps(u, &r)) {
            continue;
        }
        let before = text[..r.start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphabetic() || c == ',' || c == '.') {
            continue;
        }
        if PHONE.is_match(raw) {
            out.phones.push(piece(r.clone(), raw));
            used.push(r);
            continue;
        }
        let digits = digits_of(raw);
        if !(10..=16).contains(&digits.len())
            || raw.contains("--")
            || RESIDENT.is_match(raw)
            || is_timestamp(raw)
            || is_money_tail(&text[r.end..])
        {
            continue;
        }
        let bank = bank_near(text, &r);
        let postal_shape = POSTAL_OLD.is_match(raw) || POSTAL_NEW.is_match(raw);
        let postal = bank == "우체국" || (bank.is_empty() && postal_shape);
        let (s, e) = pos.of(&r);
        out.accounts.push(Account {
            s,
            e,
            raw: raw.to_string(),
            digits,
            bank: if postal { "우체국".into() } else { bank },
            postal,
        });
        used.push(r);
    }

    let mut i = 0;
    while let Some(m) = NUMBER.find_at(text, i) {
        i = m.end();
        if used.iter().any(|u| overlaps(u, &m.range())) {
            continue;
        }
        let before = text[..m.start()].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ',' | '.')) {
            continue;
        }
        if let Some((len, value)) = read_amount(&text[m.start()..]) {
            let r = m.start()..m.start() + len;
            let (s, e) = pos.of(&r);
            out.amounts.push(Amount { s, e, raw: text[r.clone()].to_string(), value });
            i = r.end;
        }
    }
    out
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn is_money_tail(rest: &str) -> bool {
    let rest = rest.trim_start_matches(' ');
    ["원", "만", "억", "천만", "백만"].iter().any(|u| rest.starts_with(u))
}

/// 20261227143000 같은 일시 표기는 계좌로 보지 않는다.
fn is_timestamp(raw: &str) -> bool {
    matches!(raw.len(), 12 | 14)
        && raw.bytes().all(|b| b.is_ascii_digit())
        && (raw.starts_with("20") || raw.starts_with("19"))
        && NaiveDate::parse_from_str(&raw[..8], "%Y%m%d").is_ok()
        && &raw[8..10] < "24"
        && &raw[10..12] < "60"
}

/// 번호 바로 앞(같은 줄, 직전 번호 이후 15자) 또는 바로 뒤에 적힌 금융기관 이름
fn bank_near(text: &str, r: &Range<usize>) -> String {
    let line = text[..r.start].rsplit('\n').next().unwrap_or("");
    let line = line.rsplit(|c: char| c.is_ascii_digit()).next().unwrap_or("");
    let skip = line.chars().count().saturating_sub(15);
    let before = line.chars().skip(skip).collect::<String>().to_lowercase();

    let names = || {
        dict().banks.iter().filter(|(a, _)| a.chars().count() > 1).flat_map(|(abbr, full)| {
            [(abbr.to_lowercase(), full), (full.to_lowercase(), full)]
        })
    };
    if let Some((_, _, full)) = names()
        .filter_map(|(n, full)| before.rfind(&n).map(|p| (p, n.len(), full)))
        .max_by_key(|&(p, len, _)| (p, len))
    {
        return full.clone();
    }
    let after = text[r.end..].trim_start_matches([' ', '(', '[', '/']).to_lowercase();
    names()
        .filter(|(n, _)| after.starts_with(n.as_str()))
        .max_by_key(|(n, _)| n.len())
        .map(|(_, full)| full.clone())
        .unwrap_or_default()
}

/// 문자열 앞부분을 금액으로 읽는다. (길이, 원 단위 값)
/// "1,200,000원", "300만원", "1억 5천만원", "4천8백만원", "50만" 등을 인식한다.
fn read_amount(s: &str) -> Option<(usize, u64)> {
    let scale = |u: &str| match u {
        "억" => 1e8,
        "만" => 1e4,
        "천" => 1e3,
        "백" => 1e2,
        "십" => 1e1,
        _ => 1.0,
    };
    // total: 억·만까지 끝난 값, part: 아직 만·억이 붙지 않은 앞부분 (4천8백 → 4800)
    let (mut len, mut total, mut part) = (0usize, 0f64, 0f64);
    let (mut last_big, mut last_small) = (f64::MAX, f64::MAX);
    let (mut has_big, mut grouped) = (false, false);
    loop {
        let rest = &s[len..];
        let gap = usize::from(len > 0 && rest.starts_with(' '));
        let Some(c) = AMOUNT_PART.captures(&rest[gap..]) else { break };
        let num = c[1].trim_end_matches(',');
        let small = scale(c.get(2).map_or("", |m| m.as_str()));
        let big = scale(c.get(3).map_or("", |m| m.as_str()));
        let bare = small == 1.0 && big == 1.0;
        let end = len + gap + if bare { num.len() } else { c.get(0)?.end() };
        // 단위는 점점 작아져야 하고, 단위 없는 숫자는 '원'이 붙어야 앞과 이어진다.
        if len > 0 && (small >= last_small || big >= last_big || (bare && !s[end..].starts_with('원'))) {
            break;
        }
        part += num.replace(',', "").parse::<f64>().ok()? * small;
        grouped = len == 0 && bare && COMMA_GROUPED.is_match(num);
        last_small = small;
        len = end;
        if big > 1.0 {
            total += part * big;
            (part, last_big, last_small, has_big) = (0.0, big, f64::MAX, true);
        } else if bare {
            break;
        }
    }
    if len == 0 {
        return None;
    }
    let tail = &s[len..];
    let won = tail.trim_start_matches(' ');
    if last_big == 1e8 && part > 0.0 && !won.starts_with('원') {
        (total, part) = (total + part * 1e4, 0.0); // "1억 5천"은 1억 5천만
    }
    total += part;
    if won.starts_with('원') {
        len = s.len() - won.len() + '원'.len_utf8();
    } else if part > 0.0 && !grouped
        || tail.starts_with(['건', '명', '개', '번', '회', '차', '일', '년', '월'])
        || !(has_big || grouped)
    {
        return None;
    }
    (1.0..1e16).contains(&total).then_some((len, total.round() as u64))
}

/// 검색어·필터에 쓰는 금액 해석. "100만", "1,000,000", "5천만원"
pub fn parse_amount(s: &str) -> Option<u64> {
    let s = s.trim();
    let won = if s.ends_with('원') { s.to_string() } else { format!("{s}원") };
    match read_amount(&won) {
        Some((len, v)) if len == won.len() => Some(v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts(t: &str) -> Vec<(String, String, bool)> {
        analyze(t).accounts.into_iter().map(|a| (a.raw, a.bank, a.postal)).collect()
    }
    fn amounts(t: &str) -> Vec<(String, u64)> {
        analyze(t).amounts.into_iter().map(|a| (a.raw, a.value)).collect()
    }

    #[test]
    fn postal_accounts_even_when_particles_follow() {
        assert_eq!(
            accounts("계좌 123456-12-123456으로 입금, 014-02-1234567입니다"),
            [("123456-12-123456".into(), "우체국".into(), true),
             ("014-02-1234567".into(), "우체국".into(), true)]
        );
        assert!(accounts("우체국 12345612123456")[0].2);
    }

    #[test]
    fn bank_name_is_taken_from_context() {
        assert_eq!(accounts("국민 123456-04-123456 홍길동")[0].1, "국민은행");
        assert_eq!(accounts("신한은행 김철수 110-123-456789")[0].1, "신한은행");
        assert_eq!(accounts("3333-01-1234567 (카카오뱅크)")[0].1, "카카오뱅크");
        let two = accounts("KB 123456-04-123456 → 110-123-456789");
        assert_eq!((two[0].1.as_str(), two[1].1.as_str()), ("국민은행", ""));
    }

    #[test]
    fn numbers_that_are_not_accounts() {
        assert!(accounts("010-1234-5678 / 01012345678 / 02-123-4567").is_empty());
        assert!(accounts("900101-1234567").is_empty());
        assert!(accounts("20261227143000 거래").is_empty());
        assert!(accounts("10000000000원").is_empty());
        assert!(accounts("고객번호 1234567890").is_empty());
        assert_eq!(analyze("고객번호: 1234567890입니다").customers[0].raw, "1234567890");
        assert_eq!(analyze("연락처 010-1234-5678").phones[0].raw, "010-1234-5678");
    }

    #[test]
    fn amounts_in_every_notation() {
        assert_eq!(amounts("1,200,000원 이체"), [("1,200,000원".into(), 1_200_000)]);
        assert_eq!(amounts("300만원"), [("300만원".into(), 3_000_000)]);
        assert_eq!(amounts("1억 5천만원 피해"), [("1억 5천만원".into(), 150_000_000)]);
        assert_eq!(amounts("5만 3,000원"), [("5만 3,000원".into(), 53_000)]);
        assert_eq!(amounts("1.5억"), [("1.5억".into(), 150_000_000)]);
        assert_eq!(amounts("합계 4천8백만원"), [("4천8백만원".into(), 48_000_000)]);
        assert_eq!(amounts("10만 5천원"), [("10만 5천원".into(), 105_000)]);
        assert_eq!(amounts("2억 3천5백만"), [("2억 3천5백만".into(), 235_000_000)]);
        assert_eq!(amounts("3천원"), [("3천원".into(), 3_000)]);
        assert_eq!(amounts("1억 5천 피해"), [("1억 5천".into(), 150_000_000)]);
        assert!(amounts("3천 건, 5백 명").is_empty());
        assert_eq!(amounts("300만 500만 두 번"), [("300만".into(), 3_000_000), ("500만".into(), 5_000_000)]);
        assert!(amounts("3만건, 2026년, 12월 27일, 1234").is_empty());
        assert!(amounts("110-123-456789").is_empty());
        assert_eq!(parse_amount("100만"), Some(1_000_000));
        assert_eq!(parse_amount("1000000"), Some(1_000_000));
        assert_eq!(parse_amount("abc"), None);
    }

    #[test]
    fn offsets_are_utf16() {
        let a = analyze("😀 사기피해 [[홍길동]]");
        assert_eq!((a.keywords[0].s, a.keywords[0].e), (3, 7));
        assert_eq!((a.links[0].s, a.links[0].raw.as_str()), (8, "홍길동"));
    }

    #[test]
    fn keywords_with_spacing() {
        let a = analyze("기거래  없음, 정상처리");
        assert_eq!(a.keywords.iter().map(|k| k.tone.as_str()).collect::<Vec<_>>(), ["blue", "green"]);
        assert!(analyze("[[이서준 대포통장]] 참고").keywords.is_empty());
    }
}
