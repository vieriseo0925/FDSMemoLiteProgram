//! FDS LITE 메모 - 창 관리. 데이터 처리는 모두 fds-memo-core에 있다.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash;
mod dialog;

use fds_memo_core::{
    api,
    clock::Clock,
    db::{Error, StickyPatch, Store},
    legacy, log,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{
    window::Color, AppHandle, Emitter, Manager, PhysicalPosition, State, Theme, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

const APP_DIR: &str = "FDS LITE Memo";
const DB_FILE: &str = "fds_memo.db";
/// ui/base.css의 --paper와 같은 색
const DARK: Color = Color(0x1d, 0x20, 0x25, 255);
const LIGHT: Color = Color(255, 255, 255, 255);

struct App {
    store: Arc<Store>,
    /// 첫 화면에 보여 줄 안내 (기존 메모를 가져온 결과)
    notice: Mutex<Option<String>>,
    /// 기본 폴더로 화면을 만들지 못했을 때 대신 쓰는 WebView2 폴더
    spare: OnceLock<PathBuf>,
    quitting: AtomicBool,
    flushed: AtomicUsize,
}

type Res<T> = Result<T, String>;
fn text<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ─────────────── 화면에서 부르는 명령 ───────────────

#[tauri::command(async)]
fn api(app: State<App>, cmd: String, args: Value) -> Res<Value> {
    // 처리하다 멈추면 화면이 답을 영영 기다리므로 오류로 바꿔 돌려준다. (이유는 기록에 남는다)
    let run = std::panic::AssertUnwindSafe(|| api::dispatch(&app.store, &cmd, &args));
    std::panic::catch_unwind(run).unwrap_or_else(|_| {
        log::line(format!("명령 '{cmd}'을(를) 처리하지 못함"));
        Err(Error("프로그램 내부 오류입니다.".into()))
    }).map_err(text)
}

/// 화면(JavaScript)에서 난 오류를 기록한다.
#[tauri::command(async)]
fn win_log(window: WebviewWindow, msg: String) {
    log::line(format!("화면 오류({}): {}", window.label(), msg.chars().take(300).collect::<String>()));
}

/// 화면이 준비되면 창을 보여 주고 열려 있던 포스트잇을 되살린다.
#[tauri::command(async)]
fn win_ready(handle: AppHandle, app: State<App>, window: WebviewWindow) -> Res<()> {
    window.show().map_err(text)?;
    log::line("화면 표시됨");
    #[cfg(windows)]
    crash::log_foreign_modules();
    if let Some(msg) = app.notice.lock().unwrap().take() {
        let _ = window.emit("notice", msg);
    }
    for s in app.store.stickies().map_err(text)?.into_iter().filter(|s| s.is_open) {
        if let Err(e) = open_sticky(&handle, &app.store, s.id, false) {
            log::line(format!("포스트잇 {}을(를) 열지 못함: {e}", s.id));
        }
    }
    window.set_focus().map_err(text)?;
    raise_stickies(&handle, &app.store);
    Ok(())
}

#[tauri::command(async)]
fn win_theme(window: WebviewWindow, mode: String, dark: bool) -> Res<()> {
    // 창 크기를 바꿀 때 잠깐 드러나는 바탕도 화면과 같은 색으로 둔다.
    window.set_background_color(Some(if dark { DARK } else { LIGHT })).map_err(text)?;
    let theme = match mode.as_str() {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    };
    window.set_theme(theme).map_err(text)
}

#[tauri::command(async)]
fn win_open_folder(app: State<App>) -> Res<()> {
    let dir = app.store.path.parent().unwrap_or(Path::new("."));
    dialog::open(&dir.to_string_lossy()).map_err(text)
}

#[tauri::command(async)]
fn win_pick_legacy(window: WebviewWindow) -> Option<String> {
    dialog::pick_db(&window).map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command(async)]
fn win_open_memo(handle: AppHandle, id: i64) {
    show_main(&handle);
    let _ = handle.emit_to("main", "open-memo", id);
}

/// 종료 직전, 각 창이 밀린 내용을 저장했다고 알린다.
#[tauri::command(async)]
fn win_flushed(app: State<App>) {
    app.flushed.fetch_add(1, SeqCst);
}

#[tauri::command(async)]
fn sticky_open(handle: AppHandle, app: State<App>, id: i64) -> Res<()> {
    open_sticky(&handle, &app.store, id, true)
}

#[tauri::command(async)]
fn sticky_close(handle: AppHandle, app: State<App>, id: i64) -> Res<()> {
    if let Some(w) = handle.get_webview_window(&sticky_label(id)) {
        save_sticky_place(&w, &app.store, id);
        w.destroy().map_err(text)?;
    }
    set_open(&app.store, id, false)
}

#[tauri::command(async)]
fn sticky_on_top(window: WebviewWindow, app: State<App>, id: i64, on_top: bool) -> Res<()> {
    window.set_always_on_top(on_top || all_on_top(&app.store)).map_err(text)?;
    app.store.update_sticky(id, &StickyPatch { on_top: Some(on_top), ..Default::default() }).map_err(text)
}

/// 메모장 '항상 위'. 포스트잇이 메모장에 가려지지 않도록 함께 올린다. (설정은 화면이 먼저 저장한다)
#[tauri::command(async)]
fn win_on_top(handle: AppHandle, app: State<App>, on_top: bool) -> Res<()> {
    if let Some(w) = handle.get_webview_window("main") {
        w.set_always_on_top(on_top).map_err(text)?;
    }
    for s in app.store.stickies().map_err(text)? {
        if let Some(w) = handle.get_webview_window(&sticky_label(s.id)) {
            w.set_always_on_top(on_top || s.on_top).map_err(text)?;
        }
    }
    Ok(())
}
fn all_on_top(store: &Store) -> bool {
    store.settings().is_ok_and(|s| s.get("always_on_top").is_some_and(|v| v == "1"))
}

// ─────────────── 포스트잇 창 ───────────────

fn sticky_label(id: i64) -> String {
    format!("sticky-{id}")
}
fn sticky_id(label: &str) -> Option<i64> {
    label.strip_prefix("sticky-")?.parse().ok()
}
fn set_open(store: &Store, id: i64, open: bool) -> Res<()> {
    store.update_sticky(id, &StickyPatch { is_open: Some(open), ..Default::default() }).map_err(text)
}

fn open_sticky(handle: &AppHandle, store: &Store, id: i64, focus: bool) -> Res<()> {
    if let Some(w) = handle.get_webview_window(&sticky_label(id)) {
        let _ = w.unminimize();
        return w.set_focus().map_err(text);
    }
    let s = store.sticky(id).map_err(text)?;
    let url = WebviewUrl::App(format!("sticky.html?id={id}").into());
    let w = window_builder(handle, &sticky_label(id), url)
        .title("포스트잇")
        .decorations(false)
        .shadow(true)
        .skip_taskbar(true)
        .always_on_top(s.on_top || all_on_top(store))
        .inner_size(s.w as f64, s.h as f64)
        .min_inner_size(180.0, 130.0)
        .visible(false)
        .build()
        .map_err(text)?;
    let saved = s.x.zip(s.y).filter(|&p| on_screen(&w, p));
    let place = saved.or_else(|| {
        // 처음 여는 포스트잇은 메인 창 오른쪽 위에 조금씩 어긋나게 놓는다.
        let main = handle.get_webview_window("main")?;
        let (p, size) = (main.outer_position().ok()?, main.outer_size().ok()?);
        let k = w.scale_factor().unwrap_or(1.0);
        let step = (id % 8) as i32 * (28.0 * k) as i32;
        let p = (p.x + size.width as i32 - (320.0 * k) as i32 - step, p.y + (150.0 * k) as i32 + step);
        on_screen(&w, p).then_some(p)
    });
    if let Some((x, y)) = place {
        w.set_position(PhysicalPosition::new(x, y)).map_err(text)?;
    }
    w.show().map_err(text)?;
    if focus {
        let _ = w.set_focus();
    }
    set_open(store, id, true)
}

/// 포스트잇은 작업 표시줄에 없으므로, 메인 창 뒤에 가려진 채 시작하지 않게 앞으로 올린다. (포커스는 그대로)
fn raise_stickies(handle: &AppHandle, store: &Store) {
    for s in store.stickies().unwrap_or_default().iter().filter(|s| !s.on_top) {
        if let Some(w) = handle.get_webview_window(&sticky_label(s.id)) {
            let _ = w.set_always_on_top(true);
            let _ = w.set_always_on_top(all_on_top(store));
        }
    }
}

/// 저장된 위치가 지금 연결된 모니터 안인지 (모니터를 뺐을 때 창이 사라지지 않게 한다)
fn on_screen(w: &WebviewWindow, (x, y): (i32, i32)) -> bool {
    w.available_monitors().unwrap_or_default().iter().any(|m| {
        let (p, s) = (m.position(), m.size());
        (p.x - 60..p.x + s.width as i32 - 60).contains(&x) && (p.y..p.y + s.height as i32 - 40).contains(&y)
    })
}

fn save_sticky_place(w: &WebviewWindow, store: &Store, id: i64) {
    if w.is_minimized().unwrap_or(true) {
        return;
    }
    if let (Ok(p), Ok(s), Ok(k)) = (w.outer_position(), w.inner_size(), w.scale_factor()) {
        let s = s.to_logical::<f64>(k);
        let _ = store.move_sticky(id, p.x, p.y, s.width.round() as i32, s.height.round() as i32);
    }
}

// ─────────────── 메인 창 ───────────────

fn show_main(handle: &AppHandle) {
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 모든 창에 공통인 설정. 화면 파일을 읽기 전부터 오류를 기록한다.
fn window_builder<'a>(handle: &'a AppHandle, label: &str, url: WebviewUrl) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    const REPORT: &str = "{ const send = (msg) => window.__TAURI_INTERNALS__.invoke('win_log', { msg: String(msg) }).catch(() => {});
        addEventListener('error', (e) => send(`${e.message} (${e.filename}:${e.lineno})`));
        addEventListener('unhandledrejection', (e) => send(e.reason?.stack ?? e.reason)); }";
    let b = WebviewWindowBuilder::new(handle, label, url).initialization_script(REPORT);
    match handle.state::<App>().spare.get() {
        Some(dir) => b.data_directory(dir.clone()),
        None => b,
    }
}

