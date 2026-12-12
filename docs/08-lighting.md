# 8. Lighting

### 8.1 Choosing direct USB over OpenRGB (07:53)

The owner said "start on the lighting". The first plan was RigControl talking to OpenRGB's SDK server. Instead, a subagent read OpenRGB's `ASRockPolychromeUSBController` source, and Claude wrote an **independent native Rust HID driver**:
- `hid.rs`: SetupDi enumeration, `CreateFileW` with overlapped I/O, a 500 ms write timeout, and `CancelIo` on read timeout
- `polychrome.rs`: the controller itself

That made **OpenRGB unnecessary**: one less background program, and the lighting needs no admin rights.

The owner briefly thought the light controller "isn't usb", since the hub plugs into a fan header, an ARGB header and SATA. Claude explained that the board's own lighting chip is on internal USB and feeds the hub. The owner: "so the hub is connected to a hub got you".

**Polychrome protocol as implemented**

*Packets and commands*
- Every command is a **65-byte output report**: report ID 0 at byte [0], command at [1]. Each is answered by an input report.
- 0x10 SET_ZONE: [3] = zone, [4] = mode, [5..7] = colour **in G, R, B order**, [8] = speed, [9] = 0xFF
- 0x11 READ_ZONE
- 0x14 READ_HEADER and 0x15 WRITE_HEADER. Header configs: 1 = present mask, 2 = LED counts, 3 = RG-swap mask.
- **0x12 COMMIT (write to flash) is never sent.** Settings don't survive a full power-off by design.

*Zones and modes*
- Zone indices: 0 RGB_LED1, 1 RGB_LED2, 2 ADDR_LED1, 3 ADDR_LED2, 4 PCH, 5 IO, 6 PCB, 7 ADDR_LED3. A count of 0x1E means "absent".
- Modes: Off 0x00, Static 0x01, Breathing 0x02, Strobe 0x03, Spectrum 0x04, Random 0x05, Wave 0x07, Rainbow 0x0E, **Direct 0x0F**. Speed 0x00 is fastest, 0xFF slowest.

*Direct (per-LED) stream*
- The first packet has [3] = 0xFF, [4] = **0xE3**, [7] = 0xFF, and 18 LEDs of data from [9].
- Following packets have [4] = **0xE4** and 19 LEDs from [5].
- Every packet ends with byte [64] = 0x65.

### 8.2 The report-ID offset bug

The first read-only `light-probe` showed nonsense: only "RGB_LED1, 2 LEDs, mode 0x00, colour #000E00, speed 0xff".

**Cause.** Windows `ReadFile` on a HID device returns the report ID as the first byte. OpenRGB uses hidapi, which strips it. So every reply field sat **one byte later** than in OpenRGB's code: the echoed query is at [4] and the data starts at [5].

**Fix.** After shifting every reply offset by one, the probe printed sensible data:

| | Value |
|---|---|
| Present mask | 0x8d: RGB_LED1, ADDR_LED1, ADDR_LED2, ADDR_LED3 |
| LED counts | 1, 80, 80, 80 (80 is the board default for each ARGB header) |
| Every zone | mode 0x0E (Rainbow), colour #0000FF, speed 0x80 |
| RG-swap mask | 0x8d |

The board itself has no other lights; it reports only these four headers.

### 8.3 First light test: "just cycling colours"

`light-test` on ADDR_LED3 did three things:
1. 5 s of board-run static green. The one-off write took 3.9 ms.
2. 15 s of a multi-green pulse streamed from the PC.
3. Put the zone back exactly as it was.

| Run | Frames | Frame rate | Send per frame | CPU |
|---|---|---|---|---|
| Normal | 173 in 15.1 s | 11.5 fps | 87 ms avg, 91 ms worst | 0.019% of PC |
| `--pipeline` (write all packets, then read the acks) | 212 in 15.1 s | 14.1 fps | 71 ms avg | 0.026% of PC |

**Why 14 fps is the ceiling.** A full frame is **17 packets**, because ADDR_LED3 comes last in the stream and every frame has to carry ADDR_LED1 and ADDR_LED2 as well, even though they're empty.

**What the owner saw.** The fans showed "just cycling colours" the whole time.

