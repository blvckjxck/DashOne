// Минимальный Win32 FFI без тяжёлого windows-крейта: только то, что нужно
// серверу (память, процессы, реестр, окна, время). Все сигнатуры — x86_64.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::io::Write;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub type HHandle = *mut c_void;

#[repr(C)]
pub struct MemoryStatusEx {
    pub dw_length: u32,
    pub dw_memory_load: u32,
    pub ull_total_phys: u64,
    pub ull_avail_phys: u64,
    pub ull_total_page_file: u64,
    pub ull_avail_page_file: u64,
    pub ull_total_virtual: u64,
    pub ull_avail_virtual: u64,
    pub sull_avail_extended_virtual: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct FileTime {
    pub low: u32,
    pub high: u32,
}

#[repr(C)]
pub struct ProcessEntry32W {
    pub dw_size: u32,
    pub cnt_usage: u32,
    pub process_id: u32,
    pub default_heap_id: usize,
    pub module_id: u32,
    pub cnt_threads: u32,
    pub parent_process_id: u32,
    pub pri_class_base: i32,
    pub flags: u32,
    pub exe_file: [u16; 260],
}

/// PROCESS_MEMORY_COUNTERS_EX (88 байт на x86_64): актуальные Windows
/// требуют cb >= 80, иначе K32GetProcessMemoryInfo падает с
/// ERROR_INSUFFICIENT_BUFFER (122) — Python-версия с cb=64 на таких
/// системах отдаёт memoryMb=0 у всех процессов.
#[repr(C)]
#[derive(Default)]
pub struct ProcessMemoryCounters {
    pub cb: u32,
    pub page_fault_count: u32,
    pub peak_working_set_size: usize,
    pub working_set_size: usize,
    pub quota_peak_paged_pool_usage: usize,
    pub quota_paged_pool_usage: usize,
    pub quota_peak_non_paged_pool_usage: usize,
    pub pagefile_usage: usize,
    pub peak_pagefile_usage: usize,
    pub private_working_set_size: usize,
    pub shared_commit_charge: usize,
    pub shared_commit_peak_charge: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
    fn AllocConsole() -> i32;
    fn SetStdHandle(std_handle: u32, handle: HHandle) -> i32;
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: HHandle,
    ) -> HHandle;
    fn GlobalMemoryStatusEx(lp: *mut MemoryStatusEx) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HHandle;
    fn Process32FirstW(snap: HHandle, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snap: HHandle, entry: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> HHandle;
    fn CloseHandle(h: HHandle) -> i32;
    fn K32GetProcessMemoryInfo(h: HHandle, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
    fn GetProcessTimes(h: HHandle, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
    fn QueryFullProcessImageNameW(h: HHandle, flags: u32, buf: *mut u16, size: *mut u32) -> i32;
    fn GetLocalTime(st: *mut SystemTime);
    fn GetUserDefaultUILanguage() -> u16;
    fn TerminateProcess(h: HHandle, code: u32) -> i32;
    fn OpenFileMappingA(access: u32, inherit: i32, name: *const u8) -> HHandle;
    fn MapViewOfFile(h: HHandle, access: u32, off_hi: u32, off_lo: u32, bytes: usize) -> *const c_void;
    fn UnmapViewOfFile(ptr: *const c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> HHandle;
    fn GetWindowTextLengthW(hwnd: HHandle) -> i32;
    fn GetWindowTextW(hwnd: HHandle, buf: *mut u16, max: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: HHandle, pid: *mut u32) -> u32;
    fn EnumWindows(cb: Option<extern "system" fn(HHandle, isize) -> i32>, lparam: isize) -> i32;
    fn IsWindowVisible(hwnd: HHandle) -> i32;
    fn LockWorkStation() -> i32;
    fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
}

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(hkey: HHandle, subkey: *const u16, options: u32, sam: u32, result: *mut HHandle) -> i32;
    fn RegQueryValueExW(hk: HHandle, name: *const u16, reserved: *mut c_void, lp_type: *mut u32, data: *mut u8, cb: *mut u32) -> i32;
    fn RegCloseKey(hk: HHandle) -> i32;
    fn RegSetValueExW(hk: HHandle, name: *const u16, reserved: u32, lp_type: u32, data: *const u8, cb: u32) -> i32;
    fn RegDeleteValueW(hk: HHandle, name: *const u16) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(hwnd: HHandle, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> HHandle;
}

#[link(name = "rpcrt4")]
extern "system" {
    fn UuidCreateSequential(uuid: *mut u8) -> u32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut u8, len: u32, ret_len: *mut u32) -> i32;
}

const HKEY_LOCAL_MACHINE: HHandle = 0x8000_0002usize as HHandle;
const HKEY_CURRENT_USER: HHandle = 0x8000_0001usize as HHandle;
const KEY_READ: u32 = 0x20019;
const KEY_SET_VALUE: u32 = 0x0002;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
pub const PROCESS_VM_READ: u32 = 0x0010;
pub const PROCESS_TERMINATE: u32 = 0x0001;
pub const TH32CS_SNAPPROCESS: u32 = 0x2;
const FILE_MAP_READ: u32 = 0x0004;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn round0(v: f64) -> f64 {
    v.round()
}

pub fn system_language() -> String {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    if lang_id & 0x3FF == 0x19 {
        "ru".to_string()
    } else {
        "en".to_string()
    }
}

pub fn local_ip() -> String {
    let sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return "127.0.0.1".to_string(),
    };
    if sock.connect("8.8.8.8:80").is_err() {
        return "127.0.0.1".to_string();
    }
    sock.local_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

/// Аналог uuid.getnode(): UuidCreateSequential встраивает MAC адаптера
/// в последние 6 байт UUID.
pub fn mac_address() -> String {
    let mut buf = [0u8; 16];
    let status = unsafe { UuidCreateSequential(buf.as_mut_ptr()) };
    if status != 0 {
        return "00:00:00:00:00:00".to_string();
    }
    let node = &buf[10..16];
    node.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Перезапуск с повышением прав (как ShellExecute runas в Python-версии).
/// true — взлетел (даже если пользователь откажет — родитель просто выйдет).
pub fn relaunch_elevated(args: &[String]) -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let exe_w = wide(&exe.to_string_lossy());
    let op_w = wide("runas");
    let params = args
        .iter()
        .map(|a| format!("\"{a}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let params_w = wide(&params);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_w.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    (result as usize) > 32
}

pub fn local_time_hms() -> String {
    let mut st = SystemTime::default();
    unsafe { GetLocalTime(&mut st) };
    format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
}

pub fn log_line(msg: &str) {
    let line = format!("[{}] {}", local_time_hms(), msg);
    // GUI-журнал: строки копятся в очереди, окно забирает их по таймеру.
    if let Ok(mut q) = LOG_QUEUE.lock() {
        if q.len() >= 1000 {
            q.pop_front();
        }
        q.push_back(line.clone());
    }
    if CONSOLE_MODE.load(Ordering::SeqCst) {
        println!("{line}");
        let _ = std::io::stdout().flush();
    }
}

/// Дублировать ли лог в stdout (процесс запущен из терминала или задан --help).
static CONSOLE_MODE: AtomicBool = AtomicBool::new(false);

static LOG_QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn set_console_mode(enabled: bool) {
    CONSOLE_MODE.store(enabled, Ordering::SeqCst);
}

/// Забрать накопленные строки журнала (для GUI).
pub fn drain_log_queue() -> Vec<String> {
    match LOG_QUEUE.lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(_) => Vec::new(),
    }
}

/// Прицепиться к консоли родителя (запуск из терминала). true — прицепились.
pub fn attach_parent_console() -> bool {
    unsafe { AttachConsole(0xFFFF_FFFF) != 0 }
}

/// Создать собственную консоль (для --help при запуске без терминала).
pub fn alloc_console() -> bool {
    unsafe { AllocConsole() != 0 }
}

/// Перенаправить stdout/stderr/stdin на (прицепленную или созданную) консоль:
/// у GUI-подсистемы стандартные хэндлы изначально невалидны.
pub fn reopen_std_handles() {
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const SHARE_ALL: u32 = 0x3;
    const OPEN_EXISTING: u32 = 3;
    const STD_INPUT: u32 = (-10i32) as u32;
    const STD_OUTPUT: u32 = (-11i32) as u32;
    const STD_ERROR: u32 = (-12i32) as u32;
    let invalid = (-1isize) as HHandle;
    unsafe {
        let out_w = wide("CONOUT$");
        let out = CreateFileW(
            out_w.as_ptr(),
            GENERIC_WRITE,
            SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if !out.is_null() && out != invalid {
            SetStdHandle(STD_OUTPUT, out);
            SetStdHandle(STD_ERROR, out);
        }
        let in_w = wide("CONIN$");
        let inp = CreateFileW(
            in_w.as_ptr(),
            GENERIC_READ,
            SHARE_ALL,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if !inp.is_null() && inp != invalid {
            SetStdHandle(STD_INPUT, inp);
        }
    }
}

/// Физическая RAM через GlobalMemoryStatusEx — как в Python-версии,
/// без виртуальной памяти/pagefile.
pub fn physical_ram() -> (f64, f64, f64) {
    let mut stat = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        sull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut stat) };
    if ok == 0 {
        return (0.0, 0.0, 0.0);
    }
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let total_gb = round1(stat.ull_total_phys as f64 / GIB);
    let used_gb = round1((stat.ull_total_phys - stat.ull_avail_phys) as f64 / GIB);
    let pct = if total_gb > 0.0 {
        round1(used_gb / total_gb * 100.0)
    } else {
        stat.dw_memory_load as f64
    };
    (used_gb, total_gb, pct)
}

fn reg_open(hkey: HHandle, subkey: &str, sam: u32) -> Option<HHandle> {
    let sub_w = wide(subkey);
    let mut hk: HHandle = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(hkey, sub_w.as_ptr(), 0, sam, &mut hk) };
    if rc == 0 && !hk.is_null() {
        Some(hk)
    } else {
        None
    }
}

fn reg_query_string(hkey: HHandle, subkey: &str, name: &str) -> Option<String> {
    let hk = reg_open(hkey, subkey, KEY_READ)?;
    let name_w = wide(name);
    let mut buf = vec![0u16; 512];
    let mut cb = (buf.len() * 2) as u32;
    let mut ty: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            hk,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut cb,
        )
    };
    unsafe { RegCloseKey(hk) };
    if rc != 0 {
        return None;
    }
    buf.truncate((cb as usize) / 2);
    Some(wide_to_string(&buf))
}

fn reg_query_dword(hkey: HHandle, subkey: &str, name: &str) -> Option<u32> {
    let hk = reg_open(hkey, subkey, KEY_READ)?;
    let name_w = wide(name);
    let mut val: u32 = 0;
    let mut cb = 4u32;
    let mut ty: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            hk,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            &mut val as *mut u32 as *mut u8,
            &mut cb,
        )
    };
    unsafe { RegCloseKey(hk) };
    if rc == 0 && ty == REG_DWORD {
        Some(val)
    } else {
        None
    }
}