fn create_main(handle: &AppHandle, store: &Store) -> tauri::Result<()> {
    let w = window_builder(handle, "main", WebviewUrl::App("index.html".into()))
        .title("FDS LITE 메모")
        .inner_size(1280.0, 820.0)
        .min_inner_size(860.0, 560.0)
        .always_on_top(all_on_top(store))
        .center()
        .prevent_overflow()
        .visible(false)
        .build()?;
    let place = store.settings().ok().and_then(|s| serde_json::from_str::<Value>(s.get("window")?).ok());
    if let Some(p) = place {
        let n = |k: &str| p[k].as_i64().unwrap_or(0) as i32;
        if n("w") > 0 && on_screen(&w, (n("x"), n("y"))) {
            w.set_position(PhysicalPosition::new(n("x"), n("y")))?;
            w.set_size(tauri::PhysicalSize::new(n("w") as u32, n("h") as u32))?;
            fit_screen(&w)?;
        }
        if p["max"] == true {
            w.maximize()?;
        }
    }
    #[cfg(windows)]
    crash::watch_engine(&w);
    Ok(())
}

/// 메인 창을 만든다. WebView2 폴더가 망가졌거나 쓸 수 없으면 새 폴더로 한 번 더 해 본다.
/// (메모와 설정은 DB에 있으므로 폴더가 바뀌어도 잃는 것이 없다)
fn open_main(handle: &AppHandle, store: &Store) -> tauri::Result<()> {
    log::line("화면 만드는 중");
    let Err(first) = create_main(handle, store) else { return Ok(()) };
    log::line(format!("화면을 만들지 못함: {first}"));
    log::line("새 WebView2 폴더로 다시 만드는 중");
    let _ = handle.state::<App>().spare.set(store.path.with_file_name("WebView2"));
    create_main(handle, store)
}

