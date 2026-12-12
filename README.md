# RigControl

Fan and lighting control for one Windows 11 gaming PC, written in Rust with no helper
programs or vendor software. It runs as a Windows service, has a tray icon and a desktop
app, and can be used from a phone or iPad on the home network.

Built for an **ASRock B850 Challenger WiFi White** with a **Ryzen 7 9700X** and a
**Sapphire PURE RX 9060 XT**. The hardware drivers are specific to those chips (see
[Hardware support](#hardware-support)); the rest is general.

The full build log, with every step, measurement, problem and fix, is in [`docs/`](docs/).

## What it does

- **Fan curves** per profile (Quiet, Balanced, Gaming, or your own), each fan following
  CPU, GPU, board or the hottest of CPU and GPU. Curves are edited by dragging points.
- **Safety rules** that can only make fans faster: never below 20 %, everything to 100 %
  at 85 °C, slow easing down, and fans handed back to the BIOS if RigControl stops,
  crashes or loses its sensors.
- **Lighting** for the board's ARGB headers (and anything chained from them, here 7 case
  fans and the graphics card): board-run effects that cost the PC nothing, plus a slow
  multi-shade "pulse" streamed from the PC. Night schedule per profile.
- **Graphics card lighting** switched to follow the ARGB cable (Sapphire cards ship
  running their own rainbow).
- **Sensors**: CPU (Ryzen Tctl), GPU (core, hot spot, memory via AMD's driver library),
  board, fan speeds. Every second for 10 minutes in memory, hourly averages for 30 days.
- **App**: Overview, Sensors, Fans, Lighting, Profiles, Settings. Served by the service on
  `127.0.0.1`, shown in a window by the tray icon.
- **Phone / iPad remote** (off by default): home network only, paired with a 6-digit code
  or QR code, limited to profile and lights.

## Cost on the PC (measured)

| | CPU (share of the whole PC) | Memory |
|---|---|---|
| Service, fans + sensors only | 0.015 % | 12 MB |
| Service with the pulse streaming (6 fps) | 0.020–0.029 % | 14 MB |
| Tray icon, idle | ~0 | 12–21 MB |

The service logs its own cost every 10 minutes (`service.log`, "Own cost").

## Layout

| Crate | What it does |
|---|---|
| `rig-core` | Settings (TOML), fan curves, safety rules, lighting plans and the pulse, sensor history. No hardware access; unit-tested. |
| `rig-hw` | Hardware: NCT6799D Super I/O and Ryzen temps through PawnIO, AMD GPU temps and I2C through ADL, ASRock Polychrome USB lighting over HID. |
| `rig-service` | The Windows service: control loop (1 s), lighting thread, local pipe, web app and remote, installer. |
| `rig-tray` | Tray icon, quick panel and app window (tao + wry/WebView2 + tray-icon). |
| `rigctl` | Command line: `status`, `profile <name>`, `pause`, `resume`, `config`, `history`. |
| `rig-probe` | Read-only hardware probes and explicit test tools (`spin-test`, `light-test`, `light-diag`, `light-set`, `gpu-light`). |

## Install

Requires [PawnIO](https://pawnio.eu/) 2.x (signed driver used for the fan chip) and the
WebView2 runtime (part of Windows 11).

```powershell
cargo build --release
# as administrator:
& .\target\release\rig-service.exe install
```

`install` copies `rig-service.exe`, `rig-tray.exe` and `rigctl.exe` to
`C:\Program Files\RigControl`, registers an auto-start service that restarts itself if it
crashes, starts the tray icon for everyone who signs in, and adds a firewall rule for
port 47200 on **private** networks only. `rig-service.exe uninstall` removes all of it and
hands the fans back to the BIOS.

Files: settings `C:\ProgramData\RigControl\config.toml`, log `service.log`, hourly history
`history.jsonl`, paired devices `devices.json`. The tray keeps its web view data in
`%LOCALAPPDATA%\RigControl`.

To try it without installing: `rig-service.exe console 60` (as administrator for fans;
without admin only lighting and GPU readings work). It prints the app's address.

## Phone / iPad remote

1. Settings → iPad remote → on. The service then also listens on the home network.
2. Tray icon → QR button (or Settings → Pair a device). Scan it, or open
   `http://<pc-name>.local:47200` (or the PC's IP) and type the 6-digit code.

Windows must treat the network as **Private** (Settings → Network → network profile),
otherwise it blocks incoming connections. Codes last 10 minutes and allow 5 tries.
Addresses outside private ranges are always refused.

## Security

- The pipe `\\.\pipe\rigcontrol` accepts only local connections from SYSTEM,
  administrators and the signed-in user.
- The web API needs a token from `C:\ProgramData\RigControl\ui-token` (readable by people
  signed in to the PC, not by websites), so a web page can't change fan settings.
- Paired devices get their own token and can only read status and change profile and
  lights. Fan curves, safety and settings are PC-only.

## Hardware support

| Part | How | Notes |
|---|---|---|
| Nuvoton NCT6799D (fans, board temps) | PawnIO `LpcIO` module | Register map after LibreHardwareMonitor and Linux `nct6775`. |
| Ryzen 9000 temperature | PawnIO `AMDFamily17` module, SMN `0x59800` | |
| Radeon RX 9000 temperatures | `atiadlxx.dll`, `ADL2_New_QueryPMLogData_Get` | No admin needed. |
| ASRock Polychrome USB (26CE:01A2) | HID | Protocol facts from OpenRGB's documentation and source; independent implementation. |
| Sapphire "Nitro Glow v3" GPU lighting | ADL I2C, address 0x28 | Only `gpu_follows_cable` (register 0x0F) is written, and only on cards whose PCI IDs are listed. |

## Building and testing

Rust (MSVC toolchain) and the Visual Studio C++ build tools.

```powershell
cargo test --workspace
cargo build --release
```

## Third-party

- `crates/rig-hw/modules/*.bin`: PawnIO.Modules 0.2.12 (signed), LGPL-2.1, see
  `crates/rig-hw/modules/COPYING-PawnIO.Modules`.
- Super I/O register maps follow LibreHardwareMonitor (MPL-2.0) and the Linux `nct6775`
  driver; lighting protocols follow OpenRGB (GPL-2.0). No code was copied from them.

## Licence

MIT, see [LICENSE](LICENSE).
