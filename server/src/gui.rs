// Окно сервера на egui/eframe — тёмная тема и вкладки в духе прежней
// CustomTkinter-версии (шапка со статусом/IP/PIN, вкладки Главная/Настройки/
// О программе, журнал), плюс трей на tray-icon: крестик сворачивает в трей,
// выход — из меню трея, старт с --tray — сразу в трее без окна.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, Context, RichText, ScrollArea, TextEdit, Ui, ViewportCommand,
};
use tokio::sync::watch;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::{now_ms, ConfigStore, TrustedDevices};
use crate::server::ServerState;
use crate::updates::{self, UpdateInfo};
use crate::win32;

const VERSION: &str = env!("CARGO_PKG_VERSION");

// ─── Современная тёмная палитра ──────────────────────────────────────
// Глубокий сине-чёрный фон, приподнятые поверхности-карточки, синий акцент.
const BG: Color32 = Color32::from_rgb(18, 20, 26); // фон окна
const SURFACE: Color32 = Color32::from_rgb(25, 28, 36); // шапка/подвал
const CARD: Color32 = Color32::from_rgb(30, 34, 44); // карточки, кнопки
const CARD_HOVER: Color32 = Color32::from_rgb(38, 43, 55);
const BORDER: Color32 = Color32::from_rgb(44, 50, 63); // тонкие рамки
const ACCENT: Color32 = Color32::from_rgb(79, 163, 247); // синий
const TEXT: Color32 = Color32::from_rgb(232, 234, 240);
const TEXT_DIM: Color32 = Color32::from_rgb(150, 158, 173);
const SUCCESS: Color32 = Color32::from_rgb(61, 214, 140);
const DANGER: Color32 = Color32::from_rgb(247, 109, 109);
const LOG_BG: Color32 = Color32::from_rgb(13, 15, 20); // фон журнала
const KOFI: Color32 = Color32::from_rgb(244, 143, 177); // розовый Ko-fi

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Main,
    Settings,
    About,
}

#[derive(Clone, Copy, PartialEq)]
enum PinMode {
    Random,
    Custom,
}

pub struct GuiContext {
    pub config: Arc<Mutex<ConfigStore>>,
    pub devices: Arc<Mutex<TrustedDevices>>,
    pub server_state: Arc<ServerState>,
    pub runtime: tokio::runtime::Handle,
    pub port: u16,
    pub lang: String,
    pub start_hidden: bool,
}

// ─── Локализованные строки GUI ───────────────────────────────────────

