//! The app's web interface, served by the service.
//!
//! * On this PC (`http://127.0.0.1:<port>`) the tray window shows the full app. API calls
//!   need the token in `ui-token` (readable by people signed in to this PC, not by web
//!   pages), so a website can't change fan settings behind your back.
//! * From the home network (the iPad), only when "iPad remote" is turned on. A device must
//!   first pair with the 6-digit code shown on the PC (the QR code carries it). Paired
//!   devices can only see status and change the profile and lights; fan curves, safety
//!   and settings stay on the PC. Addresses outside the home network are always refused.
//!
//! Idle cost: one thread waiting on a socket; nothing happens until a page asks.

use crate::paths::{data_dir, log};
use crate::pipe::handle;
use crate::worker::SharedRef;
use rig_core::ipc::{LightingPatch, Request, Response};
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_http::{Header, Method, Server};

pub const DEFAULT_PORT: u16 = 47200;
const UI: &str = include_str!("../ui/index.html");
const PAIR_VALID: Duration = Duration::from_secs(600);
const PAIR_TRIES: u32 = 5;

fn token_file() -> std::path::PathBuf {
    data_dir().join("ui-token")
}

fn devices_file() -> std::path::PathBuf {
    data_dir().join("devices.json")
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("system random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_code() -> String {
    let mut b = [0u8; 4];
    getrandom::getrandom(&mut b).expect("system random source");
    format!("{:06}", u32::from_le_bytes(b) % 1_000_000)
}

/// The token the tray window uses. Made once, kept across restarts.
fn local_token() -> String {
    if let Ok(t) = std::fs::read_to_string(token_file()) {
        let t = t.trim().to_string();
        if t.len() >= 32 {
            return t;
        }
    }
    let t = random_hex(24);
    let _ = std::fs::create_dir_all(data_dir());
    if let Err(e) = std::fs::write(token_file(), &t) {
        log(format!("Couldn't save the app token: {e}"));
    }
    t
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Device {
    token: String,
    name: String,
    paired: String,
}

fn load_devices() -> Vec<Device> {
    std::fs::read_to_string(devices_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_devices(d: &[Device]) {
    if let Ok(t) = serde_json::to_string_pretty(d) {
        let _ = std::fs::write(devices_file(), t);
    }
}

struct Pairing {
    code: String,
    until: Instant,
    tries: u32,
}

struct State {
    token: String,
    devices: Vec<Device>,
    pairing: Option<Pairing>,
}

/// Home-network addresses only.
fn is_home(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_link_local(),
        IpAddr::V6(v) => (v.segments()[0] & 0xffc0) == 0xfe80 || (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "this-pc".into()).to_lowercase()
}

/// This PC's address on the home network (no packet is sent: a UDP "connect" only picks a route).
fn lan_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.0.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
}

fn qr_svg(text: &str) -> String {
    let Ok(qr) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else { return String::new() };
    let n = qr.size();
    let mut path = String::new();
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + 2, y + 2));
            }
        }
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {s} {s}" shape-rendering="crispEdges"><rect width="{s}" height="{s}" fill="#fff"/><path d="{path}" fill="#1F2320"/></svg>"##,
        s = n + 4
    )
}

