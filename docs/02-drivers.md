# 2. Driver setup

**ASRock's site was blocked.** The ASRock product page returned an Incapsula "Request unsuccessful" block in the browser and empty content to a web-fetch subagent. The Claude-in-Chrome extension timed out, because Chrome wasn't installed yet. Claude switched to the built-in browser pane and got the drivers from AMD and Microsoft instead.

**AMD chipset driver**
- Package: **AMD Chipset Software 8.11.26.148**, listed as 79 MB and released 2026-12-03, from amd.com's B850 page.
- The download link was pulled from the page with JavaScript, and the file was fetched with `Invoke-WebRequest` using a `Referer: https://www.amd.com/` header. It came to 78.4 MB.
- Claude asked first, because the Download button implies accepting AMD's EULA. The owner replied "Yes, install both".
- Authenticode signature: valid, Advanced Micro Devices.

**Realtek Wi-Fi driver**
- Source: the **Microsoft Update Catalog**, searched for `VEN_10EC&DEV_8922`.
- Claude got the real .cab URL by POSTing to `DownloadDialog.aspx` with the update ID.
- First bug: `$urls[0]` on a string returned a single character ("Cannot convert value "h" to type System.Uri"), so Claude used the URL directly.
- The .cab was 4.2 MB, driver **6102.24.149.0** (`netrtwlane711.inf`), with a catalog signed by Microsoft Windows Hardware Compatibility Publisher.

**Install**
- One elevated script ran `pnputil /add-driver` for the Wi-Fi driver. It published as `oem21.inf` and installed on the device.
- The same script ran the AMD installer silently.
- **The AMD installer exited with code 2.** AMD's own log (`C:\AMD\Chipset_Software\Logs\AMD_Chipset_Software_Install.log`) said "Installation operation completed successfully", so code 2 was read as "restart required".

**Result**
- Device Manager showed no problem devices.
- The Wi-Fi adapter appeared, alongside a few "Not Present" ghost Wi-Fi entries (Wi-Fi 2, 4 and 5).
- The owner restarted at about 06:54. After the restart there were still zero problem devices.