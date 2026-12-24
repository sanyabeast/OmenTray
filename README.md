# OmenTray

A small Windows tray app that controls the fans and power of **one particular laptop**: an HP OMEN 16 with the mainboard **8BAB**. Written in Rust, with a window that looks like an instrument panel from the eighties.

<table>
  <tr>
    <td><img src="docs/fans.png" alt="Fans tab: temperatures, fan speeds and editable fan curves"></td>
    <td><img src="docs/power.png" alt="Power tab: battery, where the watts go, and a chart of the last 15 minutes"></td>
  </tr>
  <tr>
    <td><img src="docs/plans.png" alt="Plans tab: settings for mains power and for battery"></td>
    <td><img src="docs/settings.png" alt="Settings tab: tray icon, calculator key and a small picture of the laptop"></td>
  </tr>
</table>

*The window with sample data.*

## Read this first

I made this for my own laptop, and it is tested on that laptop only:

| | |
|---|---|
| Model | OMEN by HP Gaming Laptop 16-wf0xxx |
| Mainboard | **8BAB** |
| CPU | Intel Core i5-13500HX |
| GPU | NVIDIA GeForce RTX 4060 Laptop |
| System | Windows 10 Pro 22H2 |

**On any other mainboard the app shows a message and closes** without sending anything to the BIOS. HP's fan commands are not documented and differ between models; a wrong one can leave a hot laptop without cooling. To see your board, run this in PowerShell:

```powershell
(Get-CimInstance Win32_BaseBoard).Product
```

If you want to adapt the app to another board, start with `src/board.rs` and `src/bios.rs`, check every command on your own hardware, and watch the temperatures while you do. You do it at your own risk: there is no warranty of any kind. This project is not connected with HP.

## What it does

- **Fans.** Auto (the firmware decides), Quiet (2300 / 2600 RPM, faster when hot), Cool (4000 / 4300), Max (6000 / 6300) and Custom: your own curves for the CPU and the GPU. In Quiet, Cool and Custom a safety minimum speeds the fans up when a chip gets hot, whatever the curve says.
- **GPU boost.** Raises the power limit of the GPU from 80 to 140 W. The BIOS refuses this on battery, so the app waits until the laptop is plugged in.
- **Power.** Battery charge, health and time left, and how many watts go to the CPU cores, the rest of the chip, the built-in graphics, the NVIDIA GPU and the backlight.
- **Plans.** Fan mode, Windows power mode, Turbo Boost, CPU frequency limit, refresh rate and brightness, switched when you plug in or unplug.
- **Tray icon.** Its colour shows the mode, a yellow dot GPU boost. The mouse wheel over it can change the brightness, and a middle click can switch GPU boost, a mode, Night light or Stealth.
- **Stealth.** One switch for a laptop that stays on but should be quiet and dark, at night for example: Turbo Boost off, lower brightness, Night light on and a fan mode, each of them optional. Switching it off puts back what it changed.
- **Recycle Bin.** The tray menu shows how much is in it, opens it and empties it.
- **Keys.** The Omen key opens the window. The calculator key can open Task Manager or any command.
- **Sleep.** The mouse and the touchpad can be switched off while the screen is off, so that they do not wake the laptop in a bag. A key or the power button still wakes it.
- **Log.** If you switch it on, one CSV file a day with temperatures, speeds and watts in `%APPDATA%\OmenTray\logs`.

On Exit the fans go back to the firmware, the GPU to 80 W and Stealth is switched off; before sleep the fans go back too. The Windows settings you chose on the Plans tab and the calculator key stay. The app does not use the network.

## Install

1. Install the [PawnIO](https://pawnio.eu) driver. The app reads the CPU temperature and power through it. Without it the fixed modes work, but Custom leaves the fans to the firmware.
2. Close OMEN Gaming Hub and other fan programs, so that they do not compete for the fans.
3. Download the zip from [Releases](https://github.com/sanyabeast/OmenTray/releases) and unpack it.
4. In that folder run:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1
```

The script asks for administrator rights, copies the exe to `C:\Program Files\OmenTray` and starts it with Windows. To remove it, run the same command with `-Uninstall` at the end; set the CPU limit to No limit first, because Windows keeps it. You can also just start `omentray.exe` without installing.

The exe is not signed, so Windows SmartScreen may warn about it. If you would rather not trust a stranger's program that runs as administrator, build it yourself.

## Build

You need [Rust](https://rustup.rs) with the MSVC toolchain.

```powershell
cargo build --release          # target\release\omentray.exe
cargo test --lib               # the logic, with a fake BIOS
cargo run --example window     # only the window, without administrator rights or hardware
```

`scripts\install.ps1` also installs your own build.

## Thanks

This app stands on the work of others:

- [OmenMon](https://github.com/OmenMon/OmenMon), the clearest description of HP's BIOS commands and of the Omen key
- [OmenCore](https://github.com/theantipopau/omencore), where I learned that fan levels need manual control to be armed first, and where the default fan curves come from
- [PawnIO](https://pawnio.eu) and [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) by namazso, safe access to the sensors of the CPU
- [egui](https://github.com/emilk/egui) by Emil Ernerfeldt and [windows-rs](https://github.com/microsoft/windows-rs) by Microsoft
- [Departure Mono](https://departuremono.com) by Helena Zhang, the pixel font
- the PETSCII characters of Commodore, the Apple II, the GRiD Compass and btop, for the looks

Written together with [Claude Code](https://claude.com/claude-code).

## Licence

[MIT](LICENSE) for the code of this repository. Two files in it have their own licences:

- `assets/pawnio/IntelMSR.bin`, unmodified from PawnIO.Modules 0.2.12: LGPL-2.1-or-later, see `assets/pawnio/COPYING`
- `assets/DepartureMono-Regular.otf`: SIL Open Font License 1.1, see `assets/DepartureMono-LICENSE.txt`

The release zip includes the licences of all libraries in the exe.
