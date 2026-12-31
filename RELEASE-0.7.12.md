## Lunet 0.7.12 for Windows 11 x64

**[Download portable](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.12/Lunet-Portable.exe)** · **[Download desktop](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.12/Lunet.exe)** · [Visual guide](https://github.com/Tsunamlas/Lunet/blob/v0.7.12/docs/FEATURES.md)

### Even spacing in the tray

![Lunet tray with evenly spaced Wi-Fi, sound and battery icons](https://raw.githubusercontent.com/Tsunamlas/Lunet/v0.7.12/docs/lunet/tray-0.7.12.png)

Moving pinned apps could leave an extra gap between the speaker and the battery. The continuous taskbar now keeps the same spacing across that boundary, even when you open the player. Hold **Ctrl** and drag any of the three icons to move it independently.

### Weather that keeps up with the clock

At 21:13, the forecast now starts at 21:00 in your selected town. Lunet advances the forecast at the top of the hour using data already on your device, including across midnight. It requests fresh conditions every 15 minutes, retries after a failed request and ignores late replies from a town you switched away from.

### Update or install

Already running Lunet? Open **Settings → About**, check for updates and approve 0.7.12. Lunet selects the matching edition and checks the signed update manifest, file size and SHA-256 before installing.

| File | How to use it |
| --- | --- |
| `Lunet-Portable.exe` | Run from a writable folder. Keep the adjacent `Lunet-Data` folder when moving it. Includes CodeBurn. |
| `Lunet.exe` | Run `.\Lunet.exe --install` in PowerShell to install for your Windows account. |

The two `check-*.txt` files are for the updater. You only need one EXE. These builds do not have a Windows Authenticode publisher signature, so SmartScreen may show an unknown publisher warning. For manual downloads, compare your file with [SHA256SUMS.txt](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.12/SHA256SUMS.txt).
