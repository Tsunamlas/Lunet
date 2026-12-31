<p align="center">
  <a href="https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet-Rust.mp4">
    <picture>
      <source type="image/avif" media="(prefers-reduced-motion: no-preference)" srcset="https://raw.githubusercontent.com/Tsunamlas/Lunet/main/docs/lunet/demo-72.avif">
      <img src="docs/lunet/lunet-cover.png" width="100%" alt="Watch Lunet in action. Start folders, audio, local transcription, weather and Codex usage.">
    </picture>
  </a>
</p>

<p align="center">
  <a href="https://github.com/Tsunamlas/Lunet/releases/latest"><strong>Get Lunet for Windows 11</strong></a> &nbsp; · &nbsp;
  <a href="https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet-Rust.mp4">Full video with sound</a> &nbsp; · &nbsp;
  <a href="docs/FEATURES.md">Visual guide</a> &nbsp; · &nbsp;
  <a href="CHANGELOG.md">What's new</a>
</p>

# Lunet

A native taskbar for **Windows 11 x64**, built in **Rust** on the foundations of [Smooth](https://github.com/fursonek/smooth). Keep the controls you use beside your apps, move them one at a time, and choose a single bar or floating groups. Try it alongside the Windows taskbar before switching.

## Choose a download

| [GitHub Releases](https://github.com/Tsunamlas/Lunet/releases/latest) | How to use it |
| --- | --- |
| [**Lunet-Portable.exe**](https://github.com/Tsunamlas/Lunet/releases/latest/download/Lunet-Portable.exe) | Save it in a writable folder and run it. Keep the adjacent `Lunet-Data` folder when moving or updating. Includes the CodeBurn helper. |
| [**Lunet.exe**](https://github.com/Tsunamlas/Lunet/releases/latest/download/Lunet.exe) | Smaller desktop build. Run `./Lunet.exe --install` in PowerShell to install for your Windows account. CodeBurn uses a separate local installation. |

**First run** · Try `./Lunet.exe --try` or `./Lunet-Portable.exe --try` to keep the original taskbar and keyboard shortcuts. To switch back, right-click the bar and choose **Quit**. If you need to restore Explorer's taskbar, run the same executable with `--restore`.

**Updating** · Starting with 0.7.9, Lunet checks GitHub Releases and asks before installing. Use **Settings → About** to check manually or turn off checks. The updater verifies the signed manifest for your edition, the download size and the executable’s SHA-256.

**Windows SmartScreen** · The 0.7.10 EXEs do not have a Windows publisher signature (Authenticode). [SmartScreen may warn about an unrecognized app](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation). Download only from this repository. In PowerShell, run `Get-FileHash .\Lunet-Portable.exe -Algorithm SHA256` or substitute `Lunet.exe`. Compare the result with the matching line in `SHA256SUMS.txt` from the **same release**. A match confirms the file matches the published bytes. It cannot verify a publisher's identity. If the hash differs, do not run the file.

## Why Lunet?

Lunet builds on [Smooth 0.6.0](https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f), which brought a native glass taskbar, Start menu, clipboard and window switcher to Windows 11. Lunet extends that foundation in three directions. You can arrange the bar around each display, act on what you see or hear, and keep track of work across apps.

| Smooth 0.6.0 foundation | What Lunet adds |
| --- | --- |
| Taskbar and tray | Move a single icon, group related apps, add more rows, or keep different widgets on your laptop and external display. |
| Start and search | Create folders, move apps between them, pin folders to Favorites, and find installed Epic Games titles alongside Steam games. |
| Window previews and Alt+Tab | Scale previews to suit your monitor, move between pages, close windows from their cards, and restore named layouts of open windows. |
| Clipboard and screenshots | Select text inside a screenshot, redact sensitive details, join several captures, or dictate directly into another app. |
| Media and audio | Switch the output with the wheel, manage a Discord call without bringing it forward, or place playback controls on either side. |
| AI limits | Compare Codex and Claude Code activity, token totals and estimated spend separately, in your preferred currency. |

[**Explore all 35 screenshots in the visual guide**](docs/FEATURES.md) · [Layouts](docs/FEATURES.md#layout) · [Voice](docs/FEATURES.md#voice) · [Screenshots](docs/FEATURES.md#screenshots) · [Audio](docs/FEATURES.md#audio) · [AI usage](docs/FEATURES.md#ai-usage) · [Laptop](docs/FEATURES.md#laptop)

## Built for everyday work

### A layout for each screen

**Full-width taskbar**

![One continuous taskbar with the player and status area](docs/lunet/desktop/full-width.png)

**Floating groups**

![The same controls split into independent groups](docs/lunet/desktop/floating-groups.png)

<table>
<tr>
<td width="50%" valign="top"><a href="docs/lunet/desktop/start-folders.png"><img src="docs/lunet/desktop/start-folders.png" width="100%" alt="Open Start and inspect CPU usage"></a><br><strong>Open Start and inspect CPU usage</strong><br>Create folders and pin favorites. Open a system detail next to your apps to see what is using the processor.</td>
<td width="50%" valign="top"><a href="docs/lunet/desktop/reserved-space.png"><img src="docs/lunet/desktop/reserved-space.png" width="100%" alt="Keep controls above the taskbar"></a><br><strong>Keep controls above the taskbar</strong><br>Reserve the lower edge for selected apps, such as a chat or video player with controls at the bottom.</td>
</tr>
</table>

- **One bar or floating groups.** Use a continuous edge-to-edge bar or separate blocks. Set the size, opacity and visible widgets per monitor. With floating blocks, reserve space for selected apps when their bottom controls would be covered.
- **Fine-grained placement.** Enable **Move widgets with Ctrl + drag**. Hold Ctrl while dragging one icon, or add Shift to move its entire group. Group apps by dropping one onto another. Enable additional rows and scroll through them.
- **Glass and lighting.** Save themes, tune blur and edge refraction, adjust the pointer glow and choose a different look for maximized windows. Apply per-app rules to hide widgets when they would get in the way.
- **Window management.** Save a workspace to restore positions of matching open windows. Enable the bundled AltSnap helper for modifier-key window movement and resizing. Set hover previews under **Apps and windows → Window previews** from 75% to 225%. Click the percentage to reset.
- **Alt+Tab.** Page through windows with the wheel or Page Up and Page Down. Jump to either end with Home or End. Click the close button on a card to close that window.

<details>
<summary>See the window preview slider and AltSnap settings</summary>

![Apps and windows panel with the Window previews slider at 100%](docs/lunet/preview-scale.png)

</details>

### From speech and screenshots to editable text

<table>
<tr>
<td width="50%" valign="top"><a href="docs/lunet/productivity/tinyasr-recording.png"><img src="docs/lunet/productivity/tinyasr-recording.png" width="100%" alt="Start dictation"></a><br><strong>Start dictation</strong><br>Watch the level while TinyASR listens. Download only the packs you choose.</td>
<td width="50%" valign="top"><a href="docs/lunet/productivity/tinyasr-transcript.png"><img src="docs/lunet/productivity/tinyasr-transcript.png" width="100%" alt="Use the result"></a><br><strong>Use the result</strong><br>Review the text before pasting it into the active app.</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><a href="docs/lunet/productivity/screenshot-ocr.png"><img src="docs/lunet/productivity/screenshot-ocr.png" width="100%" alt="Copy just the words you need"></a><br><strong>Copy just the words you need</strong><br>Select recognized words directly in a capture. Hold Ctrl to add another selection.</td>
<td width="50%" valign="top"><a href="docs/lunet/productivity/screenshot-editor.png"><img src="docs/lunet/productivity/screenshot-editor.png" width="100%" alt="Mark up a copy"></a><br><strong>Mark up a copy</strong><br>Pick a color, draw, crop, highlight or cover private details.</td>
</tr>
</table>

- **Local dictation with TinyASR.** Choose from 72 languages across 37 on-demand packs. Open the waveform by the clock, choose a language and download the model. Transcribe live speech or an audio file locally. Languages can share a pack.
- **Screenshot tools.** Open a capture from clipboard history, recognize English or Ukrainian text, and select just the words you need. Crop, mark up, redact or join captures before sharing.
- **Private by choice.** Streamer mode hides sensitive content in Lunet. Select the settings, folders, pinned apps and themes you want to move to another computer. Clipboard history is opt-in. Keep exports private because their contents are not encrypted.
- **Notifications.** Reply directly when the sending app provides a Windows reply action. Use dots or counts on app icons to see where notifications are waiting.

### Music, calls and activity

<table>
<tr><td width="50%" valign="top"><img src="docs/lunet/weather.png" alt="An hourly forecast and five days of temperature ranges in Lunet" width="100%"><br><strong>Weather at a glance</strong><br>Check hourly rain probabilities and daily temperature ranges. Optional effects follow the weather, from drops running down the panel to drifting snow.</td>
<td width="50%" valign="top"><img src="docs/lunet/player.png" alt="Media controls including ten-second jumps and a playback timeline" width="100%"><br><strong>Media controls</strong><br>Click the track to open the player. Double-click to switch to its app. Seek, jump ten seconds, or turn on the artwork gradient and audio effects.<br><br><strong>Discord voice</strong><br>Double-click the Discord widget or task button to mute and unmute. Open the widget to see call duration, toggle headphones and adjust volume. Discord must expose its voice controls to Windows.</td></tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><a href="docs/lunet/controls/discord.png"><img src="docs/lunet/controls/discord.png" width="100%" alt="Keep Discord in the background"></a><br><strong>Keep Discord in the background</strong><br>Check call duration, mute and deafen without leaving the current window.</td>
<td width="50%" valign="top"><a href="docs/lunet/controls/volume-mixer.png"><img src="docs/lunet/controls/volume-mixer.png" width="100%" alt="Keep a call audible"></a><br><strong>Keep a call audible</strong><br>Turn down one app without changing the master volume.</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><a href="docs/lunet/productivity/codex-codeburn.png"><img src="docs/lunet/productivity/codex-codeburn.png" width="100%" alt="Follow Codex spending"></a><br><strong>Follow Codex spending</strong><br>Check available quota, recent activity and estimated cost together.</td>
<td width="50%" valign="top"><a href="docs/lunet/controls/battery-saver.png"><img src="docs/lunet/controls/battery-saver.png" width="100%" alt="Set up for battery power"></a><br><strong>Set up for battery power</strong><br>See the time estimate and switch energy saving on from the tray.</td>
</tr>
</table>

- **Native tray actions.** Click, double-click, right-click or scroll on a tray icon. The owning app determines what those actions do. Shift + right-click manages pins.
- **Download centre.** Follow transfer progress from apps that report it to Windows. Hide progress for specific programs.
- **AI usage.** The Codex ring shows remaining quota and whether the desktop client is running. Inspect activity, token counts, estimated spend and forecasts. CodeBurn estimates are for planning and may differ from billed amounts.
- **Laptops and games.** Use a battery profile with its own refresh interval, size, widgets and effects. Reduce background work in games. Hardware monitor readings depend on which sensors and providers are available.
- **Recovery and diagnostics.** Keep a verified previous version for rollback. If the bar stalls, enable diagnostics in **About**, reproduce the issue, then export a report. Check it for private information before posting.

Screenshots use demonstration data. For larger images, device requirements and step-by-step guidance, open the [visual guide](docs/FEATURES.md).

## Quick reference

| Gesture | Result |
| --- | --- |
| Ctrl + drag | Move one widget or tray control when enabled |
| Ctrl + Shift + drag | Move the group |
| Shift + right-click a tray icon | Manage its pin |
| Double-click Discord | Toggle the microphone |
| Double-click the track | Open its source app |
| Win + V | Open clipboard history when the shortcut is enabled |
| Win + A | Open quick settings when the shortcut is enabled |

## Build and contribute

See [the Windows build instructions](BUILD-LUNET.md) and [contribution guide](CONTRIBUTING.md). Run the test suite on Windows with `cargo test --workspace --locked`. [Report a problem](https://github.com/Tsunamlas/Lunet/issues/new/choose) with your build number, display scale and steps to reproduce. Review any diagnostics or screenshots before sharing them.

## Credits and license

**Modification notice, 2026-12-31.** Lunet is an independent modification of [Smooth 0.6.0](https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f) by the Smooth contributors. The Lunet changes cover the taskbar and Start menu, tray, themes, clipboard and screenshot tools, localization, performance diagnostics and packaging. Lunet as a whole is distributed under the [GNU GPL version 3 only](LICENSE). The original copyright and license notices remain in effect. Individual libraries and separately bundled tools retain the licenses included with them.

See the notices for [AltSnap](crates/platform/vendor/altsnap/LUNET.md), [OCR](crates/platform/vendor/ocr/README.md) and [TinyASR](crates/platform/vendor/tinyasr). Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0. The motion, shapes and compose crates are available under MIT or Apache-2.0. Lunet is independent of Microsoft.
