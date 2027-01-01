## Lunet 0.7.13 for Windows 11 x64

**[Download portable](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.13/Lunet-Portable.exe)** · **[Download desktop](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.13/Lunet.exe)** · [Visual guide](https://github.com/Tsunamlas/Lunet/blob/v0.7.13/docs/FEATURES.md)

### File shelf

Press **Ctrl + Shift + Space** to show or hide the shelf. Drag files, folders, text or links onto it. Press **+** to start another stack and click the label below the cards to select individual items. The shelf stays in tile view on drop by default.

- Paste with **Ctrl + V**, preview with **Space**, and adjust opacity with **Ctrl + mouse wheel**.
- Right-click for copy, move, shortcut and ZIP actions. Drag the handle to move the shelf or its edges to resize it.
- Open **Settings → Date and clipboard → File shelf** to change the shortcut and customize 15 options, including snapping, sorting and multiple shelves. Remembering contents is off by default. When enabled, text and file references are stored locally. Images received without a file are saved locally as PNGs.
- GIF thumbnails now use a still frame decoded directly from the image. Lunet looks past a blank opening frame for a visible full-size frame. Browser drops can also receive image streams. Some websites only provide a link.

### More control over your desktop

- Try work, gaming and streaming modes, audio profiles and a notification digest after focus sessions.
- Set widget priorities, undo changes to icon order, pin a live preview and share theme preview cards.
- Add personal dictation vocabulary, daily AI cost alerts and local CPU peak diagnostics.
- Improved cursor handling when using Alt+Tab from a game.

### Installation

Already running Lunet? Open **Settings → About**, check for updates and approve 0.7.13. Lunet selects the matching edition and checks the signed update manifest, file size and SHA-256 before installing.

| File | How to use it |
| --- | --- |
| `Lunet-Portable.exe` | Run from a writable folder. Keep the adjacent `Lunet-Data` folder when moving it. Includes CodeBurn. |
| `Lunet.exe` | Run `.\Lunet.exe --install` in PowerShell to install for your Windows account. |

The two `check-*.txt` files are for the updater. You only need one EXE. These builds do not have a Windows Authenticode publisher signature, so SmartScreen may show an unknown publisher warning. For manual downloads, compare your file with [SHA256SUMS.txt](https://github.com/Tsunamlas/Lunet/releases/download/v0.7.13/SHA256SUMS.txt).
