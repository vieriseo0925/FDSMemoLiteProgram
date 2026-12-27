//! Windows 기본 대화 상자

use std::path::PathBuf;
use tauri::WebviewWindow;

const TITLE: &str = "FDS LITE 메모";
const WEBVIEW2: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

#[cfg(windows)]
mod os {
    use super::*;
    use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

    pub fn error(msg: &str) {
        MessageDialog::new().set_level(MessageLevel::Error).set_title(TITLE).set_description(msg).show();
    }
    pub fn confirm(msg: &str) -> bool {
        let d = MessageDialog::new().set_title(TITLE).set_description(msg).set_buttons(MessageButtons::YesNo);
        d.show() == MessageDialogResult::Yes
    }
    pub fn pick_db(window: &WebviewWindow) -> Option<PathBuf> {
        FileDialog::new()
            .set_parent(window)
            .set_title("이전 버전의 lite_memo.db 선택")
            .add_filter("메모 파일 (*.db)", &["db"])
            .pick_file()
    }
    pub fn open(target: &str) -> std::io::Result<()> {
        std::process::Command::new("explorer").arg(target).spawn().map(drop)
    }
}

/// 개발용(리눅스). 배포 대상은 Windows뿐이다.
#[cfg(not(windows))]
mod os {
    use super::*;
    pub fn error(msg: &str) {
        eprintln!("{TITLE}: {msg}");
    }
    pub fn confirm(msg: &str) -> bool {
        error(msg);
        false
    }
    pub fn pick_db(_: &WebviewWindow) -> Option<PathBuf> {
        None
    }
    pub fn open(target: &str) -> std::io::Result<()> {
        std::process::Command::new("xdg-open").arg(target).spawn().map(drop)
    }
}

pub use os::{error, open, pick_db};

pub fn webview_missing() {
    let msg = "화면을 표시하는 데 필요한 Microsoft Edge WebView2가 이 PC에 없습니다.\n\
               (Windows 11과 최신 Windows 10에는 기본으로 들어 있습니다)\n\n\
               Microsoft에서 설치 파일을 내려받을까요? 설치한 뒤 다시 실행해 주세요.";
    if os::confirm(msg) {
        let _ = open(WEBVIEW2);
    }
}
