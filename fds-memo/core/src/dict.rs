//! 약어 사전과 키워드 규칙. `dict.json` 하나를 Rust와 화면(JS)이 함께 쓴다.

use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

pub const DICT_JSON: &str = include_str!("../dict.json");

#[derive(Deserialize)]
struct Raw {
    banks: Vec<(String, String)>,
    phrases: Vec<(String, String)>,
    keywords: Vec<(String, String)>,
}

pub struct Dict {
    /// (약어, 정식 명칭)
    pub banks: Vec<(String, String)>,
    pub phrases: Vec<(String, String)>,
    /// (패턴, 색조)
    pub keywords: Vec<(Regex, String)>,
}

pub fn dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| {
        let raw: Raw = serde_json::from_str(DICT_JSON).expect("dict.json 형식 오류");
        Dict {
            banks: raw.banks,
            phrases: raw.phrases,
            keywords: raw
                .keywords
                .into_iter()
                .map(|(p, tone)| (Regex::new(&p).expect("키워드 패턴 오류"), tone))
                .collect(),
        }
    })
}

impl Dict {
    /// 검색어를 같은 뜻의 다른 표기로 확장한다. (카뱅 → 카카오뱅크, 국민은행 → KB)
    pub fn synonyms(&self, term: &str) -> Vec<String> {
        let term = term.to_lowercase();
        let mut out: Vec<String> = Vec::new();
        let mut push = |s: &str| {
            let s = s.to_lowercase();
            if s != term && !out.contains(&s) {
                out.push(s);
            }
        };
        for (abbr, full) in self.banks.iter().chain(&self.phrases) {
            // 한 글자 약어(카·케·토)는 엉뚱한 단어까지 걸리므로 확장하지 않는다.
            if abbr.chars().count() < 2 {
                continue;
            }
            if abbr.to_lowercase() == term {
                push(full);
            }
        }
        let fulls: Vec<&String> = self
            .banks
            .iter()
            .filter(|(a, f)| f.to_lowercase() == term || (a.to_lowercase() == term && a.chars().count() > 1))
            .map(|(_, f)| f)
            .collect();
        for (abbr, full) in &self.banks {
            // '국민'처럼 정식 명칭의 앞부분인 약어는 '국민연금'까지 걸리므로 제외한다.
            if fulls.contains(&full) && abbr.chars().count() > 1 && !full.starts_with(abbr.as_str()) {
                push(abbr);
            }
        }
        out
    }
}