const CPU_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

pub fn cpu_name() -> String {
    reg_query_string(HKEY_LOCAL_MACHINE, CPU_KEY, "ProcessorNameString").unwrap_or_default()
}

pub fn base_cpu_clock() -> f64 {
    reg_query_dword(HKEY_LOCAL_MACHINE, CPU_KEY, "~MHz")
        .map(|v| v as f64)
        .unwrap_or(3800.0)
}

/// (idle, kernel, user) в 100-нс тиках по каждому логическому процессору;
/// SystemProcessorPerformanceInformation = 8.
pub fn processor_times() -> Option<Vec<(u64, u64, u64)>> {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8);
    let mut cap = (cores + 16) * 48;
    loop {
        let mut buf = vec![0u8; cap];
        let mut ret_len: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(8, buf.as_mut_ptr(), cap as u32, &mut ret_len)
        };
        if status < 0 {
            // STATUS_INFO_LENGTH_MISMATCH — буфер мал, пробуем ещё раз
            if ret_len as usize > cap && ret_len > 0 {
                cap = ret_len as usize;
                continue;
            }
            return None;
        }
        let count = (ret_len as usize) / 48;
        if count == 0 {
            return None;
        }
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let off = i * 48;
            let read = |o: usize| -> u64 {
                u64::from_le_bytes(buf[off + o..off + o + 8].try_into().unwrap())
            };
            out.push((read(0), read(8), read(16)));
        }
        return Some(out);
    }
}

