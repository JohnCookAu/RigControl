# 5. Fan control

### 5.1 Project layout (`C:\Dev\RigControl`, Cargo workspace, MIT)

| Crate | Role |
|---|---|
| `rig-core` | Config (TOML), fan curves, safety rules, control logic, IPC types, lighting effects, sensor history. No hardware access, unit-tested. |
| `rig-hw` | Hardware: PawnIO wrapper, named mutexes, LPC/Super I/O, NCT6799D, Ryzen SMN temperatures, AMD ADL (GPU temperature and I2C), HID, Polychrome |
| `rig-probe` | Read-only probe plus explicit test tools: `spin-test`, `light-probe`, `light-test`, `light-diag`, `light-set`, `gpu-light` |
| `rig-service` | Windows service: control loop, named pipe, BIOS state persistence, lighting thread, web server and UI, installer |
| `rigctl` | Command-line client: `status`, `profile <name>`, `pause`, `resume`, `config` |
| `rig-tray` | Tray icon plus web-view windows (added later) |

- Workspace dependencies: serde, toml 0.8, serde_json, thiserror 2, libloading 0.8, windows-sys 0.59, windows-service 0.7.
- Release profile: LTO, `codegen-units=1`.

### 5.2 PawnIO

- PawnIO is a signed kernel driver that runs small, signed "modules". OpenRGB's installer had already installed it.
- `C:\Program Files\PawnIO` contains `PawnIOLib.dll` and `PawnIOLib.h`. Claude used its C API (`pawnio_open`, `pawnio_load`, `pawnio_execute`, `pawnio_close`, all returning HRESULT) through `libloading`.
- A research subagent noted that LibreHardwareMonitor talks to `\\?\GLOBALROOT\Device\PawnIO` with raw `DeviceIoControl` instead. RigControl uses the DLL.
- Modules came from the **PawnIO.Modules 0.2.12** release zip on GitHub. Claude checked the zip's SHA-256 against the release page (match: true), then copied `LpcIO.bin` and `AMDFamily17.bin` into the repo with their LGPL-2.1 licence file.
- **Opening PawnIO needs admin.** Without it, `pawnio_open` returns HRESULT 0x80070005. RigControl adds "(run as administrator)" to that error message.
- **Locks shared with other tools.** RigControl takes the same global mutexes as HWiNFO, OpenRGB and LibreHardwareMonitor: `Global\Access_ISABUS.HTP.Method` for Super I/O and `Global\Access_PCI` for SMN.

### 5.3 NCT6799D access and registers

Register facts came from LibreHardwareMonitor's `Nct677X.cs` and `LpcIO.cs`, and the PawnIO `LpcIO.p` source, all read by a subagent.

**Entering and finding the chip**
- Enter config mode by writing 0x87 twice to port 0x2E; exit with 0xAA.
- Chip ID is at register 0x20: 0xD8 with revision 0x02, so 0xD802 = NCT6799D.
- Select logical device 0x0B, then read the base address from register 0x60 (16-bit), twice, to check it's stable. Result: **0x0290**.
- **IO-space lock:** clear bit 0x10 of register 0x28, as LibreHardwareMonitor does. This was the only write the read-only probe made.

**Reading and writing**
- Index port = base + 5; data port = base + 6. Select the bank by writing 0x4E to the index port.
- Fan count registers: 0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC. RPM = 1,350,000 / count, where count = hi << 5 | (lo & 0x1F).
- PWM output (current duty): 0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09.
- PWM command: 0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09.
- Mode registers: 0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02. **0x00 = manual. The BIOS value 0x42 = Smart Fan.**
- Setting a duty saves the BIOS mode and command first, writes mode 0, then writes the command. Releasing a fan restores both.

**Ryzen temperatures (AMDFamily17 module, `ioctl_read_smn`)**
- Tctl: SMN 0x59800, value = (raw >> 21) × 0.125, minus 49 if bit 0x80000 is set or (raw & 0x30000) == 0x30000.
- CCD temperatures: SMN 0x59B08 + i × 4, value = (raw & 0xFFF) × 0.125 − 305.
- The module supports families 0x17 to 0x1A, so Zen 5 is covered.

**Bugs on the way**
- Rust **E0505**, "cannot move out of `isa` because it is borrowed", in `nct6799::detect`. Fix: name the mutex guard and `drop(guard)` before returning.
- The first probe showed a TSENSOR source 31 reading 100 °C, plus duplicate sources. Fix: skip source 0, source 31 and duplicates.

### 5.4 First read-only probe vs LibreHardwareMonitor

Both ran elevated at the same moment through a compare script.

| | RigControl (Rust) | LibreHardwareMonitor |
|---|---|---|
| Fan #2 | 1,264 rpm | 1,268 rpm |
| Fan #4 | 1,245 rpm | 1,249 rpm |
| Fan #5 (case hub) | 580 rpm | 584 rpm |
| CPU Tctl | 61.0 °C | 61.5 °C |

- The raw probe showed mode register 0x42 on outputs 1–5 and 7, and 0x00 on output 6.
- Temperatures: PECI_0, CPUTIN and AUXTIN0 all at 63 °C (source 8); SYSTIN at 36.5 °C (source 1, the board).
- Test count at this point: 19 rig-core tests and 5 rig-hw tests (24 total).