struct GuiStrings {
    title: &'static str,
    tab_main: &'static str,
    tab_settings: &'static str,
    tab_about: &'static str,
    status_running: &'static str,
    status_stopped: &'static str,
    fmt_ip_mac: &'static str,
    fmt_pin: &'static str,
    btn_start_server: &'static str,
    btn_stop_server: &'static str,
    btn_check_updates: &'static str,
    btn_download_update: &'static str,
    lang_label: &'static str,
    interval_label: &'static str,
    interval_items: [&'static str; 5],
    chk_pin: &'static str,
    radio_random: &'static str,
    radio_custom: &'static str,
    btn_apply_pin: &'static str,
    chk_autostart: &'static str,
    chk_autostart_min: &'static str,
    grp_devices: &'static str,
    devices_empty: &'static str,
    btn_forget_device: &'static str,
    btn_refresh_devices: &'static str,
    grp_log: &'static str,
    fmt_footer: &'static str,
    update_not_checked: &'static str,
    fmt_update_available: &'static str,
    update_current: &'static str,
    update_failed: &'static str,
    fmt_update_downloaded: &'static str,
    update_download_failed: &'static str,
    tray_open: &'static str,
    tray_check_updates: &'static str,
    tray_autostart: &'static str,
    tray_exit: &'static str,
    about_text: &'static str,
    about_github: &'static str,
    about_kofi: &'static str,
    about_admin_note: &'static str,
    install_prompt_title: &'static str,
    install_prompt: &'static str,
    btn_install_now: &'static str,
    btn_cancel: &'static str,
    btn_ok: &'static str,
    error_title: &'static str,
    log_pin_saved: &'static str,
    log_pin_random: &'static str,
    log_pin_enabled: &'static str,
    log_pin_disabled: &'static str,
    log_autostart_on: &'static str,
    log_autostart_off: &'static str,
    log_autostart_min_on: &'static str,
    log_autostart_min_off: &'static str,
    log_hidden_tray: &'static str,
    log_server_stopped: &'static str,
    pin_invalid: &'static str,
    autostart_failed: &'static str,
}

const RU: GuiStrings = GuiStrings {
    title: "DashOne Server",
    tab_main: "Главная",
    tab_settings: "Настройки",
    tab_about: "О программе",
    status_running: "● Работает (порт {port})",
    status_stopped: "○ Остановлен",
    fmt_ip_mac: "IP: {ip}    MAC: {mac}    Порт: {port}",
    fmt_pin: "PIN подключения: {pin}",
    btn_start_server: "Запустить сервер",
    btn_stop_server: "Остановить сервер",
    btn_check_updates: "Проверить обновления",
    btn_download_update: "Скачать и установить обновление",
    lang_label: "Язык интерфейса:",
    interval_label: "Проверка обновлений:",
    interval_items: ["Каждый запуск", "Ежедневно", "Еженедельно", "Ежемесячно", "Никогда"],
    chk_pin: "Требовать PIN при подключении",
    radio_random: "Случайный PIN при каждом запуске",
    radio_custom: "Свой PIN:",
    btn_apply_pin: "Сохранить PIN",
    chk_autostart: "Автозапуск при входе в Windows",
    chk_autostart_min: "Запускать свёрнутым (в трее)",
    grp_devices: "Доверенные устройства",
    devices_empty: "Запомненных устройств нет",
    btn_forget_device: "Забыть",
    btn_refresh_devices: "Обновить",
    grp_log: "Журнал",
    fmt_footer: "DashOne Server v{version} • Rust",
    update_not_checked: "Обновления не проверялись в этом запуске",
    fmt_update_available: "Доступна версия {version}",
    update_current: "Установлена актуальная версия",
    update_failed: "Не удалось проверить обновления",
    fmt_update_downloaded: "Загружено: {path}",
    update_download_failed: "Не удалось скачать обновление",
    tray_open: "Открыть окно",
    tray_check_updates: "Проверить обновления",
    tray_autostart: "Автозапуск",
    tray_exit: "Выход",
    about_text: "DashOne Server v{version}\n\nDashOne — продолжение проекта DashKotlin, развивается с упором на оптимизацию. Программа отправляет телеметрию компьютера напрямую на ваш телефон: температуру процессора и видеокарты, загрузку, память, а в играх — ещё и FPS.\n\nС телефона можно открыть терминал, посмотреть запущенные процессы, заблокировать или выключить ПК и разбудить его по сети.\n\nДля обратной связи: Discord — @blvckjxck",
    about_github: "GitHub: https://github.com/blvckjxck",
    about_kofi: "Поддержать автора: Ko-fi — https://ko-fi.com/blvckjxck",
    about_admin_note: "Запуск от администратора нужен для того, чтобы датчик процессора отдавал температуру.",
    install_prompt_title: "Обновление готово",
    install_prompt: "Обновление {version} загружено.\n\nУстановить сейчас? Установщик сам завершит запущенный сервер.",
    btn_install_now: "Установить",
    btn_cancel: "Отмена",
    btn_ok: "ОК",
    error_title: "Ошибка",
    log_pin_saved: "Свой PIN подключения сохранён",
    log_pin_random: "Случайный PIN при каждом запуске включён",
    log_pin_enabled: "Защита подключений PIN включена",
    log_pin_disabled: "Защита подключений PIN выключена (менее безопасно)",
    log_autostart_on: "Автозапуск включён",
    log_autostart_off: "Автозапуск выключён",
    log_autostart_min_on: "Автозапуск: старт свёрнутым (в трее)",
    log_autostart_min_off: "Автозапуск: старт с окном",
    log_hidden_tray: "Окно скрыто в трей, сервер продолжает работу",
    log_server_stopped: "Сервер остановлен из окна настроек",
    pin_invalid: "PIN должен быть ровно из 4 цифр.",
    autostart_failed: "Не удалось изменить автозапуск (запись в реестр).",
};

const EN: GuiStrings = GuiStrings {
    title: "DashOne Server",
    tab_main: "Main",
    tab_settings: "Settings",
    tab_about: "About",
    status_running: "● Running (port {port})",
    status_stopped: "○ Stopped",
    fmt_ip_mac: "IP: {ip}    MAC: {mac}    Port: {port}",
    fmt_pin: "Connection PIN: {pin}",
    btn_start_server: "Start server",
    btn_stop_server: "Stop server",
    btn_check_updates: "Check for updates",
    btn_download_update: "Download and install update",
    lang_label: "Interface language:",
    interval_label: "Update check:",
    interval_items: ["Every launch", "Daily", "Weekly", "Monthly", "Never"],
    chk_pin: "Require PIN for connections",
    radio_random: "Random PIN on every start",
    radio_custom: "Custom PIN:",
    btn_apply_pin: "Save PIN",
    chk_autostart: "Start with Windows",
    chk_autostart_min: "Start minimized (in tray)",
    grp_devices: "Trusted devices",
    devices_empty: "No remembered devices",
    btn_forget_device: "Forget",
    btn_refresh_devices: "Refresh",
    grp_log: "Log",
    fmt_footer: "DashOne Server v{version} • Rust",
    update_not_checked: "Updates not checked in this session",
    fmt_update_available: "Version {version} is available",
    update_current: "You are on the latest version",
    update_failed: "Update check failed",
    fmt_update_downloaded: "Downloaded: {path}",
    update_download_failed: "Update download failed",
    tray_open: "Open window",
    tray_check_updates: "Check for updates",
    tray_autostart: "Autostart",
    tray_exit: "Exit",
    about_text: "DashOne Server v{version}\n\nDashOne is a continuation of the DashKotlin project, actively developed with a focus on optimization. This program sends your PC's telemetry straight to your phone: CPU and GPU temperatures, load, memory — plus FPS while gaming.\n\nFrom the phone you can open a terminal, see what's running, lock or shut down the PC, and wake it up over the network.\n\nFor feedback: Discord — @blvckjxck",
    about_github: "GitHub: https://github.com/blvckjxck",
    about_kofi: "Support the author: Ko-fi — https://ko-fi.com/blvckjxck",
    about_admin_note: "Running as Administrator is needed for the CPU sensor to report its temperature.",
    install_prompt_title: "Update ready",
    install_prompt: "Update {version} has been downloaded.\n\nInstall now? The installer will close the running server by itself.",
    btn_install_now: "Install",
    btn_cancel: "Cancel",
    btn_ok: "OK",
    error_title: "Error",
    log_pin_saved: "Custom connection PIN saved",
    log_pin_random: "Random PIN on every start enabled",
    log_pin_enabled: "PIN connection protection enabled",
    log_pin_disabled: "PIN connection protection disabled (less secure)",
    log_autostart_on: "Autostart enabled",
    log_autostart_off: "Autostart disabled",
    log_autostart_min_on: "Autostart: start minimized (in tray)",
    log_autostart_min_off: "Autostart: start with window",
    log_hidden_tray: "Window hidden to tray, server keeps running",
    log_server_stopped: "Server stopped from the settings window",
    pin_invalid: "PIN must be exactly 4 digits.",
    autostart_failed: "Could not change autostart (registry write).",
};

fn strings(lang: &str) -> &'static GuiStrings {
    if lang == "en" {
        &EN
    } else {
        &RU
    }
}