pub fn lock_workstation() {
    unsafe {
        LockWorkStation();
    }
}

/// Отправить нажатие клавиши (вниз + вверх). Медиаклавиши оболочка Windows
/// маршрутизирует в активную мультимедийную сессию (SMTC), поэтому работает
/// даже когда плеер свёрнут; обычные клавиши (стрелки) уходят в фокус.
pub fn send_key(vk: u16) {
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    unsafe {
        keybd_event(vk as u8, 0, 0, 0);
        keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

pub fn kill_pid(pid: u32) {
    if pid <= 4 {
        return;
    }
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

fn window_title(hwnd: HHandle) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let got = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if got <= 0 {
        return String::new();
    }
    buf.truncate(got as usize);
    wide_to_string(&buf)
}

pub fn foreground_window_info() -> (String, String) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return (String::new(), String::new());
        }
        let title = window_title(hwnd).trim().to_string();
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut proc_name = String::new();
        if pid > 0 {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !h.is_null() {
                let mut buf = vec![0u16; 1024];
                let mut size = buf.len() as u32;
                if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0 {
                    let full = String::from_utf16_lossy(&buf[..size as usize]);
                    proc_name = full
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or("")
                        .to_string();
                }
                CloseHandle(h);
            }
        }
        (title, proc_name)
    }
}