/// 화면 엔진이 막혀 답이 없으면 프로그램이 보이지 않는 채로 남는다. 그럴 때 알린다.
fn watch_start() -> Arc<AtomicBool> {
    let made = Arc::new(AtomicBool::new(false));
    let done = made.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(25));
        if done.load(SeqCst) {
            return;
        }
        log::line("화면 엔진이 25초째 응답하지 않음");
        let msg = "화면을 준비하는 데 오래 걸리고 있습니다. 계속 기다릴까요?\n\n\
                   여러 번 되풀이되면 보안 프로그램이 Microsoft Edge WebView2(msedgewebview2.exe)를 막고 있을 수 있습니다.";
        if !dialog::confirm(&dialog::with_log(msg)) {
            log::line("기다리지 않고 종료함");
            std::process::exit(1);
        }
    });
    made
}

/// 해상도나 배율이 바뀌었어도 창이 화면(작업 표시줄 제외)을 벗어나지 않게 줄이고 옮긴다.
fn fit_screen(w: &WebviewWindow) -> tauri::Result<()> {
    let Some(m) = w.current_monitor()? else { return Ok(()) };
    let (area, pos, outer, inner) = (*m.work_area(), w.outer_position()?, w.outer_size()?, w.inner_size()?);
    let (dw, dh) = (outer.width.saturating_sub(area.size.width), outer.height.saturating_sub(area.size.height));
    if dw + dh > 0 {
        w.set_size(tauri::PhysicalSize::new(inner.width - dw, inner.height - dh))?;
    }
    let right = area.position.x + (area.size.width - (outer.width - dw)) as i32;
    let bottom = area.position.y + (area.size.height - (outer.height - dh)) as i32;
    let to = PhysicalPosition::new(pos.x.clamp(area.position.x, right), pos.y.clamp(area.position.y, bottom));
    if to != pos {
        w.set_position(to)?;
    }
    Ok(())
}