const INTERVAL_CODES: [&str; 5] = ["every_launch", "daily", "weekly", "monthly", "never"];

// ─── Фоновые потоки обновлений/сервера: результаты через флаги ───────

static UPDATE_CHECK_DONE: AtomicBool = AtomicBool::new(false);
static UPDATE_DOWNLOAD_DONE: AtomicBool = AtomicBool::new(false);
static SERVER_TASK_DONE: AtomicBool = AtomicBool::new(false);
static PENDING_UPDATE: OnceLock<Mutex<Option<UpdateInfo>>> = OnceLock::new();
static PENDING_DOWNLOAD_PATH: OnceLock<Mutex<Option<std::path::PathBuf>>> = OnceLock::new();
static PENDING_DOWNLOAD_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn pending_update() -> &'static Mutex<Option<UpdateInfo>> {
    PENDING_UPDATE.get_or_init(|| Mutex::new(None))
}

fn spawn_update_check(config: Arc<Mutex<ConfigStore>>) {
    std::thread::spawn(move || {
        match updates::check_latest() {
            Ok(info) => {
                if let Ok(mut cfg) = config.lock() {
                    cfg.set_last_update_checked(now_ms());
                }
                if let Ok(mut slot) = pending_update().lock() {
                    *slot = Some(info);
                }
            }
            Err(e) => {
                win32::log_line(&format!("Проверка обновлений не удалась: {e}"));
                if let Ok(mut slot) = pending_update().lock() {
                    *slot = None;
                }
            }
        }
        UPDATE_CHECK_DONE.store(true, Ordering::SeqCst);
    });
}

fn spawn_update_download(info: UpdateInfo) {
    std::thread::spawn(move || {
        match updates::download(&info) {
            Ok(path) => {
                if let Ok(mut slot) = PENDING_DOWNLOAD_PATH.get_or_init(|| Mutex::new(None)).lock() {
                    *slot = Some(path);
                }
            }
            Err(e) => {
                if let Ok(mut slot) =
                    PENDING_DOWNLOAD_ERROR.get_or_init(|| Mutex::new(None)).lock()
                {
                    *slot = Some(e);
                }
            }
        }
        UPDATE_DOWNLOAD_DONE.store(true, Ordering::SeqCst);
    });
}

fn format_date_ms(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let days = ms / 86_400_000;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{d:02}.{m:02}.{year}")
}

// ─── Трей ────────────────────────────────────────────────────────────

struct TrayItems {
    open: MenuItem,
    check: MenuItem,
    autostart: CheckMenuItem,
    exit: MenuItem,
}

fn build_tray_menu(s: &GuiStrings, autostart_checked: bool) -> Option<(Menu, TrayItems)> {
    let menu = Menu::new();
    let items = TrayItems {
        open: MenuItem::new(s.tray_open, true, None),
        check: MenuItem::new(s.tray_check_updates, true, None),
        autostart: CheckMenuItem::new(s.tray_autostart, true, autostart_checked, None),
        exit: MenuItem::new(s.tray_exit, true, None),
    };
    let _ = menu.append(&items.open);
    let _ = menu.append(&items.check);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&items.autostart);
    let _ = menu.append(&items.exit);
    Some((menu, items))
}

fn decoded_icon() -> Option<image::DynamicImage> {
    image::load_from_memory(include_bytes!("../../icon.ico")).ok()
}