**Diagnosis.** `light-diag` set each ARGB header to static green and read it back. All three stored it exactly. For example, ADDR_LED3 read back `… 07 01 6b 2e 45`: zone 7, mode 01 (static), G = 6b, R = 2e, B = 45. So the chip was accepting and storing the writes, but the fans weren't following the board.

**Likely cause.** Claude's first theory was that the hub was running its own effect and needed a button press to switch to motherboard sync.

### 8.4 The hub with no button, and its ARGB lead

**No button.** At 09:12, after a gap of about 70 minutes in the transcript, the owner reported "No button". Claude's three suspects:
1. the case's LED button might be wired to the hub
2. **the hub's 3-pin ARGB lead isn't plugged into the board**
3. the lead is in the 4-pin 12 V RGB header, which would risk damaging the LEDs

The owner ran `light-diag.exe 5` from their own terminal; Claude read the terminal output. The owner then wrote "yea nothing lets try just green and leave it there".

**Leaving the board green.** Claude wrote `light-set`, which sets every header to one colour and doesn't restore anything. It set RGB_LED1, ADDR_LED1, ADDR_LED2 and ADDR_LED3 to static **#00C850**.

**The fans changed.** The owner then said the fans were "set one colour but its more cyan", meaning the fans were now following the board. Claude's memory notes record the conclusion: the hub "only follows the board once its 3-pin lead is plugged into an ADDR_LED header".

**Unclear.** The transcript doesn't show exactly when or how the lead was connected. It's implied to have happened between the "No button" exchange and the cyan report.

### 8.5 Cyan vs green

Claude saw two possible causes:
- **Too much blue.** #00C850 is about one-third blue, and blue LEDs are the strongest of the three.
- **Wrong channel order.** The board's original RG-swap flag might be relevant. `set_mode` sets the swap mask to 0 first.

**Test.** Set everything to pure **#00FF00**. The owner: "yep they are green".

**Conclusion.** The channel order was right; the blue was the problem. Rule adopted: **keep blue very low in palettes** for these LEDs. Interim low-blue shades were #0A6E1E, #1E9628, #00FF00 and #5AFF14.

### 8.6 GPU lighting: Sapphire Nitro Glow v3 over I2C

**The problem.** The owner: "gpu is not but", meaning the card wasn't green, even though its cable was on hub port 8. Claude searched the web and found that the Sapphire PURE has an "External ARGB Control Sync" setting, normally set in Sapphire TriXX. At first it suggested the owner install TriXX.

**The owner's request.** "yea the cable is in can you set it to external or directly control the argb on the video card".

