# 9. Sensor history, web UI, iPad remote, tray, install and network problems

The owner said "go with all of them" at 09:36, covering the admin run, the install, sensor history, the tray and the iPad remote.

### 9.1 Sensor history (`rig-core/src/history.rs`)

- **In memory:** the last 10 minutes at one point per second, about 25 KB.
- **On disk:** hourly summaries (average, low, high) saved as JSONL for 30 days, about 100 KB.
- New IPC request: `History`.
- Bug on the way: a Rust E0282 "type annotations needed" error in `worker.rs`. Fix: `let channels: Vec<ChannelStatus> = …`.
- Test count after this: 34 in rig-core.

### 9.2 Web UI (served by the service)

**The server**
- Crates added: `tiny_http` 0.12, `qrcodegen` 1.8, `getrandom` 0.2. Claude chose tiny_http rather than the axum it had mentioned earlier.
- One HTML page, `crates/rig-service/ui/index.html`, is built into the exe with `include_str!` and served on **port 47200**.
- It's both the full app (6 screens: Overview, Sensors, Fans, Lighting, Profiles, Settings) and, with `?view=tray`, the compact tray panel.
- Idle cost: one thread waiting on a socket.

**Building the screens**
- The curve-dragging code "came out muddled" and was rewritten. Pointer capture now sits on the `<svg>`, only its contents are redrawn, and polling doesn't redraw during a drag.
- A `Math.max` on an empty array was guarded.
- Claude checked all six screens in the browser pane, with live data and no script errors.

**Security on the PC**
- API calls need a bearer token. It's stored in `C:\ProgramData\RigControl\ui-token`, which people signed in to the PC can read but web pages can't, so a website can't change fan settings.
- Checked: `/api/status`, `/api/config` and `/api/history` without a token → **401**. Wrong token → 401. Pairing with no code issued → **403**.

### 9.3 iPad remote security

- **Off by default.** It's switched on in Settings.
- **Home addresses only.** When on, the service also listens on the LAN, but it only accepts private or link-local IPv4 addresses. Anything else is always refused.
- **Pairing.** The PC shows a **6-digit code**, and the QR code carries the URL with the code in it. Each code is valid for **10 minutes** and allows **5 tries**.
- **Paired devices** get a random per-device token.
- **Limited control.** Paired devices can only read status and **change the profile and the lights**. Fan curves, safety rules and settings stay on the PC, and the server enforces that.
- **Address.** The URL uses the PC's mDNS `<pc-name>.local` name, which Windows already announces. The QR also falls back to the current IP, worked out each time a code is made.

### 9.4 Tray app (`rig-tray`)

**Approach.** The early plan mentioned Tauri. The real tray is a small pure-Rust program using **tao 0.38.0, wry 0.58.2 and tray-icon 0.28.0**. Its windows show the service's own web page in WebView2.
- **Left-click** opens the compact panel: temperatures, profile, lights switch, the QR corner, and "Open RigControl".
- **Right-click** opens a menu.

**Compile error.** `MenuEvent::set_event_handler(Some(closure))` gave E0308 "mismatched types". It expects an `Arc<dyn Fn(MenuEvent) + Send + Sync>` (from muda 0.22.2). Fix: wrap the closure in `std::sync::Arc::new(...)`.

**Memory.** 12 MB idle. Each window frees its memory when closed.

### 9.5 Installation (09:53)

**What the installer does.** The owner ran `rig-service.exe install` themselves in an admin PowerShell; a screenshot was shared. It:
- copies `rig-service.exe`, `rig-tray.exe` and `rigctl.exe` to `C:\Program Files\RigControl`
- registers the service
- adds an HKLM Run entry so the tray starts at sign-in
- adds a firewall rule for Private networks only
- starts the service and the tray

**Checks after install**

| Check | Result |
|---|---|
| Fans | All three under RigControl on Balanced: CPU fans 52.5% (1,245 / 1,227 rpm), case 45.9% (889 rpm) |
| Temperatures | CPU 61.2 °C, GPU 57.0 °C, board 38.0 °C |
| GPU temperature as SYSTEM | Works |
| Lights | Forest pulse streaming |
| Config | The new greens saved to all 3 profiles (this was the first admin run) |
| Cost | Service 0.019% of the PC's CPU and 13.8 MB; tray 21 MB |

### 9.6 Bug: WebView2 data folder in Program Files

**The report.** The owner asked Claude to turn on the iPad remote, and reported that clicking the tray icon showed no interface ("do i need to restart?"). Right-clicking and opening the app made a window open and immediately close.

**Remote switched on.** Claude enabled it via a PUT to `/api/config`. The log said "Web app on 127.0.0.1 and the home network".

**Cause.** wry/WebView2 defaults its user-data folder to the exe's own folder. `C:\Program Files\RigControl` is read-only for normal users, so the web view failed to start.

**Fix**
- Create a `wry::WebContext` with its data folder under **`%LOCALAPPDATA%\RigControl`**, and write startup failures to `tray.log` there.
- The fixed tray was first run from the build folder. The owner: "Yes, both open".
- The owner then copied it into Program Files from an admin prompt; a screenshot was shared. Claude confirmed the file hashes matched.

### 9.7 Firewall and network: phone "site can't be reached"

1. The owner tested with a phone on the home network: "site can't be reached".
2. **Check:** the service was listening on 0.0.0.0:47200, and the rule "RigControl iPad remote" was enabled (inbound, Private profile, TCP 47200, **program = `C:\Program Files\RigControl\rig-service.exe`**). But **Windows had the network called "Home" marked Public**, and Public blocks inbound connections.
3. The owner then realised the desktop might also be on their work network: "the desktop might be on my work network i've joined it to wifi". The PC had both Ethernet and Wi-Fi up, on two different subnets. The owner unplugged the LAN cable, leaving the PC on Wi-Fi only. Claude said the web server needed no change, because it listens on every interface and works out the current address each time it makes a pairing code.
4. The owner set the Wi-Fi to **Private**. Still no good, by QR code or by IP. The owner noted it "works great from this desktop". Claude pointed out that loopback skips both the Wi-Fi and the firewall.
5. The owner confirmed the phone was on the same subnet as the PC. The PC could ping the phone. All firewall profiles were on, with inbound blocked by default and local rules allowed. The rule was active, and the firewall service was running.
6. **Hypothesis:** a rule tied to a program path wasn't matching traffic for the service process. The owner added a **port-based rule** (TCP 47200, Private profile, no program condition) from an admin prompt. The phone **connected** ("Yes, it connected").
7. **Permanent fix:** `install.rs` now creates the port-based rule without `program=`. The old program-based rule was left in place, unused and harmless; uninstall removes it.

Claude also suggested reserving a fixed IP for the PC on the router, because the IP fallback address can change.

The service log around this time shows the profile lighting being switched to "Oak pulse" and back to "Forest pulse" through the UI. The transcript doesn't say from which device.

### 9.8 OpenRGB left running

**The owner couldn't find it.** "i can't see openrgb anywhere". Claude's findings:
- The process was running elevated, with no window.
- Its log showed it started at 16:56 local. That was almost certainly the copy Claude launched with `--noautoconnect --list-devices` during the first hardware probe. It printed nothing to the console and never exited.
- No auto-start entry existed anywhere: Run keys, Startup folders, scheduled tasks or services.
- Claude's non-admin shell couldn't close it.

**Fix.** The owner killed it ("killed it"). Claude confirmed zero OpenRGB processes, and that RigControl carried on normally. The next 10-minute report showed the lights at 6.2 fps, 0.029% of the PC's CPU and 14.5 MB.