fn create_tray(lang: &str) -> Option<(TrayIcon, TrayItems)> {
    let s = strings(lang);
    let (menu, items) = build_tray_menu(s, win32::autostart_is_set())?;
    let img = decoded_icon()?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let icon = tray_icon::Icon::from_rgba(rgba.into_raw(), w, h).ok()?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_tooltip(format!("DashOne Server v{VERSION}"))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    Some((tray, items))
}

// ─── Приложение ──────────────────────────────────────────────────────

struct GuiApp {
    config: Arc<Mutex<ConfigStore>>,
    devices: Arc<Mutex<TrustedDevices>>,
    server_state: Arc<ServerState>,
    runtime: tokio::runtime::Handle,
    port: u16,
    lang: String,
    ip_text: String,
    mac_text: String,
    tab: Tab,
    pin_enabled: bool,
    pin_mode: PinMode,
    pin_edit: String,
    autostart: bool,
    interval_idx: usize,
    log_text: String,
    server_running: bool,
    shutdown_tx: Option<watch::Sender<bool>>,
    server_task: Option<tokio::task::JoinHandle<()>>,
    update_info: Option<UpdateInfo>,
    update_kind: u8,
    update_arg: String,
    devices_entries: Vec<(String, String, i64)>,
    tray: Option<TrayIcon>,
    tray_items: Option<TrayItems>,
    tray_available: bool,
    should_exit: bool,
    show_install_prompt: bool,
    error_text: Option<String>,
}

