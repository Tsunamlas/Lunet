## Lunet 0.7.11 for Windows 11 x64

**[Download portable](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.11/Lunet-Portable.exe)** · **[Download desktop](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.11/Lunet.exe)** · [Visual guide](https://github.com/Tsunamlas/Lunet/blob/v0.7.11/docs/FEATURES.md)

### Move one tray icon at a time

![Wi-Fi, sound and battery in the updated Lunet tray](https://raw.githubusercontent.com/Tsunamlas/Lunet/v0.7.11/docs/lunet/tray-0.7.11.png)

- Hold **Ctrl** and drag the network, speaker or battery icon to move it independently.
- The permanent background is gone. Only the icon under the pointer lights up, with its own tooltip.
- The icons have consistent spacing. Changing the volume or muting audio keeps the speaker centered.
- If 0.7.10 saved your icons as a group, Lunet separates them at the group's saved position. You can then arrange them individually.

### Updating from 0.7.9 or 0.7.10

Open **Settings → About**, select **Look for a new one** or **Look again**, then approve 0.7.11. Both editions can update directly, including copies of the withdrawn 0.7.10 release. Lunet verifies the signed update manifest and the matching executable before replacing it.

For a manual update, exit Lunet and replace the EXE with the same edition. Keep the existing file name and your data folder.

| Download | First use |
| --- | --- |
| `Lunet-Portable.exe` | Run it from a writable folder. Keep the adjacent `Lunet-Data` folder when moving it. Includes the CodeBurn helper. |
| `Lunet.exe` | Run `.\Lunet.exe --install` in PowerShell to install the smaller desktop edition for your Windows account. |

The two `check-*.txt` files are for the updater. Neither EXE has a Windows Authenticode publisher signature. For manual downloads, compare the SHA-256 of your EXE with [SHA256SUMS.txt](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.11/SHA256SUMS.txt). If the hashes differ, do not run the file.