struct EnumCtx {
    titles: HashMap<u32, String>,
}

extern "system" fn enum_windows_cb(hwnd: HHandle, lparam: isize) -> i32 {
    unsafe {
        let ctx = &mut *(lparam as *mut EnumCtx);
        if IsWindowVisible(hwnd) != 0 {
            let title = window_title(hwnd);
            let title = title.trim().to_string();
            if !title.is_empty() {
                let mut pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid > 0 && !ctx.titles.contains_key(&pid) {
                    ctx.titles.insert(pid, title);
                }
            }
        }
        1 // TRUE — продолжить перечисление
    }
}

pub fn window_titles_by_pid() -> HashMap<u32, String> {
    let mut ctx = EnumCtx {
        titles: HashMap::new(),
    };
    unsafe {
        EnumWindows(Some(enum_windows_cb), &mut ctx as *mut EnumCtx as isize);
    }
    ctx.titles
}

// ─── Автозапуск HKCU\...\Run (без администратора) ───────────────────

const AUTOSTART_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_VALUE: &str = "DashOneServer";
/// Значение автозапуска прежнего проекта — удаляется вместе с новым при
/// выключении автозапуска, чтобы не остался битой entry на удалённый EXE.
const LEGACY_AUTOSTART_VALUE: &str = "DashKotlinServer";

pub fn autostart_set(enabled: bool, minimized: bool) -> bool {
    let hk = match reg_open(HKEY_CURRENT_USER, AUTOSTART_KEY, KEY_SET_VALUE) {
        Some(h) => h,
        None => return false,
    };
    let name_w = wide(AUTOSTART_VALUE);
    let rc = if enabled {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        // Свёрнутый старт (только трей) — по настройке; иначе с окном.
        let tray = if minimized { " --tray" } else { "" };
        let cmd_w = wide(&format!("\"{exe}\"{tray}"));
        unsafe {
            RegSetValueExW(
                hk,
                name_w.as_ptr(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                ((cmd_w.len() - 1) * 2) as u32,
            )
        }
    } else {
        let legacy_w = wide(LEGACY_AUTOSTART_VALUE);
        unsafe {
            let _ = RegDeleteValueW(hk, legacy_w.as_ptr());
        }
        unsafe { RegDeleteValueW(hk, name_w.as_ptr()) }
    };
    unsafe { RegCloseKey(hk) };
    rc == 0 || rc == 2 // ERROR_FILE_NOT_FOUND при удалении отсутствующего — ок
}

/// Включён ли автозапуск (значение DashOneServer есть в HKCU\...\Run).
pub fn autostart_is_set() -> bool {
    reg_query_string(HKEY_CURRENT_USER, AUTOSTART_KEY, AUTOSTART_VALUE).is_some()
}

/// Открыть URL в браузере по умолчанию (ShellExecuteW "open").
/// egui-winit открывает ссылки только с фичей "webbrowser", а eframe у нас
/// подключён с default-features = false, поэтому кликаем сами.
pub fn open_url(url: &str) {
    let url_w = wide(url);
    let op_w = wide("open");
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_w.as_ptr(),
            url_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
    }
}

