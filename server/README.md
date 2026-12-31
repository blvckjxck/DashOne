# DashOne Server v1.0.2 (Rust)

Windows-сервер DashOne на Rust: WebSocket-протокол на порту 5069
(совместим с Android-клиентом из `../android/`). Серверная часть проекта
переписана с Python на Rust: нативный бинарник без интерпретатора, окно —
egui/eframe в тёмной теме с вкладками, как в прежней Python-версии. Консоль не
открывается: закрытие окна крестиком сворачивает сервер в трей (выход — из меню
трея), а автозапуск стартует свёрнутым в трей или с окном — по настройке.

## Отличия от Python-версии

| | Прежняя Python-версия (PyInstaller) | DashOne на Rust |
|---|---|---|
| Размер EXE сервера | ~32 МБ | ~8,5 МБ |
| GUI | CustomTkinter (Python) | egui/eframe, та же тёмная тема с вкладками |
| Зависимости на ПК | Python-рантайм упакован в сборку | нет вообще |

Температуры CPU/GPU по-прежнему берёт LibreHardwareMonitor, но его опрашивает
крошечный отдельный .NET-процесс `LhmHelper.exe` (исходник: `helper/LhmHelper.cs`,
компилируется штатным `csc.exe` из .NET Framework), а Rust-сервер читает от него
JSON-строки раз в секунду и сам маппит сенсоры в телеметрию (`src/sensors.rs`).

## Сборка

```powershell
server\build.bat
```

Результат в `server\dist\`: `DashOneServer.exe`, `LhmHelper.exe`,
`LibreHardwareMonitorLib.dll`/`HidSharp.dll` рядом с хелпером и
`lib\PresentMon.exe`. Нужны: Rust (cargo) и `csc.exe` (.NET Framework уже есть
в Windows) — Python и .NET SDK не нужны.

Установщик MSI собирается отдельно из готового `dist\`:
`server\build_msi.bat` → `dist\DashOneServer-<версия>-x64.msi`
(WiX Toolset скачается автоматически в `tools\`).

## Запуск

```powershell
server\dist\DashOneServer.exe          # порт 5069; открывается окно сервера
server\dist\DashOneServer.exe --tray   # сразу в трей, без окна (так может стартовать автозапуск)
server\dist\DashOneServer.exe --help
server\dist\DashOneServer.exe --set-pin 1234 --lang ru
server\dist\DashOneServer.exe --no-helper   # без температур, только нативная телеметрия
```

В окне: статус сервера и кнопка старт/стоп, IP/MAC/PIN подключения, журнал;
в настройках — язык интерфейса (перерисовка на лету), свой/случайный PIN и
его требование (применяется сразу, без рестарта), автозапуск с опцией
«запускать свёрнутым»,
интервал проверки обновлений; список доверенных устройств с забыванием;
проверка обновлений с GitHub и установка скачанного MSI. Крестик прячет окно
в трей, двойной клик по иконке трея возвращает его.

Без прав администратора сервер перезапускается с запросом UAC
(иначе LHM не отдаст температуру CPU) — `--no-elevate` отменяет.

Конфиг и доверенные устройства: `%APPDATA%\DashOne\config.json` и
`trusted_devices.json` (PIN-хэши PBKDF2 и токены — SHA-256). При первом запуске
эти файлы мигрируют из папки прежнего проекта `%APPDATA%\DashKotlin`, если
новой ещё нет, — свой PIN и запомненные устройства подхватываются без
переподключения телефона.

## Что умеет

- WebSocket 5069: PIN-auth (случайный/свой PIN, токены устройств, кулдаун
  после перебора, таймаут 60 с), телеметрия 1 Гц
- Сенсоры: CPU (температура/частота/потоки), GPU (Core/Hotspot/VRAM
  temp, загрузка, VRAM), физическая RAM; без хелпера — нативные
  фолбэки (имя/базовая частота CPU, загрузка по ядрам)
- FPS в играх: RTSS, MSI Afterburner (MAHM), PresentMon, фокусное окно
- Терминал CMD/PowerShell, питание, список процессов с CPU%/RAM и
  заголовками окон, завершение процессов
- Автозапуск через `HKCU\...\Run` (`--autostart`/`--no-autostart`)
- RU/EN ответы по полю `lang` запроса

## Чего пока нет (follow-up)

- Запасной захват FPS через DXGI Output Duplication
