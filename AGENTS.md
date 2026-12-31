# 🤖 AGENTS.md — Руководство для AI-агентов и разработчиков

Этот файл содержит архитектурные соглашения, описание протокола, структуру проекта, правила разработки и команды сборки для продуктивной работы над проектом **DashOne**.

---

## 🧭 Обзор проекта

DashOne — продолжение проекта DashKotlin (https://github.com/blvckjxck/Dashkotlin), развивается с упором на оптимизацию; версия — v1.0.2. Состоит из двух независимых частей:
1. **Windows Server (`server/`)**: сервер на Rust с окном на egui/eframe (`src/gui.rs`, тёмная тема с вкладками как в Python-версии, трей через `tray-icon`, без консоли: подсистема windows), слушающий WebSocket на порту `5069 TCP`. Собирает телеметрию нативно (Win32 FFI в `src/win32.rs`) плюс температуры CPU/GPU через крошечный отдельный .NET-хелпер `LhmHelper.exe` (`helper/LhmHelper.cs`, библиотека `LibreHardwareMonitorLib.dll`). Настройки — окно настроек и/или CLI-флаги (`src/main.rs`), конфиг в `%APPDATA%\DashOne\`. Крестик сворачивает окно в трей (выход — из меню трея), автозапуск прописывается с флагом `--tray`, если включена галочка «Запускать свёрнутым» (по умолчанию включена; иначе автозапуск стартует с окном).
2. **Android App (`android/`, пакет `com.dashone`)**: Клиент на Kotlin 2.0+ с UI на Jetpack Compose (Material 3). Поддерживает мульти-ПК конфигурацию, мониторинг в реальном времени, 60-секундные графики, удаленный терминал (CMD / PowerShell), управление мультимедиа и Wake-on-LAN.

---

## 📂 Структура репозитория

```
DashOne/
├── AGENTS.md                          # Данное руководство для агентов
├── README.md                          # Пользовательская документация (EN)
├── README.ru.md                       # Та же документация (RU)
├── LICENSE                            # Лицензия GPL-3.0
├── icon.ico                           # Иконка приложения (общая для сервера и Android)
├── make_release.bat                   # Сборка файлов релиза (MSI + APK)
├── make_release.ps1                   # Логика сборки релиза
│
├── android/                           # Android-проект
│   ├── app/
│   │   ├── build.gradle.kts           # Зависимости и сборка Android
│   │   └── src/main/
│   │       ├── AndroidManifest.xml    # Манифест (INTERNET, ACCESS_NETWORK_STATE)
│   │       └── java/com/dashone/
│   │           ├── MainActivity.kt    # Входная точка Activity
│   │           ├── data/
│   │           │   ├── PcProfile.kt       # Модель профиля ПК, иконки PcIcon, палитра цветов
│   │           │   ├── PcRepository.kt    # DataStore Preferences (хранение профилей и active ID)
│   │           │   ├── TelemetryData.kt   # Модели пакетов JSON протокола
│   │           │   └── WebSocketClient.kt # OkHttp WebSocket клиент с генерациями
│   │           ├── ui/
│   │           │   ├── components/
│   │           │   │   └── MetricCard.kt  # Карточки CPU/GPU/RAM и Sparkline графики
│   │           │   ├── screens/
│   │           │   │   └── DashboardScreen.kt # Основной экран, диалоги, дашборд, терминал, медиа, питание
│   │           │   └── theme/
│   │           │       ├── Color.kt       # Цветовая палитра и хелперы tempColor / loadColor
│   │           │       ├── Theme.kt       # Тема Material 3
│   │           │       └── Type.kt        # Типографика
│   │           └── viewmodel/
│   │               └── TelemetryViewModel.kt # Оркестрация состояния, реактивные StateFlow, WoL
│   ├── build.gradle.kts
│   ├── settings.gradle.kts
│   └── gradle/libs.versions.toml      # Каталог версий зависимостей
│
└── server/                            # Сервер для Windows (Rust, GUI + трей)
    ├── Cargo.toml                     # Пакет dashone-server 1.0.2, бинарник DashOneServer
    ├── src/                           # main.rs (CLI+старт), gui.rs (окно/трей), updates.rs (WinHTTP),
    │                                  # server.rs (WebSocket), config.rs (PIN/токены), sensors.rs/lhm.rs
    │                                  # (телеметрия), fps.rs (PresentMon/RTSS), dup.rs (DXGI
    │                                  # Output Duplication — запасной FPS), exec.rs, media.rs
    │                                  # (мультимедиа: клавиши + COM-громкость), strings.rs, win32.rs
    ├── helper/LhmHelper.cs            # .NET-хелпер LibreHardwareMonitor (компилируется csc.exe)
    ├── build.bat / build.ps1          # Сборка сервера и хелпера в dist\
    ├── build_msi.bat                  # Сборка MSI-установщика (WiX)
    ├── build_msi.ps1                  # Логика сборки MSI
    ├── installer/
    │   └── DashOneServer.wxs      # Исходник MSI-установщика (WiX)
    ├── lib/                           # Библиотеки LibreHardwareMonitorLib.dll, HidSharp.dll, PresentMon.exe
    └── dist/
        ├── DashOneServer.exe       # Скомпилированный нативный EXE (+ LhmHelper.exe и DLL рядом)
        └── DashOneServer-1.0.2-x64.msi  # Собранный установщик
```

---

## 📡 Протокол взаимодействия (WebSocket JSON, порт 5069)

### 1. Сообщения Сервер -> Клиент

#### А. Телеметрия (`type: "telemetry"`)
Отправляется сервером каждую секунду, а также сразу при подключении:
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
      "cores": [
        { "id": 0, "name": "Ядро 0", "frequency": 4200.0, "temperature": 52.0, "load": 25.0 }
      ]
    },
    "ram": {
      "usedGb": 12.4,
      "totalGb": 31.9,
      "usagePercent": 38.8
    },
    "gpu": {
      "name": "Desktop GPU",
      "temperature": 58.0,
      "hotspotTemperature": 65.0,
      "vramTemperature": 68.0,
      "usagePercent": 42.0,
      "vramUsedMb": 4120.0,
      "vramTotalMb": 10240.0
    },
    "game": {
      "active": true,
      "name": "Counter-Strike 2",
      "process": "cs2.exe",
      "fps": 164.5,
      "frametimeMs": 6.1,
      "fps1PercentLow": 118.0,
      "fps01PercentLow": 94.0,
      "frametimeHistory": [6.2, 6.1, 5.9, 6.5],
      "fpsHistory": [162.0, 164.5]
    },
    "media": {
      "volumePercent": 55.0,
      "muted": false
    }
  }
}
```

Блок `media` — громкость и mute основного аудиоустройства ПК (читается раз в
секунду через COM `IAudioEndpointVolume`, см. `server/src/media.rs`); если
аудиоустройства нет, поля равны `null`.

#### Б. Результат команды (`type: "exec_result"`)
```json
{
  "type": "exec_result",
  "output": "IPv4 Address . . . : 192.168.1.100\n",
  "error": "",
  "exitCode": 0
}
```

#### В. Результат действия по питанию (`type: "power_result"`)
```json
{
  "type": "power_result",
  "action": "lock",
  "success": true,
  "message": "Экран заблокирован"
}
```

#### Г. Результат действия мультимедиа (`type: "media_result"`)
```json
{
  "type": "media_result",
  "action": "volume_set",
  "success": true,
  "message": "Громкость: 55%"
}
```

### 2. Сообщения Клиент -> Сервер

#### А. Выполнение команды в консоли
```json
{
  "type": "exec",
  "shell": "powershell", // или "cmd"
  "command": "ipconfig"
}
```

#### Б. Действие по питанию
```json
{
  "type": "power",
  "action": "lock" // "restart" | "shutdown" | "cancel_shutdown"
}
```

#### В. Управление мультимедиа
```json
{ "type": "media", "action": "play_pause" }
{ "type": "media", "action": "volume_set", "level": 55 }
```
Действия: `play_pause`, `next`, `previous` (или `prev`), `stop`, `volume_up`,
`volume_down`, `mute` (переключение), `seek_forward`, `seek_backward`,
`volume_set` (с обязательным `level` 0–100). Ответ — `media_result` (см. выше).
Транспортные клавиши и громкость шлются как системные медиаклавиши
(`keybd_event`), `volume_set` — через COM `IAudioEndpointVolume`
(`server/src/media.rs`); строгая авторизация распространяется и на `media`.

#### Г. Авторизация (`type: "auth"`) — обязательна до любых других запросов
```json
{ "type": "auth", "pin": "1234", "remember": true, "deviceId": "<uuid>", "deviceName": "Pixel 8" }
{ "type": "auth", "token": "<hex>", "deviceId": "<uuid>" }
```
Сервер при включённом PIN (`pin_enabled` в конфиге, по умолчанию вкл.) шлёт новому сокету `{"type":"auth_required"}`, телеметрию не отдаёт и команды не выполняет (`handle_message` в `server/src/server.rs` режет всё, кроме `auth`, пока сокет не авторизован), а через 60 с закрывает неавторизованный сокет. Ответ — `{"type":"auth_result","success":bool,"reason":"wrong_pin"|"too_many_attempts"|"token_invalid","retryAfterSec":N}`; при `remember=true` в ответе приходит `token` (сервер хранит только SHA-256 хэш в `%APPDATA%\DashOne\trusted_devices.json`, телефон хранит токен в поле `authToken` профиля). PIN случайный при каждом старте (`random_pin` в `server/src/config.rs`, печатается в консоль при запуске) или свой (`--set-pin`; в конфиге только PBKDF2-хэш с солью). Неверные PIN: 5 попыток с IP за минуту → блокировка IP на 60 с. Настройка `--pin-off` — менее безопасно, любой с IP+портом подключается сразу. При первом запуске конфиг и доверенные устройства мигрируют из `%APPDATA%\DashKotlin\` (старая папка не удаляется).

---

## 🏛️ Ключевые архитектурные правила и инварианты

1. **Реактивные StateFlow в ViewModel**:
   * Для выбора данных активного ПК (`selectedTelemetry`, `selectedCpuTempHistory`, `selectedGpuTempHistory` и т.д.) **всегда** используйте оператор `combine(selectedPcId, pcConnections)`.
   * **Никогда** не используйте `flatMapLatest` с синхронными проверками `pcConnections.value[pcId] == null`, так как в момент первого вызова соединение еще не создано, что приводит к зависанию на заглушке `defaultTelemetry`.

2. **Жизненный цикл WebSocket и Concurrency**:
   * В [WebSocketClient.kt](android/app/src/main/java/com/dashone/data/WebSocketClient.kt) реализован механизм поколений соединений (`currentGeneration`). При любом новом вызове `connect()` или `disconnect()` счетчик инкрементируется. Все коллбэки от устаревших сокетов проверяют `gen == currentGeneration` и игнорируются при несовпадении.
   * При принудительном отключении сокета вызывайте `webSocket.cancel()`, а не `webSocket.close(1000)`. Метод `close()` требует сетевого подтверждения от сервера и может зависнуть при мертвом соединении.
   * Не вызывайте `client.dispatcher.executorService.shutdown()`, так как это уничтожает разделяемый пул потоков для всех последующих соединений.
   * Таймеры повторного подключения запускаются через `Handler(Looper.getMainLooper())` с `postDelayed`, что позволяет отменять их мгновенно без создания неконтролируемых потоков (`Thread`).

3. **Сетевые операции и Android UI Thread**:
   * Отправка UDP-пакетов (Wake-on-LAN через `DatagramSocket`) **обязана** выполняться на диспетчере `Dispatchers.IO`. Запуск сокетов на главном потоке на Android вызывает `NetworkOnMainThreadException`.
   * Коллбэки WebSocket (`onConnected`, `onMessage`, `onDisconnected`, `onError`) доставляются в главный поток (`mainHandler.post`), чтобы Compose State обновлялся без межпоточных гонок.

4. **Хранение профилей ПК (DataStore)**:
   * Профили сохраняются в DataStore Preferences в виде JSON-массива под ключом `profile_list`.
   * Активный профиль сохраняется под ключом `active_profile_id`.
   * При старте приложения блок `init` в `TelemetryViewModel` автоматически восстанавливает выбранный ПК и запускает подключение к нему.
   * Добавлена обратная совместимость: если профили пусты, проверяются старые ключи `last_ip` и `last_mac` из `dashone_prefs` и мигрируются в профиль «Основной ПК».

5. **Нормализация сетевых адресов**:
   * Функция `normalizeUrl` в `WebSocketClient` удаляет префиксы `http://`, `https://`, `ws://`, `wss://`, концевые слеши и пробелы.
   * Если пользователь ввел IP без порта (например, `192.168.1.50`), автоматически подставляется порт по умолчанию `:5069`.

6. **Язык интерфейса (RU/EN)**:
   * Android: все строки — в `data/AppStrings.kt` (data class, компилятор требует русскую и английскую версии каждого поля), доступ в Compose через `LocalAppStrings.current`. Выбор хранится в DataStore (`ui_language`), по умолчанию — язык системы. Дефолтные названия вкладок/макетов в `TabConfig.kt` исторически хранятся по-русски; в UI показывайте их через `titleFor`/`displayTitle`/`labelFor`.
   * Сервер (Rust): ответы клиенту — константы `RU`/`EN` структуры `Strings` в `server/src/strings.rs`, строки окна — `RU`/`EN` в `server/src/gui.rs` (поля обеих локалей должны совпадать в обоих местах), выбор хранится в `%APPDATA%\DashOne\config.json` (флаг `--lang` или комбобокс в окне; смена языка перерисовывает окно на лету). Клиент может прислать необязательное поле `"lang"` (`"ru"`/`"en"`) в запросах `exec`/`power`/`get_processes`/`kill_process` — тогда ответы о питании и процессах придут на языке клиента, иначе — на языке сервера.

7. **Обновления с GitHub**:
   * Оба клиента проверяют `https://api.github.com/repos/blvckjxck/DashOne/releases/latest` и сравнивают версию тега/ассета с текущей. По умолчанию проверка при каждом запуске; интервал (`every_launch`, `daily`, `weekly`, `monthly`, `never`) и время последней проверки хранятся на Android в DataStore (`update_check_interval`, `last_update_check_at`), на сервере — в конфиге (`update_interval`, `update_last_checked_at`, проверка при старте окна и кнопка/пункт трея — `server/src/updates.rs`, WinHTTP FFI).
   * Android скачивает APK в `cacheDir/updates` (проверка размера и SHA-256 из GitHub `digest`, установка через FileProvider и системный установщик; для этого нужны `REQUEST_INSTALL_PACKAGES` и разрешение «установка из неизвестных источников» для приложения). Сервер скачивает MSI в `%APPDATA%\DashOne\updates` (проверка размера и SHA-256 из `digest`) и после подтверждения запускает `msiexec /i`; установщик сам завершает запущенный сервер и `LhmHelper.exe` перед заменой, так что обновление из окна работает без ручного закрытия.
   * Если прямой загрузки/установки нет или она не удалась, UI всегда предлагает открыть страницу релиза на GitHub. Имена релизных файлов не менять: `DashOne-<версия>.apk` и `DashOneServer-<версия>-x64.msi`.

---

## 🛠️ Сборка и проверка

### Сборка Android-приложения:

Для компиляции Kotlin:
```powershell
& .\android\gradlew.bat -p android compileDebugKotlin
```

Для полной сборки Debug APK:
```powershell
& .\android\gradlew.bat -p android assembleDebug
```
Собранный файл будет находиться по пути:
`android/app/build/outputs/apk/debug/app-debug.apk`

### Запуск и тестирование сервера:

Для сборки сервера (Rust + LhmHelper) в `server\dist\`:
```powershell
server\build.bat
```
(нужны cargo и штатный `csc.exe` .NET Framework; Python не нужен). Запуск собранного сервера: `server\dist\DashOneServer.exe` — откроется окно (крестик сворачивает в трей, выход — из трея; `--tray` — старт сразу в трее; флаги — `--help`, настройки PIN/языка также можно задать флагами `--set-pin`/`--lang`).

Для сборки MSI-установщика (WiX Toolset скачивается автоматически в `server/tools/`):
```powershell
server\build_msi.bat
```
Готовый файл: `server\dist\DashOneServer-<версия>-x64.msi`

Для подготовки файлов релиза (MSI + APK) в папку `release\`:
```powershell
make_release.bat
```

---

## ⚠️ Известные подводные камни (Pitfalls)

1. **`loadColor` в Compose**:
   * Хелпер `loadColor` определен в `com.dashone.ui.theme.Color.kt`.
   * Не объявляйте одноименную функцию в других файлах (например, в `MetricCard.kt`), иначе компилятор Kotlin выдаст `Overload resolution ambiguity`.
2. **`Divider` в Material 3**:
   * Стандартный компонент `Divider` устарел в Compose Material 3. Используйте `HorizontalDivider`.
3. **Права Администратора для сервера**:
   * LibreHardwareMonitor требует привилегий Администратора для опроса сенсоров процессора (MSR регистры) и материнской платы. Без прав Администратора значения CPU температуры могут возвращать `None`.
4. **Wake-on-LAN в Windows**:
   * В BIOS компьютера должна быть включена опция `Wake-on-LAN` (или `PCI-E Device Power On`).
   * В свойствах сетевого адаптера в диспетчере устройств Windows на вкладке «Управление электропитанием» должна стоять галочка «Разрешить этому устройству выводить компьютер из ждущего режима».
5. **Захват FPS (PresentMon и DXGI-запас)**:
   * PresentMon 2.x для захвата кадров требует прав Администратора или членства в группе «Performance Log Users» — без этого сессия ETW падает с `access denied`. Сервер по умолчанию перезапускается от Администратора (UAC), но при `--no-elevate`/отказе UAC PresentMon не работает.
   * Запасной путь — DXGI Output Duplication (`server/src/dup.rs`): отдельный процесс `DashOneServer.exe --fps-dup-helper` (скрытый флаг, не документировать в --help), меряет кадры на выходе монитора — работает без прав и для любых API (Vulkan/OpenGL). Включается автоматически, если PresentMon/RTSS/MAHM не дали FPS. Индексы vtable DXGI в dup.rs сверены с dxgi.h SDK — не менять без повторной сверки.
   * Diagnostic-лог обоих захватов: `%APPDATA%\DashOne\fps.log` (кап 256 КБ).

6. **Мультимедиа (клавиши, громкость, перемотка)**:
   * Медиаклавиши (`VK_MEDIA_*`, `VK_VOLUME_*`) шлются через `keybd_event` (`send_key` в `win32.rs`) — оболочка Windows маршрутизирует их в активную мультимедийную сессию (SMTC), поэтому работают даже когда плеер свёрнут; прав Администратора не нужно.
   * Абсолютная громкость и mute — через COM `IAudioEndpointVolume` (`server/src/media.rs`): COM инициализируется/освобождается на вызывающем потоке (потоки `spawn_blocking`), интерфейс создаётся заново на каждый вызов. GUID и индексы vtable сверены с заголовками SDK (mmdeviceapi.h, endpointvolume.h) и на живом устройстве — не менять без повторной сверки. Внимание: `Activate` у `IMMDevice` — слот 3, а не 6.
   * Перемотки в медиаклавишах нет — `seek_forward`/`seek_backward` шлют стрелки вправо/влево; шаг зависит от плеера на ПК (браузеры, VLC, Media Player).
   * Телеметрия содержит блок `media` (`volumePercent`, `muted`), читаемый раз в секунду; при отсутствии аудиоустройства поля `null` — UI должен это переживать.