impl GuiApp {
    fn s(&self) -> &'static GuiStrings {
        strings(&self.lang)
    }

    fn refresh_devices(&mut self) {
        let mut entries: Vec<(String, String, i64)> = Vec::new();
        if let Ok(devices) = self.devices.lock() {
            for (id, dev) in &devices.map {
                entries.push((id.clone(), dev.name.clone(), dev.last_seen_at));
            }
        }
        entries.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        self.devices_entries = entries;
    }

    fn start_server(&mut self) {
        if self.server_task.is_some() {
            return;
        }
        let (tx, rx) = watch::channel(false);
        self.shutdown_tx = Some(tx);
        let server_state = self.server_state.clone();
        let port = self.port;
        let task = self.runtime.spawn(async move {
            if let Err(e) = crate::server::run(server_state, port, rx).await {
                win32::log_line(&format!("Сбой запуска сервера: {e}"));
            }
            SERVER_TASK_DONE.store(true, Ordering::SeqCst);
        });
        self.server_task = Some(task);
        self.server_running = true;
    }

    fn stop_server(&mut self, announce: bool) {
        if let Some(tx) = &self.shutdown_tx {
            let _ = tx.send(true);
        }
        self.server_task = None;
        self.server_running = false;
        if announce {
            win32::log_line(self.s().log_server_stopped);
        }
    }

    fn set_autostart(&mut self, value: bool) {
        let s = self.s();
        let minimized = self.config.lock().unwrap().autostart_minimized();
        if win32::autostart_set(value, minimized) {
            self.autostart = value;
            if let Some(items) = &self.tray_items {
                let _ = items.autostart.set_checked(value);
            }
            win32::log_line(if value { s.log_autostart_on } else { s.log_autostart_off });
        } else {
            self.error_text = Some(s.autostart_failed.to_string());
        }
    }

    /// «Запускать свёрнутым»: сохраняем настройку и, если автозапуск
    /// включён, перезаписываем запись реестра с новым флагом --tray.
    fn set_autostart_minimized(&mut self, value: bool) {
        let s = self.s();
        self.config.lock().unwrap().set_autostart_minimized(value);
        if self.autostart && !win32::autostart_set(true, value) {
            self.error_text = Some(s.autostart_failed.to_string());
        }
        win32::log_line(if value {
            s.log_autostart_min_on
        } else {
            s.log_autostart_min_off
        });
    }

    fn set_language(&mut self, lang: &str) {
        if lang == self.lang {
            return;
        }
        self.config.lock().unwrap().set_lang(lang);
        self.lang = lang.to_string();
        // Пересобираем меню трея на новом языке.
        if let Some(tray) = &self.tray {
            let s = self.s();
            if let Some((menu, items)) = build_tray_menu(s, self.autostart) {
                let _ = tray.set_menu(Some(Box::new(menu)));
                self.tray_items = Some(items);
            }
        }
    }

    fn maybe_auto_check_updates(&self) {
        let (interval, last) = {
            let cfg = self.config.lock().unwrap();
            (cfg.update_interval(), cfg.last_update_checked())
        };
        let due = match interval.as_str() {
            "never" => false,
            "every_launch" => true,
            "daily" => last <= 0 || now_ms() - last >= 24 * 60 * 60 * 1000,
            "weekly" => last <= 0 || now_ms() - last >= 7 * 24 * 60 * 60 * 1000,
            "monthly" => last <= 0 || now_ms() - last >= 30 * 24 * 60 * 60 * 1000,
            _ => true,
        };
        if due {
            spawn_update_check(self.config.clone());
        }
    }

    fn on_update_checked(&mut self) {
        let s = self.s();
        let pending = pending_update().lock().ok().and_then(|mut slot| slot.take());
        match pending {
            Some(info) if updates::is_newer(&info.version, VERSION) => {
                self.update_kind = 1;
                self.update_arg = info.version.clone();
                self.update_info = Some(info.clone());
                win32::log_line(&format!("Доступна новая версия сервера: {}", info.version));
            }
            Some(_) => {
                self.update_info = None;
                self.update_kind = 2;
                self.update_arg.clear();
                win32::log_line(s.update_current);
            }
            None => {
                self.update_info = None;
                self.update_kind = 3;
                self.update_arg.clear();
            }
        }
    }

    fn on_update_downloaded(&mut self) {
        let s = self.s();
        let path = PENDING_DOWNLOAD_PATH
            .get_or_init(|| Mutex::new(None))
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let error = PENDING_DOWNLOAD_ERROR
            .get_or_init(|| Mutex::new(None))
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(path) = path {
            self.update_kind = 4;
            self.update_arg = path.display().to_string();
            self.show_install_prompt = true;
            win32::log_line(&format!("Обновление загружено: {}", path.display()));
        } else if let Some(e) = error {
            self.update_kind = 5;
            self.update_arg.clear();
            win32::log_line(&format!("Скачивание обновления не удалось: {e}"));
            self.error_text = Some(e);
        }
        let _ = s;
    }

    fn update_status_text(&self) -> String {
        let s = self.s();
        match self.update_kind {
            1 => s.fmt_update_available.replace("{version}", &self.update_arg),
            2 => s.update_current.to_string(),
            3 => s.update_failed.to_string(),
            4 => s.fmt_update_downloaded.replace("{path}", &self.update_arg),
            5 => s.update_download_failed.to_string(),
            _ => s.update_not_checked.to_string(),
        }
    }

    fn poll_events(&mut self, ctx: &Context) {
        ctx.request_repaint_after(Duration::from_millis(200));

        // Журнал из очереди сервера.
        let lines = win32::drain_log_queue();
        if !lines.is_empty() {
            for line in lines {
                self.log_text.push_str(&line);
                self.log_text.push_str("\r\n");
            }
            if self.log_text.len() > 120_000 {
                let cut = self.log_text.len() / 2;
                if let Some(pos) = self.log_text[cut..].find('\n') {
                    self.log_text.drain(..cut + pos + 1);
                }
            }
        }

        // Фоновые потоки: сервер, обновления.
        if SERVER_TASK_DONE.swap(false, Ordering::SeqCst) {
            self.server_running = false;
            self.server_task = None;
        }
        if UPDATE_CHECK_DONE.swap(false, Ordering::SeqCst) {
            self.on_update_checked();
        }
        if UPDATE_DOWNLOAD_DONE.swap(false, Ordering::SeqCst) {
            self.on_update_downloaded();
        }

        // Трей: клики и меню.
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick { .. } => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                _ => {}
            }
        }
        let ids = self.tray_items.as_ref().map(|it| {
            (
                it.open.id().clone(),
                it.check.id().clone(),
                it.autostart.id().clone(),
                it.exit.id().clone(),
            )
        });
        if let Some((open_id, check_id, auto_id, exit_id)) = ids {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if ev.id == open_id {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                } else if ev.id == check_id {
                    spawn_update_check(self.config.clone());
                } else if ev.id == auto_id {
                    let now = !self.autostart;
                    self.set_autostart(now);
                } else if ev.id == exit_id {
                    self.should_exit = true;
                    self.stop_server(false);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        if self.should_exit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn ui_header(&mut self, ui: &mut Ui) {
        let s = self.s();
        ui.horizontal(|ui| {
            ui.heading(RichText::new(s.title).size(24.0).strong());
            // Бейдж версии — скруглённая пилюля с акцентом.
            let badge = egui::Frame::default()
                .fill(ACCENT.gamma_multiply(0.16))
                .corner_radius(egui::CornerRadius::same(100))
                .inner_margin(egui::Margin::symmetric(10, 3));
            badge.show(ui, |ui| {
                ui.label(
                    RichText::new(format!("v{VERSION}"))
                        .color(ACCENT)
                        .strong()
                        .size(12.0),
                );
            });
        });
        ui.add_space(6.0);
        let (dot, status) = if self.server_running {
            (
                RichText::new("●").color(SUCCESS),
                s.status_running.replace("{port}", &self.port.to_string()),
            )
        } else {
            (
                RichText::new("●").color(DANGER),
                s.status_stopped.to_string(),
            )
        };
        ui.horizontal(|ui| {
            ui.label(dot);
            ui.label(status);
        });
        let ip_line = s
            .fmt_ip_mac
            .replace("{ip}", &self.ip_text)
            .replace("{mac}", &self.mac_text)
            .replace("{port}", &self.port.to_string());
        ui.label(RichText::new(ip_line).color(TEXT_DIM).size(13.0));
        let pin = self.config.lock().unwrap().display_pin();
        ui.label(
            RichText::new(s.fmt_pin.replace("{pin}", &pin))
                .size(19.0)
                .strong(),
        );
    }

    fn ui_main_tab(&mut self, ui: &mut Ui) {
        let s = self.s();
        ui.horizontal(|ui| {
            let start_label = if self.server_running {
                s.btn_stop_server
            } else {
                s.btn_start_server
            };
            // Главная кнопка — залитая: синяя (запуск) или красная (стоп).
            let start_btn = egui::Button::new(
                RichText::new(start_label).strong().color(Color32::WHITE),
            )
            .fill(if self.server_running { DANGER } else { ACCENT })
            .stroke(egui::Stroke::NONE)
            .corner_radius(egui::CornerRadius::same(9))
            .min_size(egui::vec2(150.0, 32.0));
            if ui.add(start_btn).clicked() {
                if self.server_running {
                    self.stop_server(true);
                } else {
                    self.start_server();
                }
            }
        });
        ui.add_space(10.0);
        // Журнал — тёмная утопленная карточка, заполняет остаток места.
        card(ui, s.grp_log, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut self.log_text)
                            .desired_width(f32::INFINITY)
                            .font(egui::FontId::monospace(13.0))
                            .interactive(false)
                            .frame(egui::Frame::NONE),
                    );
                });
        });
    }

    fn ui_settings_tab(&mut self, ui: &mut Ui) {
        let s = self.s();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Язык
                card(ui, s.lang_label, |ui| {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(self.lang == "ru", "Русский").clicked() {
                            self.set_language("ru");
                        }
                        if ui.selectable_label(self.lang == "en", "English").clicked() {
                            self.set_language("en");
                        }
                    });
                });
                ui.add_space(8.0);

                // PIN
                card(ui, "", |ui| {
                    if ui.checkbox(&mut self.pin_enabled, s.chk_pin).changed() {
                        self.config
                            .lock()
                            .unwrap()
                            .set_pin_enabled(self.pin_enabled);
                        win32::log_line(if self.pin_enabled {
                            s.log_pin_enabled
                        } else {
                            s.log_pin_disabled
                        });
                    }
                    ui.add_enabled_ui(self.pin_enabled, |ui: &mut Ui| {
                        let before = self.pin_mode;
                        ui.radio_value(&mut self.pin_mode, PinMode::Random, s.radio_random);
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.pin_mode, PinMode::Custom, s.radio_custom);
                            ui.add(
                                TextEdit::singleline(&mut self.pin_edit)
                                    .password(true)
                                    .desired_width(80.0)
                                    .hint_text("1234"),
                            );
                            if ui.button(s.btn_apply_pin).clicked() {
                                let pin = self.pin_edit.trim().to_string();
                                if pin.len() == 4 && pin.chars().all(|c| c.is_ascii_digit()) {
                                    self.config.lock().unwrap().set_custom_pin(&pin);
                                    self.pin_mode = PinMode::Custom;
                                    win32::log_line(s.log_pin_saved);
                                } else {
                                    self.error_text = Some(s.pin_invalid.to_string());
                                }
                            }
                        });
                        if self.pin_mode != before && self.pin_mode == PinMode::Random {
                            self.config.lock().unwrap().clear_custom_pin();
                            win32::log_line(s.log_pin_random);
                        }
                    });
                });
                ui.add_space(8.0);

                // Автозапуск и обновления
                card(ui, "", |ui| {
                    let mut autostart = self.autostart;
                    if ui.checkbox(&mut autostart, s.chk_autostart).changed() {
                        self.set_autostart(autostart);
                    }
                    if self.autostart {
                        let mut minimized = self.config.lock().unwrap().autostart_minimized();
                        if ui.checkbox(&mut minimized, s.chk_autostart_min).changed() {
                            self.set_autostart_minimized(minimized);
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(s.interval_label);
                        egui::ComboBox::from_id_salt("update_interval")
                            .selected_text(s.interval_items[self.interval_idx])
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                for (i, item) in s.interval_items.iter().enumerate() {
                                    if ui
                                        .selectable_value(&mut self.interval_idx, i, *item)
                                        .clicked()
                                    {
                                        self.config
                                            .lock()
                                            .unwrap()
                                            .set_update_interval(INTERVAL_CODES[i]);
                                    }
                                }
                            });
                    });
                    let status = self.update_status_text();
                    ui.label(status);
                    ui.horizontal(|ui| {
                        if ui.button(s.btn_check_updates).clicked() {
                            spawn_update_check(self.config.clone());
                        }
                        if ui
                            .add_enabled(
                                self.update_info.is_some(),
                                egui::Button::new(s.btn_download_update),
                            )
                            .clicked()
                        {
                            if let Some(info) = self.update_info.clone() {
                                spawn_update_download(info);
                            }
                        }
                    });
                });
                ui.add_space(8.0);

                // Доверенные устройства
                self.refresh_devices();
                card(ui, s.grp_devices, |ui| {
                    if ui.button(s.btn_refresh_devices).clicked() {
                        self.refresh_devices();
                    }
                    if self.devices_entries.is_empty() {
                        ui.label(RichText::new(s.devices_empty).color(TEXT_DIM));
                    }
                    let mut forget_id: Option<String> = None;
                    for (id, name, last_seen) in &self.devices_entries {
                        ui.horizontal(|ui| {
                            let date = format_date_ms(*last_seen);
                            let label = if date.is_empty() {
                                name.clone()
                            } else {
                                format!("{name}  ({date})")
                            };
                            ui.label(label);
                            if ui.small_button(s.btn_forget_device).clicked() {
                                forget_id = Some(id.clone());
                            }
                        });
                    }
                    if let Some(id) = forget_id {
                        let name = {
                            let mut devices = self.devices.lock().unwrap();
                            let n = devices
                                .map
                                .get(&id)
                                .map(|d| d.name.clone())
                                .unwrap_or_else(|| id.clone());
                            devices.forget(&id);
                            n
                        };
                        win32::log_line(&format!("Устройство забыто: {name}"));
                        self.refresh_devices();
                    }
                });
            });
    }

    fn ui_about_tab(&mut self, ui: &mut Ui) {
        let s = self.s();
        ScrollArea::vertical().show(ui, |ui| {
            card(ui, "", |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(s.about_text.replace("{version}", VERSION)).size(13.0),
                    )
                    .wrap(),
                );
                ui.add_space(12.0);
                link(ui, s.about_github, "https://github.com/blvckjxck", ACCENT);
                ui.add_space(6.0);
                link(ui, s.about_kofi, "https://ko-fi.com/blvckjxck", KOFI);
                ui.add_space(16.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(s.about_admin_note).color(TEXT_DIM).size(12.0),
                    )
                    .wrap(),
                );
            });
        });
    }

    fn ui_modals(&mut self, ctx: &Context) {
        let s = self.s();
        if self.show_install_prompt {
            let version = self
                .update_info
                .as_ref()
                .map(|i| i.version.clone())
                .unwrap_or_default();
            let mut install = false;
            let mut cancel = false;
            egui::Window::new(s.install_prompt_title)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(s.install_prompt.replace("{version}", &version));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(s.btn_install_now).clicked() {
                            install = true;
                        }
                        if ui.button(s.btn_cancel).clicked() {
                            cancel = true;
                        }
                    });
                });
            if install {
                self.show_install_prompt = false;
                win32::run_msiexec(&self.update_arg.clone());
                win32::log_line("Запущен установщик обновления (msiexec)");
            } else if cancel {
                self.show_install_prompt = false;
            }
        }
        if let Some(error) = self.error_text.clone() {
            let mut close = false;
            egui::Window::new(s.error_title)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(error);
                    ui.add_space(8.0);
                    if ui.button(s.btn_ok).clicked() {
                        close = true;
                    }
                });
            if close {
                self.error_text = None;
            }
        }
    }
}

