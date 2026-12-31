# DashOne

> **Support the author:** [Ko-fi](https://ko-fi.com/blvckjxck)

**English** | [Русский](README.ru.md)

DashOne is the continuation of [DashKotlin](https://github.com/blvckjxck/Dashkotlin) —
same idea, actively developed with a focus on optimization. It lets you keep an
eye on your Windows PC from an Android phone: the server part runs on the PC,
reads the hardware sensors and sends them to the phone once a second. From the
phone you can also run commands in a terminal, end processes, control media,
lock or shut down the PC, and wake it up over the network.

The headline change in DashOne is the server: it has been rewritten from Python
to **Rust**, so no Python installation is needed on the PC at all — the server
is a single native binary, with LibreHardwareMonitor polled by a tiny separate
helper process (`LhmHelper.exe`). The server keeps the look of the previous
Python version: a dark-themed window with tabs (Home / Settings / About) showing
status, IP/MAC/PIN, settings, trusted devices, log and update check. It
minimizes to the system tray instead of closing, and with Windows it can start
hidden in the tray or with a window — your choice in the settings. The WebSocket
protocol on port 5069 is unchanged, so the
feature set carries over: sensors, game FPS, terminal, task manager, power
controls and PIN protection.

There are two parts: a Windows server (Rust, `server/`) and an Android app
(Kotlin, `android/`). They talk over WebSocket on port 5069.

## What you get

- CPU, GPU and RAM temperatures/load right on the dashboard, with a per-core
  breakdown for the CPU and a 60-second chart for each sensor.
- Game FPS, frametime and 1% / 0.1% lows. If RTSS or MSI Afterburner is
  running, the numbers come from there; otherwise the server captures FPS
  itself with the bundled PresentMon — nothing extra to install.
- Several PCs in one app, switchable with a tap. If you have more than one, a
  dashboard shows all of them at a glance.
- A desk mode for when the phone lies on the table next to the PC: four
  landscape layouts, one of them a big FPS counter, another a clock with the
  key numbers underneath (there's also one with a process list).
- A terminal (CMD or PowerShell), a task manager, and power controls
  (lock, restart, shut down, cancel a pending shutdown).
- Media controls: play/pause, previous/next track, stop, a live volume slider
  with the current level from the PC, mute, and seek forward/back — like a
  remote for whatever is playing on the PC.
- Wake-on-LAN: send a magic packet to wake a sleeping PC.
- Tabs at the bottom can be renamed, reordered, hidden, and given different icons.

## Installation

Download both files (`DashOneServer-1.0.2-x64.msi` and `DashOne-1.0.2.apk`)
from the Releases page.

1. On the PC, first uninstall the old **DashKotlin Server** if you have it
   (Settings → Apps): DashOne 1.0 is a new product, and two servers would fight
   over port 5069. Your settings carry over automatically — on first start the
   server migrates `config.json` (including a custom PIN hash) and the trusted
   device list from `%APPDATA%\DashKotlin` to `%APPDATA%\DashOne`.
   Then run `DashOneServer-<version>-x64.msi`. You will need administrator
   rights; the installer copies the server to
   `C:\Program Files\DashOne Server`, creates shortcuts, and opens port 5069 in
   the Windows Firewall. Python is not required.
2. Install the APK on the phone. DashOne ships under a new application ID
   (`com.dashone`), so it installs alongside the old app: add your PCs once and
   enter the PIN once, then it reconnects on its own. Android may ask you to
   allow installation from an unknown source — that's expected for an app
   installed this way.

The installer is not code-signed, so Windows may show an "Unknown publisher"
warning. Click through it.

To uninstall the server later, use Settings → Apps → DashOne Server.

To update the server, just run the newer MSI over the installed one — the old
version is removed automatically, including a rebuild with the same version
number. If the server is running at that moment, the installer closes it (and
its sensor helper) first so the executables can be replaced.

The Android app checks GitHub for newer releases automatically (download and
install in-app, or open the release page). By default the check runs on every
launch; the interval — daily, weekly, monthly, or off — can be changed in the
app's **Updates** dialog. The server checks too, from its window (Settings →
update-check interval, or the tray menu): it can download the new MSI and start
the installer for you.

## Connecting the phone

1. Start DashOne Server on the PC (shortcut on the desktop or in the Start
   menu). A window opens showing the PC's status, IP address, MAC address and
   the current PIN in its header.
2. Make sure the phone and the PC are on the same local network.
3. In the app, add the PC: its IP address (shown in the server window), and
   optionally the MAC address. The port can be left out — 5069 is filled in
   automatically. The MAC is also detected on its own after the first
   connection, it is only needed for Wake-on-LAN before that.
4. Select the PC and tap Connect. The app asks for the 4-digit PIN shown in
   the server window — enter it once, ideally with the "Remember this
   device" box ticked. After that the phone reconnects on its own and
   telemetry starts arriving.

You can paste the address in any common form — `192.168.1.50`,
`http://192.168.1.50:5069/` and so on — the app cleans it up itself.

If the connection fails, the app shows the reason. Most often the server is
not running, or the two devices are not on the same network.

## Language

On first launch both the app and the server use the system language: Russian
systems get the Russian interface, everything else gets English. After that,
the choice is yours and it is remembered:

- In the app: the language icon in the top bar (before the first PC is added),
  or Menu → Interface language. The same switcher is also in the desk mode
  settings.
- In the server window: the language dropdown in Settings (or the `--lang ru`
  / `--lang en` flags; the choice is saved to `%APPDATA%\DashOne\config.json`).

The phone can also ask the server to reply in its own language: requests may
carry an optional `"lang": "ru"` / `"lang": "en"` field, and the power and
process messages come back in that language. Clients that don't send it get
replies in the server's language. Telemetry is not affected by this.

## Things to know

- The CPU temperature needs administrator rights (the sensors are read from
  MSR registers). Without them the server asks for elevation via UAC on start;
  pass `--no-elevate` to skip that (sensors may then be limited).
- Wake-on-LAN has to be enabled in the PC's BIOS and in the network adapter
  settings ("Allow this device to wake the computer").
- **The connection is protected by a PIN.** Without the 4-digit PIN from the
  server window the server hands out no telemetry and ignores commands — IP
  and port alone are not enough. The PIN is random on every server start, or
  your own if you set one in the window (Settings → custom PIN) or with
  `--set-pin 1234` (clear it again with `--random-pin`). Devices remembered
  with "Remember this device" are listed in the window (Settings → trusted
  devices) and can be forgotten there; they are stored (as SHA-256 hashes) in
  `%APPDATA%\DashOne\trusted_devices.json`. Protection can be turned off in
  the window or with `--pin-off`, but that is less secure: anyone who can reach
  port 5069 could then connect and control the PC. Keep the server on a trusted
  home network, and never forward this port to the internet.
- The server window minimizes to the system tray: closing it with the ✕ button
  hides it to the tray (the server keeps running); double-click the tray icon
  to bring it back, and use the tray menu to check for updates, toggle
  autostart or exit. No console window is opened. The Settings switch
  "Start with Windows" registers autostart, and the extra "Start minimized
  (in tray)" makes it launch hidden (`--tray`). Other useful flags: `--port N`, `--no-helper`
  (run without sensor temperatures). Run `DashOneServer.exe --help` for the
  full list.

## Building from source

Server (Windows; needs Rust — cargo — and the .NET Framework `csc.exe` that
ships with Windows for the sensor helper; Python is not needed):

```powershell
cd server
.\build.bat
```

The build ends up in `server\dist\`: `DashOneServer.exe`, `LhmHelper.exe`, the
LibreHardwareMonitor DLLs next to the helper and `lib\PresentMon.exe`.

Android app (needs JDK 17 and the Android SDK; the SDK path goes into
`android/local.properties`):

```powershell
cd android
.\gradlew.bat assembleDebug
```

The APK ends up in `android/app/build/outputs/apk/debug/app-debug.apk`.

For a release build there is a single script that produces the MSI installer
(it builds the Rust server first if needed) and collects the APK into
`release\`:

```powershell
.\make_release.bat
```

## How it works

```
Phone (Android app)  <-- WebSocket, JSON, port 5069 -->  PC (server)
                            sensors: LibreHardwareMonitor (via LhmHelper.exe)
```

The server polls the sensors every second and broadcasts telemetry to every
connected client. Requests from the phone are answered one by one.

Server → client:

- `telemetry` — CPU/GPU/RAM readings, the game block when a game is detected,
  and the current media volume/mute state
- `exec_result` — output of a terminal command
- `power_result` — result of a power action
- `media_result` — result of a media action
- `processes_list` — the current process list
- `kill_process_result` — result of ending a process
- `auth_required` — the connection is not authenticated yet, a PIN is needed
- `auth_result` — result of a PIN/device-token check (`token` is included when
  the device asked to be remembered)

Client → server:

- `auth` — authenticate with `pin` (4 digits, plus `remember`, `deviceId` and
  `deviceName`) or with a remembered device `token` + `deviceId`
- `exec` — run a command (`shell`: `cmd` or `powershell`)
- `power` — `lock`, `restart`, `shutdown` or `cancel_shutdown`
- `media` — media control: `play_pause`, `next`, `previous`, `stop`,
  `volume_up`, `volume_down`, `mute`, `seek_forward`, `seek_backward`, or
  `volume_set` with a `level` from 0 to 100
- `get_processes` — ask for the process list
- `kill_process` — end a process by `pid`

Nothing works before `auth`: an unauthenticated client gets no telemetry and
its commands are ignored. Wrong PINs are rate-limited per IP (five attempts
lock the IP for a minute), and a socket that never authenticates is closed
after 60 seconds. With PIN protection turned off (`--pin-off`), clients are
trusted immediately.

Every request may include `"lang": "ru"` or `"lang": "en"` (see "Language" above).

Abridged telemetry example:

```json
{
  "type": "telemetry",
  "data": {
    "timestamp": 1700000000000,
    "macAddress": "AA:BB:CC:DD:EE:FF",
    "cpu": {
      "name": "Desktop CPU",
      "temperature": 54.2,
      "frequency": 4200.0,
      "cores": [{ "id": 0, "name": "Thread 0", "frequency": 4200.0, "temperature": 52.0, "load": 25.0 }]
    },
    "ram": { "usedGb": 12.4, "totalGb": 31.9, "usagePercent": 38.8 },
    "gpu": {
      "name": "Desktop GPU",
      "temperature": 58.0,
      "hotspotTemperature": 65.0,
      "usagePercent": 42.0,
      "vramUsedMb": 4120.0,
      "vramTotalMb": 10240.0
    },
    "game": {
      "active": true, "name": "Counter-Strike 2", "process": "cs2.exe",
      "fps": 164.5, "frametimeMs": 6.1, "fps1PercentLow": 118.0, "fps01PercentLow": 94.0
    },
    "media": { "volumePercent": 55.0, "muted": false }
  }
}
```

## Project layout

```
android/   the phone app (Kotlin, Jetpack Compose)
server/    the PC part (Rust, egui dark-theme GUI + tray, LibreHardwareMonitor via LhmHelper)
make_release.bat / .ps1   build both release files
licenses/  third-party licenses (JetBrains Mono font, OFL)
```

Build outputs (`server/dist`, `server/target`, `android/app/build`, `release`)
are not kept in the repo; finished files live in Releases.

## License

GPL-3.0 — see [LICENSE](LICENSE). The JetBrains Mono font used for digits and the
terminal is under the OFL 1.1 license, see `licenses/JetBrainsMono-OFL.txt`.
FPS capture uses PresentMon by Intel (MIT, see `licenses/PresentMon-MIT.txt`).

Questions and ideas are welcome on Discord: @blvckjxck.
