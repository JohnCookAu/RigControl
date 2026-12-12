# 7. Performance measurements

The owner made system impact a top priority, so the service measures itself. `GetProcessTimes` and `K32GetProcessMemoryInfo` produce an "Own cost" log line every 10 minutes and at stop. It reports average and maximum tick time, CPU as a percentage of one core and of the whole PC (8 cores / 16 threads), and memory.

| When | Tick avg / max | CPU (one core / whole PC) | Memory | Notes |
|---|---|---|---|---|
| 07:46, 60 s, fans + temps + GPU | 3.12 ms / 51.14 ms (60 ticks) | 0.234% / **0.0146%** | 12.1 MB | First measurement |
| 09:27, 60 s, first Forest pulse (no admin, no fans) | — | — / **0.029%** | 11.5 MB | 12.5 fps streamed lighting |
| 09:33, 90 s, slow pulse | 1.01 ms / 13.36 ms (90 ticks) | 0.382% / 0.0239% | 11.3 MB | 6.2 fps |
| 09:36, 90 s, final stream format | 1.13 ms / 21.34 ms | 0.312% / 0.0195% | 11.4 MB | 6.2 fps |
| 09:53, installed service (live status) | — | **0.019%** of the PC | 13.8 MB | Fans + lights + history + web |
| 10-min report before OpenRGB was killed (log ~20:03 local) | 2.41 ms / 42.72 ms (600 ticks) | 0.403% / 0.0252% | 14.4 MB | Lights 3,745 frames / 600 s, 6.2 fps, send avg 70.8 ms, worst 86.6 ms |
| 10-min report after OpenRGB was killed (log ~20:13 local) | 2.35 ms / 3.66 ms (599 ticks) | 0.468% / 0.0293% | 14.5 MB | Lights 6.2 fps, send avg 70.8 ms, worst 71.4 ms |

**The tray app** used **12 MB** idle when started from the build folder, and **21 MB** once installed.

**The board's USB lighting** takes about **4 ms per 65-byte packet**, whatever method is used. Most of the "send time" per frame is the CPU waiting on USB, not working.

**What Claude concluded.** The overhead is far too small to affect games. The sensor-history design was sized to stay small too: about 25 KB in memory and about 100 KB on disk for 30 days. The web UI only polls while its window is visible.

**Possible OpenRGB effect.** After OpenRGB was killed, the worst-case tick dropped from 42.7 ms to 3.7 ms and the worst lighting frame from 86.6 ms to 71.4 ms. The transcript doesn't state the cause, so treat this as an observation, not a proven link.