impl eframe::App for GuiApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Страховка: если тема по какой-то причине не тёмная — вернуть её.
        if ctx.theme() != egui::Theme::Dark {
            apply_dark_style(ctx);
        }
        self.poll_events(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Крестик — в трей, если трей есть; выход — только из трея.
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested {
            if self.should_exit {
                self.stop_server(false);
            } else if self.tray_available {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                win32::log_line(self.s().log_hidden_tray);
            }
        }

        egui::Panel::top("header")
            .frame(
                egui::Frame::default()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| {
                self.ui_header(ui);
            });

        egui::Panel::bottom("footer")
            .frame(
                egui::Frame::default()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.s().fmt_footer.replace("{version}", VERSION))
                        .color(TEXT_DIM)
                        .size(12.0),
                );
            });

        // Центральная область — оставшийся Ui корневого вьюпорта.
        let s = self.s();
        ui.add_space(4.0);
        // Современная панель вкладок: кнопки-пилюли, активная залита акцентом.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let tabs = [
                (Tab::Main, s.tab_main),
                (Tab::Settings, s.tab_settings),
                (Tab::About, s.tab_about),
            ];
            for (tab, label) in tabs {
                let active = self.tab == tab;
                let mut btn = egui::Button::new(
                    RichText::new(label)
                        .strong()
                        .color(if active { Color32::WHITE } else { TEXT_DIM }),
                )
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::vec2(100.0, 30.0));
                if active {
                    btn = btn.fill(ACCENT).stroke(egui::Stroke::NONE);
                }
                if ui.add(btn).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(10.0);
        match self.tab {
            Tab::Main => self.ui_main_tab(ui),
            Tab::Settings => self.ui_settings_tab(ui),
            Tab::About => self.ui_about_tab(ui),
        }

        self.ui_modals(&ctx);
    }
}

