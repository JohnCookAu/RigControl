# Appendix A: Test counts over time
| Stage | Tests reported |
|---|---|
| Foundation (config, curves, safety; NCT and AMD decoding) | 24 (19 rig-core + 5 rig-hw) |
| Service (control, ipc) | 30 |
| ADL GPU | rig-hw 8 |
| Lighting engine | 38 |
| Slow-pulse change | rig-core 31 |
| History + web + tray | 45 total (Claude's count; per-crate lines showed rig-core 34 and rig-hw 8, the rest elsewhere) |

# Appendix B: Owner decisions, in their own (short) words
- "pure rust rewrite what ever you need"
- "function over form and mimlist but still nice design"
- "do the qr code on the design before you do any code"
- "performance and system impact are of utter importance"
- "GPU temp first, then lighting"
- "lets try just green and leave it there"
- "needs to be a 20second to 40 second loops more suttles"
- "Keep it as is" (55% breathing floor)
- "go with all of them"

# Appendix C: Things the transcript leaves unclear
- **The hub's ARGB lead.** Exactly when and how it was connected to an ADDR_LED header. It's implied, not shown, and happened between 09:12 and 09:14.
- **The first Forest pulse.** Whether the "blueish green to off" the owner saw was the streamed pulse or the board's fallback breathing. The later fixes suggest the stream wasn't visible at that point.
- **GPU "follow cable" setting.** Whether it survives a full power-off wasn't tested. The service re-applies it at each start.
- **Fan moves.** Whether the owner made the suggested changes (top fans to exhaust, splitting intake onto a second header).
- **Burn-in tests.** Whether any benchmarks or burn-in tests were run.
- **Pairing a real iPad.** Not shown. The phone reached the web page, and the owner said it connected, but the iPad pairing step itself isn't recorded.
- **CPU fan header mapping.** Output #2 = CPU_FAN1 and #4 = CPU_FAN2 is inferred from the chip's standard wiring, not seen by eye.
