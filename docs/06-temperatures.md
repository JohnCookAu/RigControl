# 6. Temperatures

### 6.1 Ryzen

Read through SMN as described in 5.3. Tctl matched LibreHardwareMonitor to within 0.5 °C.

### 6.2 "Why no gpu temp?" (07:38)

**The question.** The service's first status line showed "GPU --". The owner asked why there was no GPU temperature.

**Claude's explanation**
- The CPU, board and fan readings come from motherboard chips through PawnIO.
- The GPU temperature lives inside the card and is normally read through **AMD's Display Library (ADL, `atiadlxx.dll`)**, which comes with the Radeon driver.
- Until it was added, the case fans' "hottest of CPU and GPU" source only saw the CPU, and the 85 °C rule only watched the CPU.
- One open question was whether ADL works from a service running as SYSTEM. The fallback plan was for the tray app to read it and pass it on.

**Decision.** Claude also explained "whats lighting?". The owner chose **"GPU temp first, then lighting"**.

### 6.3 ADL implementation (`rig-hw/src/amd_gpu.rs`)

A subagent read AMD's `display-library` headers on GitHub (`adl_structures.h` and related files) to get exact layouts.

**Call sequence**
1. `ADL2_Main_Control_Create(malloc_callback, 1, &ctx)`. The malloc callback uses libc malloc.
2. `ADL2_Adapter_NumberOfAdapters_Get`
3. `ADL2_Adapter_AdapterInfo_Get`
4. `ADL2_New_QueryPMLogData_Get`
5. `ADL2_Main_Control_Destroy`

**Struct sizes, checked by unit tests**
- `AdapterInfo` = **1,572 bytes** (ADL_MAX_PATH = 256).
- PMLog output = an int size plus **256 × {supported, value}**, which is 4 + 256 × 8 bytes.

**PMLog sensor indices**
- EDGE = 8
- MEM = 9
- FAN_RPM = 14
- HOTSPOT = 27
- GFX = 28

Values are raw °C. Readings outside 0–150 are rejected.

**Choosing the adapter**
- The vendor is parsed from the UDID string ("PCI_VEN_1002").
- Adapters are de-duplicated by bus number.
- **The integrated GPU is skipped.** ADL listed "AMD Radeon(TM) Graphics" (index 0, bus 18) and "AMD Radeon RX 9060 XT" (index 5, bus 3). The Ryzen's iGPU is filtered out by name.
- For fan curves the app uses **hot spot, else core**.

**Results**
- **No admin needed.** A probe as a normal user, while PawnIO was refusing access, read **GPU core 49 °C, hot spot 52 °C, memory 46 °C, fan 0 rpm**.
- In a 20-second service run: **GPU 53.0 °C**, with case fans following the hotter of CPU and GPU. The log said "GPU temperature from AMD Radeon RX 9060 XT".
- The service retries opening ADL every 30 s if it fails, and reconnects 5 s after a read error.
- **Under SYSTEM:** confirmed working after the real install at 09:53 (GPU 57 °C in `rigctl status`).

rig-hw had 8 tests after this.