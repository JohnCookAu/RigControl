//! Install / uninstall as a Windows service that starts with the PC and restarts itself
//! if it ever crashes.

use crate::paths::{install_dir, log};
use crate::SERVICE_NAME;
use std::ffi::OsString;
use std::time::Duration;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceErrorControl, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

pub fn install() -> Result<(), String> {
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = dir.join("rig-service.exe");
    if me != exe {
        std::fs::copy(&me, &exe).map_err(|e| format!("can't copy to {}: {e}", exe.display()))?;
    }
    // The tray app and rigctl, if they sit next to this program.
    for name in ["rig-tray.exe", "rigctl.exe"] {
        let from = me.with_file_name(name);
        let to = dir.join(name);
        if from.exists() && from != to {
            let _ = std::process::Command::new("taskkill").args(["/IM", name, "/F"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
            std::fs::copy(&from, &to).map_err(|e| format!("can't copy {name}: {e}"))?;
        }
    }
    let tray = dir.join("rig-tray.exe");
    if tray.exists() {
        // Start the tray icon for everyone who signs in.
        let ok = std::process::Command::new("reg")
            .args(["add", RUN_KEY, "/v", "RigControl", "/t", "REG_SZ", "/d", &format!("\"{}\"", tray.display()), "/f"])
            .stdout(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            log("Couldn't set the tray icon to start with Windows");
        }
    }

    let mgr = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)
        .map_err(|e| format!("can't open the service manager (run as administrator): {e}"))?;
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from("RigControl"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec![OsString::from("service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    let svc = mgr
        .create_service(&info, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS)
        .map_err(|e| format!("can't create service: {e}"))?;
    let _ = svc.set_description("Fan curves and lighting for this PC. Fans return to the BIOS if it stops.");
    let restart = |secs| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(secs) };
    let _ = svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![restart(5), restart(30), restart(120)]),
    });
    firewall_rule(&exe);
    svc.start::<&str>(&[]).map_err(|e| format!("installed, but couldn't start: {e}"))?;
    log(format!("Installed service at {}", exe.display()));
    println!("RigControl service installed and started ({}).", exe.display());
    if tray.exists() {
        // Show the tray icon now too, in the signed-in person's session (not as admin).
        let _ = std::process::Command::new("explorer.exe").arg(&tray).status();
        println!("Tray icon started; it will start with Windows from now on.");
    }
    Ok(())
}

pub fn uninstall() -> Result<(), String> {
    let mgr = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("can't open the service manager (run as administrator): {e}"))?;
    let svc = mgr
        .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE)
        .map_err(|e| format!("service not found: {e}"))?;
    if svc.query_status().map(|s| s.current_state != ServiceState::Stopped).unwrap_or(false) {
        let _ = svc.stop();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(500));
            if svc.query_status().map(|s| s.current_state == ServiceState::Stopped).unwrap_or(true) {
                break;
            }
        }
    }
    svc.delete().map_err(|e| format!("can't delete service: {e}"))?;
    let _ = netsh(&["advfirewall", "firewall", "delete", "rule", &format!("name={FIREWALL_RULE}")]);
    let _ = std::process::Command::new("reg").args(["delete", RUN_KEY, "/v", "RigControl", "/f"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    log("Service uninstalled");
    println!("RigControl service removed. Fans are under BIOS control.");
    Ok(())
}


const FIREWALL_RULE: &str = "RigControl iPad remote";
const RUN_KEY: &str = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run";

fn netsh(args: &[&str]) -> std::io::Result<std::process::ExitStatus> {
    std::process::Command::new("netsh").args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status()
}

/// Let devices on the home network reach the web app. Private networks only, so it stays
/// closed on public Wi-Fi. The service itself still refuses anyone until the iPad remote
/// is switched on and the device is paired.
/// The rule is tied to the port, not the program: a program-based rule didn't let
/// connections through to the service when tested on 2026-12-12.
fn firewall_rule(_exe: &std::path::Path) {
    let _ = netsh(&["advfirewall", "firewall", "delete", "rule", &format!("name={FIREWALL_RULE}")]);
    let ok = netsh(&[
        "advfirewall", "firewall", "add", "rule",
        &format!("name={FIREWALL_RULE}"),
        "dir=in", "action=allow", "protocol=TCP",
        &format!("localport={}", crate::web::DEFAULT_PORT),
        "profile=private",
    ])
    .map(|s| s.success())
    .unwrap_or(false);
    log(if ok { "Firewall: allowed the iPad remote on private networks" } else { "Firewall rule couldn't be added; the iPad remote may not connect" });
}