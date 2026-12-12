//! Local named pipe server. Only processes on this PC can connect (remote clients are
//! rejected), and only SYSTEM, administrators and the signed-in user.

use crate::paths::{config_file, log};
use crate::worker::SharedRef;
use rig_core::ipc::{Request, Response, PIPE_NAME};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;
use windows_sys::Win32::Foundation::{GetLastError, LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};

/// SYSTEM and Administrators: full; interactive (signed-in) users: read/write.
const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

pub fn serve(shared: SharedRef) {
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let name = wide(PIPE_NAME);
    let sddl = wide(SDDL);
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()) };
    if ok == 0 {
        log("Pipe: couldn't build security descriptor; app connection disabled");
        return;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };

    loop {
        let h = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                &sa,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            log(format!("Pipe: create failed (error {})", unsafe { GetLastError() }));
            std::thread::sleep(std::time::Duration::from_secs(5));
            continue;
        }
        let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        let file = unsafe { File::from_raw_handle(h as _) };
        if !connected {
            continue; // dropping `file` closes the handle
        }
        let shared = shared.clone();
        std::thread::spawn(move || handle_client(file, shared));
    }
    #[allow(unreachable_code)]
    unsafe {
        LocalFree(sd as _);
    }
}

fn handle_client(file: File, shared: SharedRef) {
    let Ok(mut writer) = file.try_clone() else { return };
    let reader = BufReader::new(file);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => handle(req, &shared),
            Err(e) => Response::Error(format!("bad request: {e}")),
        };
        let mut text = serde_json::to_string(&resp).unwrap_or_else(|_| r#"{"type":"error","data":"encode"}"#.into());
        text.push('\n');
        if writer.write_all(text.as_bytes()).and_then(|_| writer.flush()).is_err() {
            break;
        }
    }
}

/// Carry out one request. Also used by the web server, which decides first what each
/// client may ask for.
pub fn handle(req: Request, shared: &SharedRef) -> Response {
    let mut s = shared.lock().unwrap();
    match req {
        Request::Status => Response::Status(s.status.clone()),
        Request::GetConfig => Response::Config(s.config.clone()),
        Request::SetConfig(cfg) => match cfg.save(&config_file()) {
            Ok(()) => {
                s.config = cfg;
                log("Settings updated");
                Response::Ok
            }
            Err(e) => Response::Error(e.to_string()),
        },
        Request::SetProfile(name) => {
            if s.config.profile(&name).is_none() {
                return Response::Error(format!("no profile called '{name}'"));
            }
            let mut cfg = s.config.clone();
            cfg.active_profile = name.clone();
            match cfg.save(&config_file()) {
                Ok(()) => {
                    s.config = cfg;
                    log(format!("Profile: {name}"));
                    Response::Ok
                }
                Err(e) => Response::Error(e.to_string()),
            }
        }
        Request::Pause => {
            s.paused = true;
            Response::Ok
        }
        Request::Resume => {
            s.paused = false;
            Response::Ok
        }
        Request::SetLighting(patch) => {
            let mut cfg = s.config.clone();
            let active = cfg.active_profile.clone();
            let Some(p) = cfg.profiles.iter_mut().find(|p| p.name == active) else {
                return Response::Error("no active profile".into());
            };
            let l = &mut p.lighting;
            if let Some(v) = patch.palette {
                l.palette = v;
            }
            if let Some(v) = patch.colors {
                l.colors = v;
            }
            if let Some(v) = patch.brightness {
                l.brightness = v.min(100);
            }
            if let Some(v) = patch.speed {
                l.speed = v.clamp(1, 10);
            }
            if let Some(v) = patch.effect {
                l.effect = v;
            }
            save(&mut s, cfg, format!("Lighting changed ({active})"))
        }
        Request::SetLightsOff(off) => {
            let mut cfg = s.config.clone();
            cfg.lights_off = off;
            save(&mut s, cfg, if off { "Lights switched off".into() } else { "Lights switched back on".into() })
        }
        Request::History => Response::History(rig_core::ipc::HistoryData {
            channels: s.config.channels.iter().map(|c| c.name.clone()).collect(),
            recent: s.history.recent().cloned().collect(),
            hours: s.history.hours().cloned().chain(s.history.current_hour()).collect(),
        }),
    }
}


fn save(s: &mut crate::worker::Shared, cfg: rig_core::Config, msg: String) -> Response {
    match cfg.save(&config_file()) {
        Ok(()) => {
            s.config = cfg;
            log(msg);
            Response::Ok
        }
        Err(e) => Response::Error(e.to_string()),
    }
}