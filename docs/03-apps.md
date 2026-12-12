# 3. Apps installed

**Main apps (winget)**
- Installed one after another in the background with `winget install --id <id> -e --source winget --silent --accept-package-agreements --accept-source-agreements --disable-interactivity`, with output appended to a log.
- **NanaZip** (`M2Team.NanaZip`): installed.
- **Steam** (`Valve.Steam`): installed.
- **Epic Games Launcher** (`EpicGames.EpicGamesLauncher`): installed.
- **Minecraft Launcher** (`Mojang.MinecraftLauncher`): installed. This one launcher installs both Java and Bedrock once Alex signs in with the Microsoft account that owns the game.
- An earlier `winget search` hit the msstore source agreement prompt (exit 255), so all installs were pinned to `--source winget`.

**Chrome**
- The winget install of `Google.Chrome` (158.0.8127.108) failed with **"Installer hash does not match"** (exit -1978335215). Google updates the MSI more often than the winget manifest's checksum.
- Fix: download `googlechromestandaloneenterprise64.msi` (168.9 MB) from dl.google.com, check the Authenticode signature (valid, Google LLC), and install it with msiexec (exit 0).
- The installers were kept in `Downloads\Drivers` and `Downloads\Installers`.

**PowerShell 7**
- The owner asked to upgrade from "PowerShell 5.5", citing news that it was being deprecated. The version on the PC was actually **Windows PowerShell 5.1.26100.10248**.
- `winget install --id Microsoft.PowerShell` installed **7.7.1**. It landed as an MSIX package under `C:\Program Files\WindowsApps`, not `C:\Program Files\PowerShell\7`, which confused the first checks.
- `pwsh -NoProfile -Command '"pwsh " + $PSVersionTable...'` failed ("The argument '+' is not recognized"); `pwsh -Version` printed "PowerShell 7.7.1".
- Claude explained that 5.1 is built into Windows and stays installed alongside 7.
- The Claude session's own shell stayed on 5.1, although later output from the owner's terminal showed PowerShell 7.7.1.

**Hardware tools (06:55, after the restart)**
- `OpenRGB.OpenRGB` 1.1 required elevation. It brought the **PawnIO 2.2.0** kernel driver with it, which ran as the `PawnIO` service with manual start.
- `LibreHardwareMonitor.LibreHardwareMonitor` was installed as a zip extract (0.9.6, according to the summary).

**Benchmark and burn-in tools (07:13, all exit 0, installed in the background)**

| Tool | winget ID |
|---|---|
| HWiNFO 8.60 | REALiX.HWiNFO |
| CPU-Z 3.02 | CPUID.CPU-Z |
| GPU-Z | TechPowerUp.GPU-Z |
| Cinebench R23 | Maxon.CinebenchR23 |
| OCCT Personal | OCBase.OCCT.Personal |
| Prime95 | mersenne.prime95 |
| FurMark 2 | Geeks3D.FurMark.2 |
| Unigine Superposition | Unigine.SuperpositionBenchmark |
| CrystalDiskMark | CrystalDewWorld.CrystalDiskMark |
| CrystalDiskInfo | CrystalDewWorld.CrystalDiskInfo |

Claude suggested this test order:
1. Check the SSD's health in CrystalDiskInfo.
2. Run Cinebench R23 multi-core while watching HWiNFO.
3. Run OCCT CPU for about 30 minutes, then OCCT memory for about 1 hour.
4. Run FurMark 2 for about 15 minutes.
5. Finish with Superposition and CrystalDiskMark for baseline scores.

It also mentioned MemTest86 from a USB stick, which would erase the stick, and the free 3DMark demo on Steam. The transcript doesn't say whether any of these tests were run.

**Development tools (07:20)**
- `Git.Git` 2.56.1
- VS 2022 Build Tools (C++ tools)
- Rustup, giving **rustc / cargo 1.100.1** on `stable-x86_64-pc-windows-msvc`

Node was never installed.