fn apply_dark_style(ctx: &Context) {
    // Жёстко форсируем тёмную тему (как в Python/CustomTkinter-версии),
    // но в современной палитре: глубокий сине-чёрный фон, приподнятые
    // поверхности-карточки, синий акцент и скруглённые углы.
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.window_stroke = egui::Stroke::new(1.0, BORDER);
        v.window_corner_radius = egui::CornerRadius::same(12);
        v.menu_corner_radius = egui::CornerRadius::same(10);
        v.faint_bg_color = CARD;
        v.extreme_bg_color = LOG_BG;
        v.text_edit_bg_color = Some(LOG_BG);
        v.override_text_color = Some(TEXT);
        v.weak_text_color = Some(TEXT_DIM);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = egui::Stroke::NONE;
        v.warn_fg_color = Color32::from_rgb(255, 183, 77);
        v.error_fg_color = DANGER;

        // Карточки и неинтерактивные контейнеры.
        v.widgets.noninteractive.bg_fill = CARD;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.corner_radius = egui::CornerRadius::same(12);
        v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT);

        // Кнопки в покое.
        v.widgets.inactive.bg_fill = CARD;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
        v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
        v.widgets.inactive.corner_radius = egui::CornerRadius::same(9);

        // Наведение.
        v.widgets.hovered.bg_fill = CARD_HOVER;
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT);

        // Нажатие.
        v.widgets.active.bg_fill = ACCENT;
        v.widgets.active.bg_stroke = egui::Stroke::NONE;
        v.widgets.active.fg_stroke = egui::Stroke::new(1.0, Color32::WHITE);
        v.widgets.active.corner_radius = egui::CornerRadius::same(9);

        // Открытые комбобоксы/меню.
        v.widgets.open.bg_fill = CARD;
        v.widgets.open.bg_stroke = egui::Stroke::new(1.0, BORDER);

        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(16.0, 8.0);
        style.spacing.window_margin = egui::Margin::same(14);
    });
}

