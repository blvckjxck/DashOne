#![windows_subsystem = "windows"]
// DashOne Server (Rust, GUI) v1.0.2
// WebSocket-телеметрия/управление на порту 5069, протокол совместим
// с Android-клиентом DashOne. Консоль не открывается: окно с журналом,
// крестик сворачивает в трей, выход — из трея. Запуск с --tray
// (автозапуск) стартует сразу в трее без окна. Если процесс запущен
// из терминала, лог дополнительно пишется в эту консоль.

mod config;
mod dup;
mod exec;
mod fps;
mod gui;
mod lhm;
mod media;
mod sensors;
mod server;
mod strings;
mod updates;
mod win32;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use config::{ConfigStore, TrustedDevices};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
struct Args {
    port: u16,
    lang: Option<String>,
    set_pin: Option<String>,
    random_pin: bool,
    pin_off: bool,
    pin_on: bool,
    autostart: Option<bool>,
    no_helper: bool,
    no_elevate: bool,
    tray: bool,
    help: bool,
    /// Служебный режим: измерение FPS через DXGI Output Duplication
    /// (запускается сервером как дочерний процесс, см. dup.rs).
    fps_dup_helper: bool,
}

fn usage() -> &'static str {
    "DashOne Server (Rust, GUI)\n\
\n\
Использование: DashOneServer [опции]\n\
\n\
  --tray             запуск в свёрнутом виде (только трей, без окна)\n\
  --port N           порт WebSocket (по умолчанию 5069)\n\
  --lang ru|en       язык интерфейса/ответов (сохраняется в конфиг)\n\
  --set-pin NNNN     установить собственный PIN из 4 цифр\n\
  --random-pin       убрать собственный PIN (случайный при каждом запуске)\n\
  --pin-off          выключить требование PIN (менее безопасно)\n\
  --pin-on           включить требование PIN\n\
  --autostart        включить автозапуск при входе в Windows\n\
  --no-autostart     выключить автозапуск\n\
  --no-helper        не запускать LhmHelper.exe (температуры будут пустыми)\n\
  --no-elevate       не перезапускать с правами администратора\n\
  --help             эта справка\n\
\n\
Переменные окружения:\n\
  DASHONE_LHM_HELPER   явный путь к LhmHelper.exe\n\
  DASHONE_PRESENTMON   явный путь к PresentMon.exe\n\
  DASHONE_NO_ELEVATE=1  то же, что --no-elevate"
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args {
        port: 5069,
        ..Default::default()
    };
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        let value = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            argv.get(*i)
                .cloned()
                .ok_or_else(|| format!("Флаг {flag} требует значение"))
        };
        match a {
            "--help" | "-h" => args.help = true,
            "--tray" | "--minimized" => args.tray = true,
            "--port" => {
                let v = value(&mut i, "--port")?;
                args.port = v
                    .parse()
                    .map_err(|_| format!("Некорректный порт: {v}"))?;
            }
            "--lang" => {
                let v = value(&mut i, "--lang")?;
                if v != "ru" && v != "en" {
                    return Err(format!("Язык должен быть ru или en: {v}"));
                }
                args.lang = Some(v);
            }
            "--set-pin" => {
                let v = value(&mut i, "--set-pin")?;
                if !(v.len() == 4 && v.chars().all(|c| c.is_ascii_digit())) {
                    return Err("PIN должен быть ровно из 4 цифр".to_string());
                }
                args.set_pin = Some(v);
            }
            "--random-pin" => args.random_pin = true,
            "--pin-off" => args.pin_off = true,
            "--pin-on" => args.pin_on = true,
            "--autostart" => args.autostart = Some(true),
            "--no-autostart" => args.autostart = Some(false),
            "--no-helper" => args.no_helper = true,
            "--no-elevate" => args.no_elevate = true,
            "--fps-dup-helper" => args.fps_dup_helper = true,
            other => return Err(format!("Неизвестный аргумент: {other}")),
        }
        i += 1;
    }
    Ok(args)
}

/// Подготовить консоль для --help/ошибок: прицепиться к терминалу родителя
/// или создать собственную, перенаправить стандартные хэндлы.
fn console_for_cli() {
    if !win32::attach_parent_console() {
        win32::alloc_console();
    }
    win32::reopen_std_handles();
    win32::set_console_mode(true);
}

fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            console_for_cli();
            eprintln!("Ошибка: {e}\n\n{}", usage());
            return 2;
        }
    };
    if args.help {
        console_for_cli();
        println!("{}", usage());
        return 0;
    }

    // Служебный режим хелпера FPS: ни повышения прав, ни окна, ни конфига —
    // только измерение кадров и печать в stdout (см. dup.rs).
    if args.fps_dup_helper {
        return dup::run_helper();
    }

    // Запуск из терминала — дополнительно зеркалим лог в консоль.
    // Из проводника/автозапуска консоли нет и не открывается.
    if !args.tray && win32::attach_parent_console() {
        win32::reopen_std_handles();
        win32::set_console_mode(true);
    }

    // Без администратора LHM не отдаст температуру CPU — перезапуск с UAC.
    let no_elevate = args.no_elevate || std::env::var("DASHONE_NO_ELEVATE").as_deref() == Ok("1");
    if !no_elevate && !win32::is_admin() {
        if win32::relaunch_elevated(&argv) {
            return 0;
        }
        win32::log_line("Не удалось перезапуститься от администратора — продолжаем без повышения прав (датчики могут быть ограничены)");
    }

    let mut config = ConfigStore::load();
    if let Some(lang) = &args.lang {
        config.set_lang(lang);
    }
    if let Some(pin) = &args.set_pin {
        config.set_custom_pin(pin);
        win32::log_line("Установлен собственный PIN подключения");
    }
    if args.random_pin {
        config.clear_custom_pin();
        win32::log_line("Сгенерирован новый случайный PIN");
    }
    if args.pin_off {
        config.set_pin_enabled(false);
        win32::log_line("Защита подключений PIN выключена (менее безопасно)");
    }
    if args.pin_on {
        config.set_pin_enabled(true);
        win32::log_line("Защита подключений PIN включена");
    }
    if let Some(enabled) = args.autostart {
        let minimized = config.autostart_minimized();
        if win32::autostart_set(enabled, minimized) {
            win32::log_line(if enabled {
                "Автозапуск включён"
            } else {
                "Автозапуск выключён"
            });
        } else {
            win32::log_line("Не удалось изменить автозапуск");
        }
    }

    let lang = config.lang();
    let config = Arc::new(Mutex::new(config));
    let devices = Arc::new(Mutex::new(TrustedDevices::load()));

    let lhm = lhm::LhmState::new(!args.no_helper);
    let telemetry = sensors::TelemetryState::new(Arc::clone(&lhm), lang.clone());
    let state = server::ServerState::new(config.clone(), devices.clone(), Arc::clone(&telemetry));

    {
        let cfg = config.lock().unwrap();
        win32::log_line(&format!("DashOne Server v{VERSION} (Rust, GUI)"));
        win32::log_line(&format!("IP: {}  |  MAC: {}", win32::local_ip(), win32::mac_address()));
        win32::log_line(&format!("PIN: {}", cfg.display_pin()));
    }
    let admin_msg = if win32::is_admin() {
        "✓ Запущено от Администратора"
    } else {
        "⚠ Нет прав Администратора (датчики могут быть ограничены)"
    };
    win32::log_line(admin_msg);
    if args.no_helper {
        win32::log_line("LhmHelper отключён (--no-helper): температуры CPU/GPU будут пустыми");
    } else if lhm::find_helper().is_none() {
        win32::log_line("LhmHelper.exe не найден — температуры CPU/GPU будут пустыми (см. server\\build.ps1)");
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            win32::log_line(&format!("Не удалось создать runtime: {e}"));
            telemetry.stop_helpers();
            lhm.stop();
            return 1;
        }
    };

    let code = gui::run(gui::GuiContext {
        config,
        devices,
        server_state: state,
        runtime: runtime.handle().clone(),
        port: args.port,
        lang,
        start_hidden: args.tray,
    });

    telemetry.stop_helpers();
    lhm.stop();
    runtime.shutdown_timeout(Duration::from_secs(2));
    code
}

fn main() {
    std::process::exit(run());
}