fn save_main_place(w: &WebviewWindow, store: &Store) {
    if w.is_minimized().unwrap_or(true) {
        return;
    }
    let max = w.is_maximized().unwrap_or(false);
    let mut v = json!({ "max": max });
    if let (false, Ok(p), Ok(s)) = (max, w.outer_position(), w.inner_size()) {
        v = json!({ "x": p.x, "y": p.y, "w": s.width, "h": s.height, "max": false });
    }
    let _ = store.set_setting("window", &v.to_string());
}

/// 모든 창이 저장을 마칠 때까지(최대 2초) 기다렸다가 끝낸다.
fn quit(handle: &AppHandle) {
    let app = handle.state::<App>();
    if app.quitting.swap(true, SeqCst) {
        return;
    }
    let handle = handle.clone();
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        let windows = handle.webview_windows();
        let _ = handle.emit("flush", ());
        let start = Instant::now();
        while app.flushed.load(SeqCst) < windows.len() && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(15));
        }
        for (label, w) in &windows {
            match sticky_id(label) {
                Some(id) => save_sticky_place(w, &app.store, id),
                None => save_main_place(w, &app.store),
            }
        }
        log::end();
        handle.exit(0);
    });
}

// ─────────────── 시작 ───────────────

/// EXE 옆에 fds_memo.db가 있으면 그 파일을(휴대용), 없으면 사용자 폴더의 파일을 쓴다.
fn db_path(exe_dir: &Path) -> PathBuf {
    let portable = exe_dir.join(DB_FILE);
    if portable.exists() {
        return portable;
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))
    });
    base.unwrap_or_else(|| exe_dir.to_path_buf()).join(APP_DIR).join(DB_FILE)
}

/// 처음 실행할 때 EXE 근처에 이전 버전(파이썬)의 메모가 있으면 가져온다.
fn import_nearby(store: &Store, exe_dir: &Path) -> Option<String> {
    if !store.is_new {
        return None;
    }
    let near = [exe_dir.join("data"), exe_dir.join("../data"), exe_dir.to_path_buf()];
    let old = near.iter().map(|d| d.join("lite_memo.db")).find(|p| p.exists())?;
    log::line("이전 버전의 메모 가져오는 중");
    Some(match legacy::import(store, &old) {
        Ok(r) if r.memos + r.stickies == 0 => return None,
        Ok(r) => format!("이전 버전의 메모 {}건, 포스트잇 {}개를 가져왔습니다.", r.memos, r.stickies),
        Err(e) => format!("이전 버전의 메모를 가져오지 못했습니다: {e}"),
    })
}

