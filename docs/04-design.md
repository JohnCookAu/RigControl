# 4. Deciding to build it, design principles and the mockup

### 4.1 From "wrap OpenRGB + LHM in C#" to "pure Rust"

**First check of what works (06:56)**
- OpenRGB saw both lighting devices without admin rights. Its SMBus/I2C "permission denied" warnings were ignored, because the RAM has no RGB.
- A read-only PowerShell probe that loaded `LibreHardwareMonitorLib.dll` as admin listed the NCT6799D's 7 fan controls:
  - fans #2 and #4 at about 1,250 rpm and 54% duty
  - fan #5 at 599 rpm and 26% duty
  - the CPU at 62 °C and the GPU at 42 °C, with the GPU fan at 0 rpm in zero-RPM mode

**Claude's first proposal**
- a C# / .NET 8 WPF app
- OpenRGB's SDK server for lighting
- LibreHardwareMonitorLib for fans
- a background service plus a tray app
- safety rules: a minimum fan speed, BIOS fallback on any failure, all fans 100% above 85 °C

**The owner's decisions**
- At 07:09: the wiring notes are a starting configuration only ("we should be able to change things around"), and the app should be built in Rust.
- Claude then offered Tauri + a Rust service + the `openrgb` crate. For fans it gave a choice: a small C# LibreHardwareMonitor helper (recommended), or pure Rust on PawnIO.
- At 07:12 the owner chose: **"pure rust rewrite what ever you need"**. That meant no LibreHardwareMonitor sidecar and, as the build went on, no OpenRGB either.

### 4.2 Design principles stated by the owner

1. **Look.** Alex is 16. The owner didn't want it "outlandish and flashie", but it should look nice: "function over form", minimalist, "modern office design". The PC is **white and wood**.
2. **Alex's lights** should "pulse different shades of green".
3. **Everything configurable.** Fan channels, headers, lighting zones and palettes can all be changed. Green is just Alex's profile, and he can pick any colour.
4. **Windows service plus a system tray app** (07:16).
5. **Night schedule** (07:17): lights off at night and on in the morning, per profile.
6. **iPad web remote** (about 07:18, in the owner's words a "crazy idea"): run a web server so Alex can use the app from his iPad.
7. **QR code** (07:33): the IP might move, and talking to home DNS "is a bit much". The owner also asked to "do the qr code on the design before you do any code".
8. **Sensors/metrics tab** (07:41): the last 5–10 minutes of data plus hourly averages, but only if it won't hurt performance.
9. **Performance is paramount** (about 07:43). In the owner's words, performance and system impact "are of utter importance". If sensor logging cost much, the app should be tuned.

### 4.3 The mockup (Claude design canvas artifact)

The design tool's default design system didn't fit, so Claude made a look for this PC:
- warm white background (#F6F4EF) with white cards
- an oak-coloured app icon (#B4875A)
- forest green for anything active (#2E6B45)
- Inter type, no glow or gradients

**Screens, in the order they were built**
1. **Overview** (07:14):
   - CPU, GPU and board temperature tiles (62/42/37 °C, real readings)
   - the three fan channels as wired
   - a fan-curve graph with an "85° full speed" line
   - a Quiet / Balanced / Gaming switch
   - the safety line "min 20%, 100% above 85 °C"
2. **Lighting** (07:15):
   - live "Forest pulse" preview rings using Pine, Forest, Fern, Sage and Mint greens
   - effect buttons, shade swatches, and speed and brightness sliders
3. **First round of changes** (07:16–07:18). The owner wrote "mock up looks amazing", then asked for:
   - **palettes**: Forest, Ocean, Ember, Oak (woods and cream to match the case) and Custom, with a "+" colour picker holding up to 8 custom shades
   - separate lighting per profile
   - a **System tray** screen: temperatures, case fan speed, the profile switch, lights on/off, and "Open app"
   - a **Night schedule** card: example times 10:30 PM off and 7:00 AM on, per-day buttons, and an on/off switch. Only the lights turn off; the fans keep running.
4. **QR code** (07:34–07:36):
   - The owner sent a screenshot of the tray flyout's top-right corner: "thinking small qr code in the corner".
   - Claude added a 44 × 44 QR button that opens an "Open on iPad" panel with a larger code.
   - The address shown was the PC's mDNS `.local` name, port 8080 in the mockup. The real app later used port 47200.
   - The QR pattern was illustrative only, not scannable.
5. **All the remaining screens** (07:42–07:50). The owner asked for "the design on all the interfaces". Claude added:
   - **Sensors**: 10-minute, today and 7-day charts, plus a min/avg/max table
   - **Fans**: a curve editor per channel. The GPU fans are shown as read-only, "run by the card".
   - **Profiles**: Claude added its own unrequested idea, an "auto Gaming while a game runs" toggle, shown switched off.
   - **Settings**: measured performance, sensor history, the iPad remote and paired devices, safety, general, and hardware (with "Count the LEDs").
   - **iPad Remote**: temperatures, profile, lights on/off, palette and brightness. Curves and safety settings are PC-only.
   - Sparklines on the Overview tiles
   - a shared sidebar generated by a small PowerShell script (`nav.ps1`)
6. **"Why 2 QR codes?"** (07:52). The owner sent a screenshot showing the small corner code and the open panel's large code at once. That happened because the mockup's default state had the panel open.
   - Fix: the menu now opens with only the small corner code.
   - Clicking it opens the panel, and the corner button turns into a ×.
   - Only one code is ever visible.

**Checking the mockup**
- The built-in browser pane wasn't signed in to claude.ai, so Claude couldn't view the published canvas.
- Node wasn't installed, so the scripts couldn't be run locally that way either.
- Instead, Claude pulled each screen's logic into a test HTML file and ran it in **headless Edge** (`msedge --headless=new --dump-dom`). All 8 screens passed, including clicking every option once.

**Answer to "can we control the GPU fan as well?"**
- Yes, through AMD's driver, but Claude recommended leaving the GPU fans to the card.
- Sapphire tunes them for that cooler, they stop below about 55 °C, and two programs changing the same fan curve (RigControl and Adrenalin) could fight.
- RigControl shows GPU fan RPM as read-only. The owner never explicitly answered this question.