/// Запустить msiexec /i для скачанного обновления сервера.
pub fn run_msiexec(msi_path: &str) {
    let exe_w = wide("msiexec.exe");
    let op_w = wide("open");
    let params_w = wide(&format!("/i \"{msi_path}\""));
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_w.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
    }
}

// ─── Shared memory (RTSS / MAHM) ────────────────────────────────────

pub struct MappedView {
    pub ptr: *const u8,
    handle: HHandle,
}

impl Drop for MappedView {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.ptr as *const c_void);
            CloseHandle(self.handle);
        }
    }
}

// MappedView используется в одном потоке за раз (чтение телеметрии).
unsafe impl Send for MappedView {}

pub fn open_mapping(name: &str) -> Option<MappedView> {
    let mut name_z = name.as_bytes().to_vec();
    name_z.push(0);
    unsafe {
        let h = OpenFileMappingA(FILE_MAP_READ, 0, name_z.as_ptr());
        if h.is_null() {
            return None;
        }
        let ptr = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        if ptr.is_null() {
            CloseHandle(h);
            return None;
        }
        Some(MappedView {
            ptr: ptr as *const u8,
            handle: h,
        })
    }
}

pub fn read_u32_le(base: *const u8, offset: usize) -> u32 {
    let mut buf = [0u8; 4];
    unsafe {
        std::ptr::copy_nonoverlapping(base.add(offset), buf.as_mut_ptr(), 4);
    }
    u32::from_le_bytes(buf)
}

pub fn read_f32_le(base: *const u8, offset: usize) -> f32 {
    let mut buf = [0u8; 4];
    unsafe {
        std::ptr::copy_nonoverlapping(base.add(offset), buf.as_mut_ptr(), 4);
    }
    f32::from_le_bytes(buf)
}

pub fn read_bytes(base: *const u8, offset: usize, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    unsafe {
        std::ptr::copy_nonoverlapping(base.add(offset), buf.as_mut_ptr(), len);
    }
    buf
}

// ─── Экспорты для processes.rs ──────────────────────────────────────

pub fn process_handles(pid: u32) -> Option<(u64, u64)> {
    // (working_set_bytes, kernel+user 100ns) — для processes.rs
    unsafe {
        let mut h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            0,
            pid,
        );
        if h.is_null() {
            h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        }
        if h.is_null() {
            return Some((0, 0));
        }
        let mut counters = ProcessMemoryCounters::default();
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let ws = if K32GetProcessMemoryInfo(
            h,
            &mut counters,
            counters.cb,
        ) != 0
        {
            counters.working_set_size as u64
        } else {
            0
        };
        let (mut c, mut e, mut k, mut u) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        let total_100ns = if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0 {
            (((k.high as u64) << 32) | k.low as u64)
                + (((u.high as u64) << 32) | u.low as u64)
        } else {
            0
        };
        CloseHandle(h);
        Some((ws, total_100ns))
    }
}

pub fn snapshot_processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as usize == usize::MAX {
            return out;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if Process32FirstW(snap, &mut entry) == 0 {
            CloseHandle(snap);
            return out;
        }
        loop {
            let pid = entry.process_id;
            let name = wide_to_string(&entry.exe_file);
            if pid > 0 && !name.is_empty() {
                out.push((pid, name));
            }
            entry.exe_file = [0u16; 260];
            if Process32NextW(snap, &mut entry) == 0 {
                break;
            }
        }
        CloseHandle(snap);
    }
    out
}