/// 표준시 동기화와 하루 한 번 백업을 맡는 배경 작업
fn keep_time(handle: AppHandle, store: Arc<Store>) {
    std::thread::spawn(move || loop {
        let ok = store.clock.sync();
        let _ = handle.emit("clock", store.clock.info());
        if let Err(e) = store.backup_daily() {
            log::line(format!("백업 실패: {e}"));
        }
        std::thread::sleep(Duration::from_secs(if ok { 3600 } else { 300 }));
    });
}

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(crash::NOTICE_ARG) {
        return dialog::error(&args.next().unwrap_or_default());
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let exe_dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let path = db_path(&exe_dir);
    log::init(path.parent().unwrap_or(&exe_dir));
    log::line(format!("시작: 버전 {}, {}", env!("CARGO_PKG_VERSION"), exe.display()));
    crash::watch();
    crash::log_environment();
    if tauri::webview_version().is_err() {
        return dialog::webview_missing();
    }

    let result = tauri::Builder::default()
        // 두 번 실행하면 이미 떠 있는 창을 앞으로 가져온다. (같은 메모를 두 프로그램이 덮어쓰지 않게)
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| {
            log::line("또 실행되어 이 창을 앞으로 가져옴");
            show_main(handle)
        }))
        .invoke_handler(tauri::generate_handler![
            api, win_log, win_ready, win_theme, win_open_folder, win_pick_legacy, win_open_memo, win_flushed,
            win_on_top, sticky_open, sticky_close, sticky_on_top
        ])
        .setup(move |app| {
            log::begin();
            let store = match Store::open(&path, Arc::new(Clock::default())) {
                Ok(s) => Arc::new(s),
                Err(e) => {
                    dialog::fatal(&format!("메모 파일을 열 수 없습니다.\n\n{}\n{e}", path.display()));
                    std::process::exit(1);
                }
            };
            log::line("메모 파일 열림");
            let notice = import_nearby(&store, &exe_dir);
            if let Some(n) = &notice {
                log::line(n);
            }
            app.manage(App {
                store: store.clone(),
                notice: Mutex::new(notice),
                spare: OnceLock::new(),
                quitting: AtomicBool::new(false),
                flushed: AtomicUsize::new(0),
            });
            let made = watch_start();
            let opened = open_main(app.handle(), &store);
            made.store(true, SeqCst);
            if let Err(e) = opened {
                dialog::fatal(&format!(
                    "화면을 만들지 못해 시작할 수 없습니다.\n{e}\n\n\
                     보안 프로그램이 Microsoft Edge WebView2(msedgewebview2.exe)를 막았거나 WebView2가 손상되었을 수 있습니다."
                ));
                std::process::exit(1);
            }
            keep_time(app.handle().clone(), store);
            // 화면을 불러오다 문제가 생겨도 창이 숨은 채 남지 않게 한다.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(5));
                if let Some(w) = handle.get_webview_window("main") {
                    if !w.is_visible().unwrap_or(true) {
                        log::line("화면이 5초 안에 준비되지 않아 그대로 표시함");
                        let _ = w.show();
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            let handle = window.app_handle();
            let app = handle.state::<App>();
            match (sticky_id(window.label()), event) {
                (None, WindowEvent::CloseRequested { api, .. }) => {
                    api.prevent_close();
                    quit(handle);
                }
                (Some(id), WindowEvent::Focused(false)) => {
                    if let Some(w) = handle.get_webview_window(window.label()) {
                        save_sticky_place(&w, &app.store, id);
                    }
                }
                // Alt+F4: 화면이 밀린 내용을 저장한 뒤 sticky_close로 닫는다.
                (Some(_), WindowEvent::CloseRequested { api, .. }) if !app.quitting.load(SeqCst) => {
                    api.prevent_close();
                    let _ = handle.emit_to(window.label(), "close", ());
                }
                _ => {}
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = result {
        dialog::fatal(&format!("프로그램을 시작할 수 없습니다.\n\n{e}"));
    }
}
