//! RigControl service.
//!
//! ```text
//! rig-service install           copy to Program Files, register as an auto-start service, start it
//! rig-service uninstall         stop and remove the service (fans go back to the BIOS)
//! rig-service console [secs]    run in this window (testing); stops after [secs] if given
//! rig-service service           entry point used by Windows; not for people
//! ```
//! All commands need administrator rights.

mod bios_state;
mod install;
mod lights;
mod paths;
mod pipe;
mod web;
mod worker;

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

pub const SERVICE_NAME: &str = "RigControl";
pub static CONSOLE: AtomicBool = AtomicBool::new(false);

fn start(stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let shared = Arc::new(Mutex::new(worker::Shared {
        config: worker::load_config(),
        status: Default::default(),
        paused: false,
        history: worker::load_history(),
    }));
    {
        let shared = shared.clone();
        std::thread::spawn(move || pipe::serve(shared));
    }
    {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::spawn(move || web::serve(shared, stop));
    }
    let lights = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::spawn(move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lights::run(shared, stop))).is_err() {
                paths::log("Lighting crashed; the board keeps its last effect. Fans are unaffected.");
            }
        })
    };
    std::thread::spawn(move || {
        // A panic in the loop unwinds through the chip driver, whose Drop hands fans back.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker::run(shared, stop)));
        if r.is_err() {
            paths::log("Control loop crashed; fans were handed back to the BIOS");
        }
        let _ = lights.join();
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let result = match cmd {
        "service" => service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|e| e.to_string()),
        "console" => {
            CONSOLE.store(true, Ordering::Relaxed);
            run_console(args.get(2).and_then(|s| s.parse().ok()));
            Ok(())
        }
        "install" => install::install(),
        "uninstall" => install::uninstall(),
        _ => {
            eprintln!("usage: rig-service install | uninstall | console [seconds]");
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("rig-service: {e}");
        paths::log(format!("rig-service {cmd}: {e}"));
        std::process::exit(1);
    }
}

fn run_console(seconds: Option<u64>) {
    paths::log(format!("Starting in console mode{}", seconds.map(|s| format!(" for {s} s")).unwrap_or_default()));
    let stop = Arc::new(AtomicBool::new(false));
    let worker = start(stop.clone());
    match seconds {
        Some(s) => std::thread::sleep(Duration::from_secs(s)),
        None => loop {
            std::thread::sleep(Duration::from_secs(3600));
        },
    }
    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service() {
        paths::log(format!("Service error: {e}"));
    }
}

fn run_service() -> windows_service::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_handler = stop.clone();
    let handle = service_control_handler::register(SERVICE_NAME, move |ev| match ev {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            stop_handler.store(true, Ordering::Relaxed);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let status = |state, accept, wait| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accept,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: wait,
        process_id: None,
    };
    handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        Duration::default(),
    ))?;
    paths::log("Service started");

    let worker = start(stop.clone());
    let _ = worker.join();

    handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty(), Duration::default()))?;
    Ok(())
}
