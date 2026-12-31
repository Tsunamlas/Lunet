## Lunet 0.7.10 for Windows 11 x64

**[Download portable](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.10/Lunet-Portable.exe)** · **[Download desktop](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.10/Lunet.exe)** · [Visual guide](https://github.com/Tsunamlas/Lunet/blob/v0.7.10/docs/FEATURES.md)

### One tray control for network, sound and battery

![Wi-Fi, speaker and battery grouped together next to the keyboard language and clock](https://raw.githubusercontent.com/Tsunamlas/Lunet/v0.7.10/docs/lunet/tray-0.7.10.png)

Wi-Fi or Ethernet, the speaker and the battery now sit together on one rounded background. Hover over an icon to see its own details. The highlight follows the whole group.

- The icons have equal spacing, even when the volume is low. Battery percentage appears at the end.
- Turn off an icon and the others close the gap. The bell, Bluetooth and pinned apps stay outside the group.
- Hold **Ctrl** and drag any of the three icons to move the group. Existing layouts use the first saved position of the three.
- Choose which icons to show in **Settings → System tray**. The battery options appear on devices with a battery.

### How to update

In Lunet 0.7.9, open **Settings → About** and check for updates. Lunet checks the signed manifest for your edition. Once you approve the update, it downloads and verifies the EXE before replacing your copy.

| Download | First use |
| --- | --- |
| `Lunet-Portable.exe` | Run it in a writable folder. Keep the adjacent `Lunet-Data` folder when updating. Includes the CodeBurn helper. |
| `Lunet.exe` | Run `.\Lunet.exe --install` in PowerShell to install the smaller desktop edition for your Windows account. |

### Windows SmartScreen

Neither EXE has a Windows Authenticode publisher signature. Windows may flag an unrecognized download. For manual downloads, compare `Get-FileHash .\Lunet.exe -Algorithm SHA256` or `Get-FileHash .\Lunet-Portable.exe -Algorithm SHA256` with [SHA256SUMS.txt](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.10/SHA256SUMS.txt). If the hashes differ, do not run the file.

The two `check-*.txt` files are signed manifests for Lunet’s updater. A Windows publisher signature is separate. [Microsoft explains how SmartScreen checks reputation](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).