**Protocol.** A subagent read OpenRGB's `SapphireNitroGlowV3Controller`:
- detector entry: "Sapphire Radeon RX 9060 XT Pure", AMD Navi 44 0x7590, Sapphire subvendor 0x1DA2, subdevice 0x493E
- chip at **I2C address 0x28** on the card's OEM I2C line
- registers:
  - **0x0F = external control** (1 = follow the ARGB cable, 0 = the card's own effects)
  - 0x10 = mode (0x00 rainbow … 0x06 custom/static, 0x07 off)
  - 0x1A, 0x1B, 0x1C = R, G, B
  - 0x3E = brightness
- every access is a single-byte SMBus read or write
- The subagent flagged the subdevice ID 0x493E as unverified, because it came from a truncated read of OpenRGB's PCI ID file. The card itself reported (7590, 1da2, 493e), which matched.

**Implementation.** Claude added I2C through ADL (`ADL2_Display_WriteAndReadI2C`) to `amd_gpu.rs`, plus a `gpu-light` tool:
- `gpu-light` reads the state
- `gpu-light external` makes the card follow the cable
- `gpu-light own` gives the card back its own effect

It only talks to the card after confirming those exact IDs, and only writes if the chip's reads make sense.

**Before:** external control **off** (the card running its own rainbow), colour 255,255,255, brightness 6.

**After `gpu-light external`:** external control **on**. The owner: "Yes, it's green".

**Cable or chip?** The owner asked "are you using the cable or the chip for the gpu light". Claude's answer:
- The **colour comes over the cable** from the board, through the hub's port 8.
- The chip was written to **once**, with the single setting "follow the cable".
- The service re-sends that setting once at each start, in case the card forgets it after a power-off. That hadn't been checked yet.
- Driving the card directly is possible, but it's one colour for the whole card, so following the cable was kept.

**Future idea.** The owner suggested building an **ESP32-based hub** with Alex, "make all 8 ports addressable", as a shared maker project. Claude saved it as a future idea and kept the lighting code ready for a second output device.

### 8.7 Forest pulse, version 1: "like a alarm"

The owner said "yes build the forest pulse" at 09:22. Claude built:
- `rig-core/src/lighting.rs`, the effect engine, with 5 new tests
- `rig-service/src/lights.rs`, the service's lighting thread

**Design**
- **Zero-cost effects run on the board.** Anything the board can do itself (static, breathing, rainbow, off, and the night schedule's off) is sent once, then costs nothing.
- **Only the multi-green pulse is streamed.** Each LED drifts slowly through five greens, with neighbouring LEDs offset so each fan shows several shades. The whole set "breathes".
- **First settings:**
  - palette #0A5A14, #1E9628, #00D21E, #5AFF14, #28B432
  - breathing between 30% and 100% brightness
  - one breath ≈ 6.75 s on Balanced and ≈ 5 s on Gaming
  - frames every 80 ms (12.5 fps)
- **On stop,** the board was left running its own breathing green.
- **At start,** the service re-applies the GPU "follow cable" setting if needed. It was already set.

**Old palettes in saved config.** Older Forest palettes in config.toml are migrated automatically. Saving failed without admin rights ("Access is denied. (os error 5)"), so the new palette was used in memory for each run.

**Test.** The 60-second run, without admin, so no fan control, logged 748 frames at a steady 12.5 fps, 43 ms average and 47 ms worst per frame. The whole service used 0.029% of the PC's CPU and 11.5 MB.

**The owner's verdict (09:29).** "its pulsiing blueishgreen to off, and the pulse is way to fast". They wanted **20–40-second loops**, "more suttles", because "this is like a alarm going off".

**What Claude did about it.** The fix comments in the code show it concluded that the board-run breathing fallback "is fast and fades to black". The streamed frames may not have been showing at all, as the next steps suggest.

### 8.8 Forest pulse, version 2: slowing down, and the stream not showing

**Changes**
- `FRAME_MS` went from 80 to **160** (6.25 fps), enough for a slow swell.
- `BREATH_FLOOR` = **0.55**, so brightness swells between 55% and 100%.
- Breath period = **40 − (speed − 1) × 20 / 9 seconds**. Speed 1 gives 40 s and speed 10 gives 20 s; Balanced is about **33 s**.
- **All blue removed:** Forest = #0A5A00, #1E9600, #00D200, #50E600, #28B400.
- **Stop fallback** changed to a **still static green** instead of the board's fast breathing.

**Three live runs of 90 s each**
1. With `full_frames = false` (stop sending packets after the last lit LED): owner reported "off at the moment".
   - Fix: `full_frames = true`. Claude's comment in the code: "The board only shows a frame once the whole stream has arrived".
   - Rebuilding first failed with "Access is denied", because the running service had the exe locked. Claude waited for the run to finish.
2. With full frames: owner reported "it was green is off now" and "no breath". The green was the static fallback from the previous stop.
   - The log showed 562 frames in 90 s (6.2 fps), send avg 70.8 ms. So the frames were being sent but not shown.
3. A subagent read OpenRGB's Direct-mode code in detail. It showed two things RigControl was doing differently:
   - **OpenRGB switches every present zone into Direct mode (0x0F)**, not just the target zone, after clearing RG-swap.
   - **OpenRGB packs the LEDs back to back** at each zone's configured count, in zone order. Zero padding goes at the end, up to (sum of every zone's max LEDs + 8) × 3 bytes. RigControl had instead been padding each addressable zone to 100 LEDs in place.

   Claude changed `polychrome.rs` to do both: every zone into direct mode, with zones that have no frame sent black, and the OpenRGB layout.

**Result (09:35).** The owner: "its breathing now slow green but its hard to pick up but working".

Measured over 90 s: 562 frames (6.2 fps, steady), 70.8 ms average and 86.6 ms worst per frame. The service used 0.0195% of the PC's CPU and 11.4 MB.

Claude offered a deeper breath, down to about 35%, and a "pulse depth" setting. The owner: **"Keep it as is"**.

Test count after lighting: 38 tests (31 in rig-core).