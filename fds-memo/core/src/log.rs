//! 실행 기록. 프로그램이 꺼졌을 때 어디까지 갔는지 알 수 있게 단계마다 바로 파일에 남긴다.
//! 메모 내용과 계정 이름은 적지 않는다.

use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const FILE: &str = "FDS-LITE-Memo-log.txt";
const OLD: &str = "FDS-LITE-Memo-log-old.txt";
const LIMIT: u64 = 200_000;
/// 이 줄을 남긴 실행은 끝날 때 END를 남겨야 한다. (이미 떠 있는 창을 불러오기만 한 실행은 남기지 않는다)
const BEGIN: &str = "실행 준비";
const END: &str = "정상 종료";

static LOG: Mutex<Option<(PathBuf, File)>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<(PathBuf, File)>> {
    LOG.lock().unwrap_or_else(|e| e.into_inner())
}

/// `dir`에 기록한다. 쓸 수 없는 곳이면 임시 폴더에 기록한다.
pub fn init(dir: &Path) {
    *lock() = [dir.to_path_buf(), std::env::temp_dir()].into_iter().find_map(|d| {
        fs::create_dir_all(&d).ok()?;
        let path = d.join(FILE);
        if fs::metadata(&path).is_ok_and(|m| m.len() > LIMIT) {
            let _ = fs::rename(&path, d.join(OLD));
        }
        let mut f = OpenOptions::new().create(true).append(true).open(&path).ok()?;
        if f.metadata().is_ok_and(|m| m.len() == 0) {
            let _ = f.write_all("\u{feff}".as_bytes()); // 옛 메모장에서도 한글이 깨지지 않게
        }
        Some((path, f))
    });
}

pub fn path() -> Option<PathBuf> {
    lock().as_ref().map(|l| l.0.clone())
}

pub fn line(msg: impl Display) {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let msg = clean(&msg.to_string(), std::env::var("USERPROFILE").ok().as_deref());
    if let Some((_, f)) = lock().as_mut() {
        let _ = f.write_all(format!("{now} [{}] {msg}\r\n", std::process::id()).as_bytes());
    }
}

/// 한 줄로 만들고, 계정 이름이 든 경로와 오류 문구에 섞인 원문을 지운다.
fn clean(msg: &str, home: Option<&str>) -> String {
    let mut s = msg.split(['\r', '\n']).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" / ");
    if let Some(home) = home.filter(|h| h.len() > 3) {
        s = s.replace(home, "%USERPROFILE%");
    }
    // Rust의 글자 자르기 오류는 "... of `다루던 글`"처럼 원문을 보여 준다.
    if let Some(i) = s.find(" of `") {
        s.truncate(i);
    }
    s
}

/// 실행이 시작됐음을 남긴다. 지난 실행이 끝났다는 기록 없이 멈췄으면 그 마지막 줄도 옮겨 적는다.
pub fn begin() {
    let past = path().and_then(|p| fs::read_to_string(p).ok()).and_then(|t| unfinished(&t));
    line(BEGIN);
    if let Some(last) = past {
        line(format!("지난 실행이 종료 기록 없이 멈췄습니다 (강제 종료, PC 종료 포함). 마지막 기록: {last}"));
    }
}

pub fn end() {
    line(END);
}

fn unfinished(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.iter().rposition(|l| l.ends_with(BEGIN))?;
    let pid = &lines[from][lines[from].find('[')?..=lines[from].find(']')?];
    let run: Vec<_> = lines[from..].iter().filter(|l| l.contains(pid)).collect();
    (!run.iter().any(|l| l.ends_with(END))).then(|| run.last().map(|l| l.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 메모_내용과_계정_이름은_남기지_않는다() {
        let home = Some(r"C:\Users\홍길동");
        assert_eq!(clean("C:\\Users\\홍길동\\a.db\r\n열 수 없음\n", home), r"%USERPROFILE%\a.db / 열 수 없음");
        let msg = "panicked at a.rs:1:2:\nbyte index 1 is not a char boundary; it is inside '이' (bytes 0..3) of `이영희 대포통장`";
        assert_eq!(clean(msg, home), "panicked at a.rs:1:2: / byte index 1 is not a char boundary; it is inside '이' (bytes 0..3)");
    }

    #[test]
    fn 끝나지_않은_지난_실행을_찾는다() {
        let run = |pid: u32, rest: &str| format!("t [{pid}] 시작\nt [{pid}] {BEGIN}\nt [{pid}] {rest}\n");
        assert_eq!(unfinished(""), None);
        assert_eq!(unfinished(&run(7, END)), None);
        assert_eq!(unfinished(&run(7, "화면 만드는 중")), Some("t [7] 화면 만드는 중".into()));
        // 떠 있는 동안 한 번 더 실행한 것(9)은 끝나지 않은 실행이 아니다.
        assert_eq!(unfinished(&(run(7, "화면 표시됨") + "t [9] 시작\n" + "t [7] 정상 종료\n")), None);
        assert_eq!(unfinished(&(run(7, "멈춤") + &run(8, END))), None);
    }
}