### 5.5 Spin test (07:28, owner consented: "Yes, run spin test")

`spin-test.exe`, run elevated, did this for each output with a spinning fan:
1. set the duty to 100% for 8 s and measure every fan
2. release the output back to the BIOS
3. wait 10 s to settle
4. check the mode register was restored

It only ever raised fan speeds, and the CPU fans never dropped below 40%.

Outputs with a spinning fan: #2, #4 and #5.

| Output | BIOS state before | At 100% | Other fans | Afterwards |
|---|---|---|---|---|
| #2 | duty 58%, mode 0x42 | 1,383 → 2,100 rpm (+717) | #4 −68, #5 +6 | mode 0x42 restored, duty 49%, 1,195 rpm |
| #4 | duty 50%, mode 0x42 | 1,164 → 1,880 rpm (+716) | #2 +62, #5 −25 | mode 0x42 restored, duty 57%, 1,240 rpm |
| #5 | duty 30%, mode 0x42 | 585 → 1,512 rpm | — | mode 0x42 restored |

What this showed:
- The two CPU fans are on **separate headers**, not a splitter.
- The **CHA_FAN1 hub is in PWM mode**, which closed both open items in the wiring notes.
- Handing fans back to the BIOS works.
- The CPU stayed at 58–61 °C throughout.

Mapping output #2 to CPU_FAN1 and #4 to CPU_FAN2 follows the chip's standard wiring and wasn't checked by eye. It only affects labels.

Default channels:
- `cpu_mid`: "CPU cooler · middle", CPU_FAN1, 28 mm, chip index 1
- `cpu_front`: "CPU cooler · front", CPU_FAN2, 15 mm slim, chip index 3
- `case`: "Case fans", CHA_FAN1, "7 fans on hub · speed from rear fan", chip index 4

### 5.6 Safety rules (rig-core `safety.rs`)

- **Minimum duty 20%.**
- **Panic:** above **85 °C** every fan goes to 100%. The panic holds until the temperature is at or below **80 °C** (5 °C hysteresis).
- **Smooth slow-down:** fan speed rises immediately but **eases down by at most 5% per tick**.
- **Missing readings:** a missing temperature sets the fan to 100%. **Three missed readings in a row hand the fan back to the BIOS.**
- **Unmanaged channels:** a disabled channel, or one not in the active profile, is handed back to the BIOS.
- **Crash recovery:** while the service controls any fan, the saved BIOS mode and command values are written atomically to `C:\ProgramData\RigControl\bios-fan-state.toml`. On the next start, `BiosState::recover` restores them and deletes the file, so even a hard crash is put right.

Curves are linear between points, flat beyond the end points, and return 100% for an empty curve or NaN. The default Balanced CPU curve is (30 °C, 25%), (50, 35), (65, 58), (75, 75), (85, 100).

### 5.7 Service architecture

**The control loop**
- `rig-service` runs a worker that ticks once per second:
  1. read temperatures and fans
  2. run the profile's curves through the safety rules
  3. drive the chip
  4. publish a status snapshot
- Hardware is reopened every 10 s if it isn't available.
- CPU temperature comes from Tctl, falling back to NCT source 8. Board temperature comes from NCT SYSTIN (source 1).

**Talking to clients**
- IPC goes over a named pipe, `\\.\pipe\rigcontrol`, with one JSON object per line.
- Its security descriptor is `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)`: full access for SYSTEM and admins, read/write for the interactive user. `PIPE_REJECT_REMOTE_CLIENTS` blocks other machines.
- Requests: Status, GetConfig, SetConfig, SetProfile, Pause, Resume. History and lighting patches were added later.

**Modes and install**
- Commands: `service`, `console [secs]`, `install`, `uninstall`.
- The service is installed as `RigControl`: AutoStart, LocalSystem, restart on failure after 5 s / 30 s / 120 s, failure count reset after 24 h. The executable is copied to `C:\Program Files\RigControl`.
- Data lives in `C:\ProgramData\RigControl`: config.toml, the BIOS state file, and service.log, which rotates at 1 MB.
- `config.toml` is validated on load. A bad file is renamed to `.toml.bad` and the defaults are used instead.

### 5.8 Live fan test (07:36, console mode for 60 s, elevated, driven by `rigctl` from a non-admin window)

| Step | Result |
|---|---|
| Balanced at 58 °C | CPU fans 49% (1,168 / 1,192 rpm), case 42% (847 rpm) |
| `rigctl profile Gaming` | CPU fans 60% (1,395 / 1,353 rpm), case 55.3% (1,024 rpm) |
| `rigctl pause` | "PAUSED (BIOS control)": all fans handed back |
| `rigctl resume` | Back on the Gaming curve |
| Unknown profile name | Rejected with a clear message |
| Back to Balanced | Fans eased down 5% per second |
| Stop at 60 s | Log said "Stopped: all fans handed back to the BIOS", and the BIOS state file was gone |

`rigctl` after the stop printed "RigControl service isn't reachable (… os error 2). Is it running?" That was expected.

Test count at this point: 30 tests (25 in rig-core, 5 in rig-hw).