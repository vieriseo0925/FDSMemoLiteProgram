//! 뜻밖에 멈추면 이유를 기록하고 알린다. 콘솔이 없는 EXE라 그냥 두면 말없이 꺼진다.

use crate::dialog;
use fds_memo_core::log;

/// 멈춘 프로그램 대신 안내 창을 띄우라는 실행 인자
pub const NOTICE_ARG: &str = "--crash-notice";

pub fn watch() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        log::line(format!("오류: {info}"));
        // 배경 작업의 오류는 그 작업만 실패한다. 메인 스레드라면 프로그램이 끝난다.
        if std::thread::current().name() == Some("main") {
            notify();
        }
    }));
    #[cfg(windows)]
    os::watch();
}

/// 이 프로세스는 곧 끝나므로 안내는 새 프로세스에 맡긴다.
fn notify() {
    let msg = dialog::with_log("프로그램에 문제가 생겨 종료되었습니다. 저장된 메모는 그대로 있습니다.");
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg(NOTICE_ARG).arg(msg).spawn();
    }
}

/// 실행 환경. 다른 PC에서는 되는데 이 PC에서만 안 되는 이유를 찾는 데 쓴다.
pub fn log_environment() {
    #[cfg(windows)]
    {
        let v = windows_version::OsVersion::current();
        log::line(format!("Windows {}.{}.{}", v.major, v.minor, v.build));
    }
    match tauri::webview_version() {
        Ok(v) => log::line(format!("WebView2 {v}")),
        Err(e) => log::line(format!("WebView2 없음: {e}")),
    }
    for (k, v) in std::env::vars_os().filter(|(k, _)| k.to_string_lossy().to_uppercase().starts_with("WEBVIEW2_")) {
        log::line(format!("환경 변수 {}={}", k.to_string_lossy(), v.to_string_lossy()));
    }
}

#[cfg(windows)]
pub use os::{log_foreign_modules, watch_engine};

#[cfg(windows)]
mod os {
    use super::*;
    use std::ffi::c_void;
    use tauri::WebviewWindow;
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    use windows::Win32::System::ProcessStatus::K32EnumProcessModules;
    use windows::Win32::System::Threading::GetCurrentProcess;

    pub fn watch() {
        unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
    }

    /// 메모리 접근 위반 등. 어느 DLL에서 났는지 남기고, 나머지 처리는 Windows에 넘긴다.
    unsafe extern "system" fn on_exception(p: *const EXCEPTION_POINTERS) -> i32 {
        const CONTINUE_SEARCH: i32 = 0;
        if let Some(r) = unsafe { p.as_ref().and_then(|p| p.ExceptionRecord.as_ref()) } {
            let (name, offset) = module_at(r.ExceptionAddress);
            log::line(format!("비정상 종료: 코드 0x{:08X}, 위치 {name}+0x{offset:X}", r.ExceptionCode.0));
            log_foreign_modules();
            notify();
        }
        CONTINUE_SEARCH
    }

    fn file_name(m: HMODULE) -> String {
        let mut buf = [0u16; 1024];
        let n = unsafe { GetModuleFileNameW(Some(m), &mut buf) } as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    fn module_at(addr: *mut c_void) -> (String, usize) {
        let mut m = HMODULE::default();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        match unsafe { GetModuleHandleExW(flags, PCWSTR(addr as *const u16), &mut m) } {
            Ok(()) => (file_name(m), addr as usize - m.0 as usize),
            Err(_) => ("알 수 없음".into(), addr as usize),
        }
    }

    /// 이 프로그램에 끼어든 다른 회사의 DLL (보안 프로그램 등)
    pub fn log_foreign_modules() {
        let mut all = [HMODULE::default(); 1024];
        let mut bytes = 0;
        let size = std::mem::size_of::<HMODULE>();
        if !unsafe { K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), (all.len() * size) as u32, &mut bytes) }.as_bool() {
            return;
        }
        let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()).to_lowercase() + "\\";
        let count = (bytes as usize / size).min(all.len());
        // 첫 번째는 이 EXE다.
        let found: Vec<_> = all[..count].iter().skip(1).map(|&m| file_name(m)).filter(|f| {
            let f = f.to_lowercase();
            !f.starts_with(&windows) && !f.contains("\\microsoft\\edge")
        }).collect();
        log::line(format!("외부 DLL: {}", if found.is_empty() { "없음".into() } else { found.join(", ") }));
    }

    /// 화면 엔진(msedgewebview2.exe)이 꺼지면 기록한다. 본체가 꺼졌으면 창이 빈 채로 남으므로 알리고 끝낸다.
    pub fn watch_engine(window: &WebviewWindow) {
        let handle = tauri::Manager::app_handle(window).clone();
        let label = window.label().to_string();
        let result = window.with_webview(move |view| {
            let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let (mut kind, mut code) = (COREWEBVIEW2_PROCESS_FAILED_KIND::default(), 0);
                if let Some(a) = args {
                    unsafe { a.ProcessFailedKind(&mut kind)? };
                    if let Ok(a) = a.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                        unsafe { a.ExitCode(&mut code)? };
                    }
                }
                log::line(format!("화면 엔진이 멈춤: {label}, 종류 {}, 종료 코드 0x{code:X}", kind.0));
                if label == "main" && kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                    let handle = handle.clone();
                    std::thread::spawn(move || {
                        dialog::fatal(
                            "화면을 표시하는 Microsoft Edge WebView2가 꺼져 프로그램을 마칩니다. 저장된 메모는 그대로 있습니다.\n\
                             다시 실행해도 되풀이되면 보안 프로그램이 막고 있을 수 있습니다.",
                        );
                        handle.exit(1);
                    });
                }
                Ok(())
            }));
            let mut token = 0;
            let added = unsafe { view.controller().CoreWebView2().and_then(|c| c.add_ProcessFailed(&handler, &mut token)) };
            if let Err(e) = added {
                log::line(format!("화면 엔진을 지켜볼 수 없음: {e}"));
            }
        });
        if let Err(e) = result {
            log::line(format!("화면 엔진을 지켜볼 수 없음: {e}"));
        }
    }
}
