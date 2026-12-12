# 1. The hardware and how it was found

### 1.1 Starting point

The owner's first message, at 06:43, said the PC was assembled, Windows 11 was installed and fully updated, and nothing else had been installed. They asked, in order, for:
- drivers and hardware setup, since several devices had no driver
- NanaZip and Chrome, then Steam, the Epic launcher, and Minecraft Java and Bedrock
- then "an app to control the settings for his motherboard and lights and fans"

### 1.2 Inventory method

Claude ran PowerShell CIM queries: `Win32_ComputerSystem`, `Win32_BaseBoard`, `Win32_BIOS`, `Win32_Processor`, `Win32_VideoController` and disks. It also listed `Win32_PnPEntity` entries where `ConfigManagerErrorCode -ne 0`, and asked Windows Update for driver offers (there were 0). The Claude shell was not elevated (`Admin: False`). Every later admin step used `Start-Process -Verb RunAs`, so the owner had to accept a UAC prompt each time.

| Component | Found |
|---|---|
| Motherboard | ASRock B850 Challenger WiFi White, AMI BIOS **4.10** (dated 02/10/2026) |
| CPU | AMD Ryzen 7 9700X, 8 cores (Zen 5, family 1Ah, "Granite Ridge") |
| RAM | 31.1 GB usable: 2 × 16 GB Crucial Pro DDR5-6000 (CP16G60C36U5W.M8D3), no RGB |
| GPU | AMD Radeon RX 9060 XT, driver 32.0.31044.16 (already installed by Windows Update). Later identified as a **Sapphire PURE RX 9060 XT**: PCI 1002:7590, subsystem 1DA2:493E. |
| iGPU | "AMD Radeon(TM) Graphics", driver 32.0.21042.62 |
| SSD | Crucial T710 2 TB NVMe (CT2000T710SSD8) |
| Wired network | Realtek Gaming 2.5GbE, working on the inbox driver |
| Bluetooth and audio | Working on generic Windows drivers |
| Wi-Fi | Realtek RTL8922AE Wi-Fi 7 (PCI\VEN_10EC&DEV_8922), **no driver** |

The four "code 28" devices with no driver were:
- `ACPI\VEN_AMDI&DEV_F031`
- `ACPI\VEN_AMDI&DEV_0204`
- `ACPI\VEN_AMDI&DEV_0052`
- the Realtek Wi-Fi card

### 1.3 Fan and lighting hardware, found later

**Fan controller (Super I/O).** LibreHardwareMonitor found a **Nuvoton NCT6799D** Super I/O chip. The details:
- chip ID word 0xD802 at config port 0x2E
- hardware-monitor logical device 0x0B
- monitor base address 0x0290
- 7 PWM outputs

**Board lighting.** The board's lighting controller is an internal USB HID device, ASRock "Polychrome USB", VID 0x26CE / PID 0x01A2. OpenRGB registered it as "ASRock B850 Challenger WiFi White".

**GPU lighting.** OpenRGB also registered the card's own lighting chip as "Sapphire Radeon RX 9060 XT Pure".

### 1.4 The owner's wiring notes

At 07:07 the owner attached a markdown file, "Alex-PC-fan-wiring.md". Its contents:

**Parts**
- Thermalright dual-tower air cooler with 2 fans
- Fractal Design case with a wood front
- Thermalright ARGB fans: 3 top, 3 × 140 mm front, 1 rear
- an 8-port fan/ARGB hub: L1–L8 lighting ports; F1–F3 and F5–F8 fan ports plus a PWM-FAN port (there is no F4)

**Hub inputs**
- ARGB input from motherboard **ADDR_LED3**
- PWM input from **CHA_FAN1**
- power from SATA

**Hub outputs**
- 7 fans on L1–L7 / F1–F7
- the rear fan on the **PWM-FAN** port, which is the only fan that reports RPM
- **GPU lighting on hub port L8**

**Motherboard headers**
- CPU_FAN1: CPU cooler middle fan
- CPU_FAN2: CPU cooler front fan (marked unconfirmed in the notes)
- CHA_FAN1: the hub

**Other notes**
- The hub had been moved off AIO_PUMP because ASRock runs that header at full speed.
- CHA_FAN1 should be set to PWM mode in BIOS FAN-Tastic Tuning.
- The airflow was 6 intakes (3 top, 3 front) against 1 rear exhaust.
- Open items: which header the front CPU fan is on, and whether CHA_FAN1 is really in PWM mode.

**What this changed.** The app went from "7 fan headers" to **3 fan channels**:
- CPU middle fan
- CPU front fan
- "Case fans": 7 fans on the hub, with speed read from the rear fan

It also meant **one lighting zone** (ADDR_LED3). Claude saved these facts to its memory notes.

**Fan-placement advice.** The owner offered to "move some of the fans around". Claude suggested:
- flipping the top-rear and top-middle fans to exhaust (4 in, 3 out)
- optionally splitting the intake fans onto a second CHA_FAN header with a 4-way PWM splitter
- optionally moving the GPU lighting lead to its own ADDR_LED header

The transcript doesn't record whether the owner made any of these changes.

**CPU fan sizes.** Later, at 07:31, the owner confirmed which fan is which:
- **CPU_FAN1** is the middle **28 mm** fan.
- **CPU_FAN2** is the front **15 mm slim** fan.