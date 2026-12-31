//! 한국표준시(KST) 시계.
//!
//! 표준시 서버(SNTP)에서 받은 시각을 기준으로 삼고, 서버에 연결할 수 없으면
//! Windows 시스템 시간을 그대로 사용한다.

use chrono::{DateTime, Duration as Span, Local, NaiveDateTime, TimeZone, Utc};
use serde::Serialize;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 앞에서부터 차례로 시도한다. 첫 번째는 한국표준과학연구원(KRISS).
const SERVERS: [&str; 4] = [
    "time.kriss.re.kr",
    "time.bora.net",
    "kr.pool.ntp.org",
    "time.windows.com",
];
const NTP_UNIX_OFFSET: u64 = 2_208_988_800;
const KST_HOURS: i64 = 9;

struct Synced {
    utc: DateTime<Utc>,
    at: Instant,
    server: String,
}

#[derive(Default)]
pub struct Clock {
    synced: Mutex<Option<Synced>>,
}

#[derive(Clone, Serialize)]
pub struct ClockInfo {
    /// 화면 시계용 UTC 밀리초
    pub epoch_ms: i64,
    pub now: String,
    /// "kst" | "windows"
    pub source: &'static str,
    pub server: Option<String>,
}

pub fn fmt(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M:%S").to_string()
}

impl Clock {
    fn utc(&self) -> Option<DateTime<Utc>> {
        let g = self.synced.lock().unwrap();
        g.as_ref()
            .map(|s| s.utc + Span::from_std(s.at.elapsed()).unwrap_or_default())
    }

    /// 저장에 쓰는 현재 시각
    pub fn now(&self) -> NaiveDateTime {
        match self.utc() {
            Some(t) => (t + Span::hours(KST_HOURS)).naive_utc(),
            None => Local::now().naive_local(),
        }
    }

    pub fn now_str(&self) -> String {
        fmt(self.now())
    }

    pub fn info(&self) -> ClockInfo {
        let utc = self.utc();
        ClockInfo {
            epoch_ms: utc.unwrap_or_else(Utc::now).timestamp_millis(),
            now: self.now_str(),
            source: if utc.is_some() { "kst" } else { "windows" },
            server: self.synced.lock().unwrap().as_ref().map(|s| s.server.clone()),
        }
    }

    /// 표준시 서버와 동기화한다. 모두 실패하면 직전 상태를 유지하고 false.
    pub fn sync(&self) -> bool {
        self.sync_with(&SERVERS.map(|s| format!("{s}:123")), Duration::from_millis(1500))
    }

    pub fn sync_with(&self, servers: &[String], timeout: Duration) -> bool {
        for server in servers {
            if let Some((utc, at)) = query(server, timeout) {
                let name = server.rsplit_once(':').map_or(server.as_str(), |(h, _)| h);
                *self.synced.lock().unwrap() = Some(Synced { utc, at, server: name.to_string() });
                return true;
            }
        }
        false
    }
}

/// SNTP(RFC 4330) 질의. 왕복 지연의 절반을 보정한 UTC와 그 순간의 Instant를 돌려준다.
fn query(server: &str, timeout: Duration) -> Option<(DateTime<Utc>, Instant)> {
    let addr = server.to_socket_addrs().ok()?.find(|a| a.is_ipv4())?;
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(timeout)).ok()?;
    sock.connect(addr).ok()?;

    let mut req = [0u8; 48];
    req[0] = 0b00_100_011; // LI=0, VN=4, Mode=3(client)
    let cookie = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64;
    req[40..48].copy_from_slice(&cookie.to_be_bytes());

    let sent = Instant::now();
    sock.send(&req).ok()?;
    let mut res = [0u8; 48];
    if sock.recv(&mut res).ok()? < 48 {
        return None;
    }
    let received = Instant::now();
    let utc = parse_reply(&res, &req[40..48])?;
    Some((utc + Span::from_std((received - sent) / 2).ok()?, received))
}

fn parse_reply(res: &[u8; 48], cookie: &[u8]) -> Option<DateTime<Utc>> {
    let (leap, mode, stratum) = (res[0] >> 6, res[0] & 7, res[1]);
    if mode != 4 || leap == 3 || !(1..=15).contains(&stratum) || &res[24..32] != cookie {
        return None;
    }
    let secs = u32::from_be_bytes(res[40..44].try_into().ok()?) as u64;
    let frac = u32::from_be_bytes(res[44..48].try_into().ok()?) as u64;
    // 2036년 이후 초 카운터가 한 바퀴 도는 경우까지 처리
    let secs = if secs < 0x8000_0000 { secs + (1 << 32) } else { secs };
    let nanos = ((frac * 1_000_000_000) >> 32) as u32;
    Utc.timestamp_opt((secs - NTP_UNIX_OFFSET) as i64, nanos).single()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 지정한 유닉스 시각을 답하는 가짜 표준시 서버
    fn fake_server(unix: u64, valid: bool) -> String {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = sock.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut buf = [0u8; 48];
            let (_, peer) = sock.recv_from(&mut buf).unwrap();
            let mut res = [0u8; 48];
            res[0] = 0b00_100_100;
            res[1] = if valid { 1 } else { 0 };
            res[24..32].copy_from_slice(&buf[40..48]);
            res[40..44].copy_from_slice(&((unix + NTP_UNIX_OFFSET) as u32).to_be_bytes());
            sock.send_to(&res, peer).unwrap();
        });
        addr
    }

    #[test]
    fn synced_time_is_kst_regardless_of_system_clock() {
        // 2030-12-31 15:30:00 UTC = 2031-01-01 00:30:00 KST
        let unix = Utc.with_ymd_and_hms(2030, 12, 31, 15, 30, 0).unwrap().timestamp() as u64;
        let c = Clock::default();
        assert!(c.sync_with(&[fake_server(unix, true)], Duration::from_secs(2)));
        assert!(c.now_str().starts_with("2031-01-01 00:30:0"), "{}", c.now_str());
        assert_eq!(c.info().source, "kst");
    }

    #[test]
    fn falls_back_to_system_time() {
        let c = Clock::default();
        assert!(!c.sync_with(&[fake_server(0, false)], Duration::from_millis(300)));
        assert_eq!(c.info().source, "windows");
        let diff = (c.now() - Local::now().naive_local()).num_seconds().abs();
        assert!(diff <= 1);
    }

    #[test]
    fn tries_next_server_when_first_fails() {
        let c = Clock::default();
        let good = fake_server(1_900_000_000, true);
        assert!(c.sync_with(&["127.0.0.1:9".into(), good], Duration::from_millis(300)));
    }
}
