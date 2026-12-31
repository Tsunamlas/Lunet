## Lunet 0.7.9 for Windows 11 x64

**[Download portable](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet-Portable.exe)** · **[Download desktop](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet.exe)** · [Feature guide](https://github.com/Tsunamlas/Lunet#why-lunet)

### What's new

- **Double-click Discord to mute or unmute.** Both the voice widget and the Discord taskbar button use the client's current mic state. Recent clicks stay visible while Discord catches up.
- **Downloads and updates now come from GitHub Releases.** Lunet checks the signed update manifest for your edition and verifies the file before replacing it. Installation still needs your confirmation.

<p align="center">
  <a href="https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet-Rust.mp4">
    <picture>
      <source type="image/avif" media="(prefers-reduced-motion: no-preference)" srcset="https://raw.githubusercontent.com/Tsunamlas/Lunet/main/docs/lunet/demo-72.avif">
      <img src="https://raw.githubusercontent.com/Tsunamlas/Lunet/main/docs/lunet/lunet-cover.png" width="100%" alt="Watch the 24-second Lunet demo">
    </picture>
  </a>
</p>

[**Full 24-second video with sound**](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/Lunet-Rust.mp4) · [Explore 35 screenshots](https://github.com/Tsunamlas/Lunet/blob/main/docs/FEATURES.md)

### New to Lunet?

Lunet is an independent Windows 11 taskbar built in Rust on top of [Smooth 0.6.0](https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f). It adds per-display layouts, custom Start folders, adjustable window previews, Discord voice controls, local dictation in 72 languages, screenshot OCR and separate Codex and Claude Code spending estimates.

### Which file should I use?

| File | Use it for |
| --- | --- |
| `Lunet-Portable.exe` | Run directly in a writable folder. Includes the CodeBurn helper. Keep your `Lunet-Data` folder when updating. |
| `Lunet.exe` | Smaller desktop build. Run `.\Lunet.exe --install` in PowerShell to install for your account. |

To try Lunet alongside the Windows taskbar, start the EXE with `--try`. For a manual update, exit Lunet first and replace the EXE with the same edition. Keep the previous filename, profile and data folder.

The `check-*.txt` files are for the updater. For manual verification, compare `Get-FileHash .\Lunet-Portable.exe -Algorithm SHA256` with [SHA256SUMS.txt](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.9/SHA256SUMS.txt). The EXEs are not Authenticode-signed.

### See the controls

| Discord voice | Window previews |
| --- | --- |
| ![Discord voice controls](https://raw.githubusercontent.com/Tsunamlas/Lunet/main/docs/lunet/controls/discord.png) | ![Window previews slider](https://raw.githubusercontent.com/Tsunamlas/Lunet/main/docs/lunet/preview-scale.png) |
| Double-click the widget or app button to mute or unmute. | Open Apps and windows and choose a scale from 75% to 225%. |

[Start and windows](https://github.com/Tsunamlas/Lunet/blob/main/docs/FEATURES.md#start) · [TinyASR](https://github.com/Tsunamlas/Lunet/blob/main/docs/FEATURES.md#voice) · [Screenshots and OCR](https://github.com/Tsunamlas/Lunet/blob/main/docs/FEATURES.md#screenshots) · [Usage estimates](https://github.com/Tsunamlas/Lunet/blob/main/docs/FEATURES.md#ai-usage)

Interface previews use sample data. To try offline dictation, open TinyASR near the clock, choose one of 72 languages and download its language pack.