pub fn serve(shared: SharedRef, stop: Arc<AtomicBool>) {
    let mut st = State { token: local_token(), devices: load_devices(), pairing: None };
    if crate::CONSOLE.load(Ordering::Relaxed) {
        // Console runs are for testing by the person at this PC; show them the way in.
        println!("App: http://127.0.0.1:{}/#t={}", shared.lock().unwrap().config.remote.port.unwrap_or(DEFAULT_PORT), st.token);
    }
    while !stop.load(Ordering::Relaxed) {
        let (enabled, port) = {
            let s = shared.lock().unwrap();
            (s.config.remote.enabled, s.config.remote.port.unwrap_or(DEFAULT_PORT))
        };
        let bind: SocketAddr = if enabled { ([0, 0, 0, 0], port).into() } else { ([127, 0, 0, 1], port).into() };
        let server = match Server::http(bind) {
            Ok(s) => s,
            Err(e) => {
                log(format!("Web app: can't listen on {bind} ({e}); retrying"));
                std::thread::sleep(Duration::from_secs(10));
                continue;
            }
        };
        log(format!("Web app on http://127.0.0.1:{port}{}", if enabled { format!(" and the home network (http://{}.local:{port})", host_name()) } else { String::new() }));
        let mut check = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if check.elapsed() >= Duration::from_secs(2) {
                check = Instant::now();
                let s = shared.lock().unwrap();
                if (s.config.remote.enabled, s.config.remote.port.unwrap_or(DEFAULT_PORT)) != (enabled, port) {
                    break; // rebind with the new setting
                }
            }
            match server.recv_timeout(Duration::from_millis(500)) {
                Ok(Some(req)) => respond(req, &shared, &mut st, enabled, port),
                Ok(None) => {}
                Err(e) => {
                    log(format!("Web app error: {e}"));
                    break;
                }
            }
        }
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn reply(req: tiny_http::Request, code: u16, ctype: &str, body: String) {
    let r = tiny_http::Response::from_string(body)
        .with_status_code(code)
        .with_header(header("Content-Type", ctype))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Referrer-Policy", "no-referrer"));
    let _ = req.respond(r);
}

fn json(req: tiny_http::Request, code: u16, v: impl serde::Serialize) {
    reply(req, code, "application/json", serde_json::to_string(&v).unwrap_or_default());
}

fn error(req: tiny_http::Request, code: u16, msg: &str) {
    json(req, code, serde_json::json!({ "error": msg }));
}

fn ipc(req: tiny_http::Request, r: Response) {
    match r {
        Response::Ok => json(req, 200, serde_json::json!({ "ok": true })),
        Response::Error(e) => error(req, 400, &e),
        Response::Status(s) => json(req, 200, s),
        Response::Config(c) => json(req, 200, c),
        Response::History(h) => json(req, 200, h),
    }
}

#[derive(PartialEq)]
enum Who {
    Pc,
    Device,
    Nobody,
}

fn respond(mut req: tiny_http::Request, shared: &SharedRef, st: &mut State, enabled: bool, port: u16) {
    let Some(peer) = req.remote_addr().map(|a| a.ip()) else { return };
    let local = peer.is_loopback();
    if !local && !(enabled && is_home(peer)) {
        return error(req, 403, "not allowed");
    }
    let bearer = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Authorization"))
        .and_then(|h| h.value.as_str().strip_prefix("Bearer ").map(str::to_string))
        .unwrap_or_default();
    let who = if local && !bearer.is_empty() && bearer == st.token {
        Who::Pc
    } else if !bearer.is_empty() && st.devices.iter().any(|d| d.token == bearer) {
        Who::Device
    } else {
        Who::Nobody
    };
    let method = req.method().clone();
    let path = req.url().split('?').next().unwrap_or("/").to_string();
    let mut body = String::new();
    if method == Method::Post || method == Method::Put {
        let _ = req.as_reader().take(256 * 1024).read_to_string(&mut body);
    }
    let parse = |b: &str| serde_json::from_str::<serde_json::Value>(b).unwrap_or_default();

    match (&method, path.as_str()) {
        (Method::Get, "/") | (Method::Get, "/index.html") => reply(req, 200, "text/html; charset=utf-8", UI.to_string()),
        (Method::Get, "/favicon.ico") => reply(req, 404, "text/plain", String::new()),

        // Pairing: the only API call a new device can make.
        (Method::Post, "/api/pair") => {
            let v = parse(&body);
            let code = v["code"].as_str().unwrap_or("");
            let ok = match st.pairing.as_mut() {
                Some(p) if Instant::now() < p.until && p.tries < PAIR_TRIES => {
                    p.tries += 1;
                    p.code == code
                }
                _ => false,
            };
            if !ok {
                return error(req, 403, "That code didn't work. Make a new one on the PC.");
            }
            st.pairing = None;
            let (_, _, stamp) = crate::paths::local_now();
            let name = v["name"].as_str().unwrap_or("iPad").chars().take(40).collect::<String>();
            let token = random_hex(24);
            st.devices.push(Device { token: token.clone(), name: name.clone(), paired: stamp });
            save_devices(&st.devices);
            log(format!("Paired a new device: {name} ({peer})"));
            json(req, 200, serde_json::json!({ "token": token }))
        }

        _ if who == Who::Nobody => error(req, 401, "not paired"),

        (Method::Get, "/api/status") => ipc(req, handle(Request::Status, shared)),
        (Method::Get, "/api/config") => ipc(req, handle(Request::GetConfig, shared)),
        (Method::Post, "/api/profile") => {
            let name = parse(&body)["name"].as_str().unwrap_or("").to_string();
            ipc(req, handle(Request::SetProfile(name), shared))
        }
        (Method::Post, "/api/lighting") => match serde_json::from_str::<LightingPatch>(&body) {
            Ok(p) => ipc(req, handle(Request::SetLighting(p), shared)),
            Err(e) => error(req, 400, &e.to_string()),
        },
        (Method::Post, "/api/lights") => {
            let off = !parse(&body)["on"].as_bool().unwrap_or(true);
            ipc(req, handle(Request::SetLightsOff(off), shared))
        }

        // Everything below is for this PC only.
        _ if who != Who::Pc => error(req, 403, "only from the PC"),

        (Method::Get, "/api/history") => ipc(req, handle(Request::History, shared)),
        (Method::Put, "/api/config") => match serde_json::from_str::<rig_core::Config>(&body) {
            Ok(c) => ipc(req, handle(Request::SetConfig(c), shared)),
            Err(e) => error(req, 400, &format!("settings not understood: {e}")),
        },
        (Method::Post, "/api/pause") => ipc(req, handle(Request::Pause, shared)),
        (Method::Post, "/api/resume") => ipc(req, handle(Request::Resume, shared)),
        (Method::Get, "/api/remote") => {
            let host = host_name();
            json(
                req,
                200,
                serde_json::json!({
                    "enabled": enabled,
                    "port": port,
                    "host": format!("{host}.local"),
                    "ip": lan_ip().map(|i| i.to_string()),
                    "devices": st.devices.iter().map(|d| serde_json::json!({"name": d.name, "paired": d.paired})).collect::<Vec<_>>(),
                }),
            )
        }
        (Method::Post, "/api/remote/pair") => {
            if !enabled {
                return error(req, 400, "Turn on the iPad remote first.");
            }
            let code = random_code();
            st.pairing = Some(Pairing { code: code.clone(), until: Instant::now() + PAIR_VALID, tries: 0 });
            let url = format!("http://{}.local:{port}/#pair={code}", host_name());
            let ip_url = lan_ip().map(|ip| format!("http://{ip}:{port}/#pair={code}"));
            json(req, 200, serde_json::json!({ "code": code, "url": url, "ip_url": ip_url, "svg": qr_svg(&url), "valid_secs": PAIR_VALID.as_secs() }))
        }
        (Method::Post, "/api/remote/forget") => {
            st.devices.clear();
            save_devices(&st.devices);
            log("Forgot all paired devices");
            json(req, 200, serde_json::json!({ "ok": true }))
        }
        _ => error(req, 404, "unknown"),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_addresses_only() {
        assert!(is_home("192.168.1.20".parse().unwrap()));
        assert!(is_home("10.0.0.5".parse().unwrap()));
        assert!(is_home("fe80::1".parse().unwrap()));
        assert!(!is_home("8.8.8.8".parse().unwrap()));
        assert!(!is_home("2001:4860::1".parse().unwrap()));
    }

    #[test]
    fn qr_is_svg() {
        let s = qr_svg("http://my-pc.local:47200/#pair=123456");
        assert!(s.starts_with("<svg") && s.contains("<path"));
    }

    #[test]
    fn codes_are_six_digits() {
        for _ in 0..50 {
            let c = random_code();
            assert_eq!(c.len(), 6);
            assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        }
    }
}
