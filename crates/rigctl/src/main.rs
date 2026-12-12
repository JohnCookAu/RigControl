//! `rigctl status | profile <name> | pause | resume | config | history`
//! Talks to the RigControl service over its local pipe. No admin rights needed.

use rig_core::ipc::{Request, Response, Status, PIPE_NAME};
use std::io::{BufRead, BufReader, Write};

fn send(req: &Request) -> Result<Response, String> {
    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME)
        .map_err(|e| format!("RigControl service isn't reachable ({e}). Is it running?"))?;
    let mut w = pipe.try_clone().map_err(|e| e.to_string())?;
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    w.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    BufReader::new(pipe).read_line(&mut resp).map_err(|e| e.to_string())?;
    serde_json::from_str(&resp).map_err(|e| format!("odd reply from service: {e}"))
}

fn print_status(s: &Status) {
    let t = |v: Option<f32>| v.map_or("--".to_string(), |v| format!("{v:.1} °C"));
    println!("Profile {}{}{}", s.profile, if s.paused { " · PAUSED (BIOS control)" } else { "" }, if s.panic { " · SAFETY: FULL SPEED" } else { "" });
    println!("CPU {}   GPU {}   Board {}", t(s.cpu_temp), t(s.gpu_temp), t(s.board_temp));
    for c in &s.channels {
        let rpm = c.rpm.map_or("  -- ".to_string(), |r| format!("{r:5.0}"));
        println!(
            "  {:<22} {:<9} {rpm} rpm  {:5.1}%  {}",
            c.name,
            c.header,
            c.duty,
            if c.controlled { "RigControl" } else { "BIOS" }
        );
    }
    if let Some(e) = &s.error {
        println!("Note: {e}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let req = match args.first().map(String::as_str) {
        Some("status") | None => Request::Status,
        Some("profile") => match args.get(1) {
            Some(p) => Request::SetProfile(p.clone()),
            None => return eprintln!("usage: rigctl profile <Quiet|Balanced|Gaming|…>"),
        },
        Some("pause") => Request::Pause,
        Some("resume") => Request::Resume,
        Some("config") => Request::GetConfig,
        Some("history") => Request::History,
        Some(other) => return eprintln!("unknown command '{other}'. Try: status, profile <name>, pause, resume, config, history"),
    };
    match send(&req) {
        Ok(Response::Status(s)) => print_status(&s),
        Ok(Response::Config(c)) => println!("{}", toml_like(&c)),
        Ok(Response::History(h)) => {
            println!("{} seconds of recent history, {} hourly rows", h.recent.len(), h.hours.len());
            for hr in h.hours.iter().rev().take(24) {
                let s = |v: Option<rig_core::history::Stat>| v.map_or("  --".to_string(), |s| format!("{:4.1}/{:4.1}", s.avg, s.max));
                println!("  hour {}  CPU avg/max {}  GPU {}  ({} s)", hr.t, s(hr.cpu), s(hr.gpu), hr.samples);
            }
        }
        Ok(Response::Ok) => println!("OK"),
        Ok(Response::Error(e)) => {
            eprintln!("Service said: {e}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn toml_like(c: &rig_core::Config) -> String {
    serde_json::to_string_pretty(c).unwrap_or_default()
}
