//! 화면 개발용 서버. 브라우저에서 ui/를 바로 열어 볼 수 있다. (내 컴퓨터에서만 접속 가능)
//!   cargo run --example devserver -- [DB 경로] [포트]

use fds_memo_core::{api::dispatch, clock::Clock, db::Store};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;

fn main() {
    // EXE와 같은 보안 정책(CSP)을 적용해 차이를 미리 찾는다.
    let conf: serde_json::Value = serde_json::from_str(include_str!("../../app/tauri.conf.json")).unwrap();
    let csp = Arc::new(conf["app"]["security"]["csp"].as_str().unwrap().to_string());
    let mut args = std::env::args().skip(1);
    let db = args.next().unwrap_or_else(|| "target/dev/fds_memo.db".into());
    let port = args.next().unwrap_or_else(|| "8787".into());
    let clock = Arc::new(Clock::default());
    let store = Arc::new(Store::open(Path::new(&db), clock.clone()).expect("DB를 열 수 없습니다"));
    std::thread::spawn(move || clock.sync());
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("포트를 열 수 없습니다");
    println!("http://{}", listener.local_addr().unwrap()); // 포트 0이면 빈 포트를 쓴다
    for stream in listener.incoming().flatten() {
        let (store, csp) = (store.clone(), csp.clone());
        std::thread::spawn(move || drop(serve(stream, &store, &csp)));
    }
}

fn serve(mut stream: TcpStream, store: &Store, csp: &str) -> std::io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, url) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let path = url.split('?').next().unwrap_or("/");
    let mut len = 0;
    loop {
        let mut head = String::new();
        if input.read_line(&mut head)? == 0 || head.trim().is_empty() {
            break;
        }
        if let Some(v) = head.to_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;

    let (status, kind, out) = match path.strip_prefix("/api/") {
        Some(cmd) if method == "POST" => match dispatch(store, cmd, &serde_json::from_slice(&body).unwrap_or_default()) {
            Ok(v) => ("200 OK", "application/json", v.to_string().into_bytes()),
            Err(e) => ("400 Bad Request", "text/plain", e.0.into_bytes()),
        },
        _ => {
            let rel = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
            let kind = match rel.rsplit('.').next() {
                Some("html") => "text/html",
                Some("js") => "text/javascript",
                Some("css") => "text/css",
                _ => "application/octet-stream",
            };
            match std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui").join(rel)) {
                Ok(b) if !rel.contains("..") => ("200 OK", kind, b),
                _ if rel == "favicon.ico" => ("204 No Content", kind, vec![]),
                _ => ("404 Not Found", kind, vec![]),
            }
        }
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: {csp}\r\nConnection: close\r\n\r\n",
        out.len()
    )?;
    stream.write_all(&out)
}