/// Карточка: скруглённая поверхность с тонкой рамкой и заголовком секции.
fn card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    let frame = egui::Frame::default()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14));
    frame.show(ui, |ui| {
        if !title.is_empty() {
            ui.label(RichText::new(title).strong().size(14.0));
            ui.add_space(8.0);
        }
        add_contents(ui);
    });
}

/// Кликабельная ссылка в своём цвете: штатный виджет `Link` egui всегда
/// рисует глобальным `hyperlink_color`, поэтому берём метку с Sense::click.
/// Открытие — через Win32 ShellExecuteW: egui-winit без фичи "webbrowser"
/// команду OpenUrl молча игнорирует.
fn link(ui: &mut Ui, text: &str, url: &str, color: Color32) {
    let label = egui::Label::new(
        RichText::new(text)
            .color(color)
            .underline()
            .size(13.0),
    )
    .sense(egui::Sense::click());
    let response = ui.add(label);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() {
        win32::open_url(url);
    }
}

pub fn run(ctx: GuiContext) -> i32 {
    let lang = ctx.lang.clone();
    let tray_setup = create_tray(&lang);
    let tray_available = tray_setup.is_some();
    if !tray_available {
        win32::log_line("Не удалось создать иконку в трее");
    }

    let viewport_icon = decoded_icon().map(|img| {
        let resized = img.resize_exact(256, 256, image::imageops::FilterType::Triangle);
        let (w, h) = (resized.width(), resized.height());
        std::sync::Arc::new(egui::IconData {
            rgba: resized.into_rgba8().into_raw(),
            width: w,
            height: h,
        })
    });

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("DashOne Server v{VERSION}"))
        .with_inner_size([840.0, 640.0])
        .with_min_inner_size([700.0, 520.0])
        .with_visible(!ctx.start_hidden);
    if let Some(icon) = viewport_icon {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let result = eframe::run_native(
        &format!("DashOne Server v{VERSION}"),
        native_options,
        Box::new(move |cc| {
            apply_dark_style(&cc.egui_ctx);
            let (pin_enabled, pin_custom, interval_code) = {
                let cfg = ctx.config.lock().unwrap();
                (
                    cfg.pin_enabled(),
                    cfg.pin_is_custom(),
                    cfg.update_interval(),
                )
            };
            let interval_idx = INTERVAL_CODES
                .iter()
                .position(|c| *c == interval_code)
                .unwrap_or(0);
            let (tray, tray_items) = match tray_setup {
                Some((tray, items)) => (Some(tray), Some(items)),
                None => (None, None),
            };
            let mut app = GuiApp {
                config: ctx.config.clone(),
                devices: ctx.devices.clone(),
                server_state: ctx.server_state.clone(),
                runtime: ctx.runtime.clone(),
                port: ctx.port,
                lang: ctx.lang.clone(),
                ip_text: win32::local_ip(),
                mac_text: win32::mac_address(),
                tab: Tab::Main,
                pin_enabled,
                pin_mode: if pin_custom { PinMode::Custom } else { PinMode::Random },
                pin_edit: String::new(),
                autostart: win32::autostart_is_set(),
                interval_idx,
                log_text: String::new(),
                server_running: false,
                shutdown_tx: None,
                server_task: None,
                update_info: None,
                update_kind: 0,
                update_arg: String::new(),
                devices_entries: Vec::new(),
                tray,
                tray_items,
                tray_available,
                should_exit: false,
                show_install_prompt: false,
                error_text: None,
            };
            app.refresh_devices();
            app.start_server();
            app.maybe_auto_check_updates();
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    );
    match result {
        Ok(()) => 0,
        Err(e) => {
            win32::log_line(&format!("GUI завершилось с ошибкой: {e}"));
            1
        }
    }
}
