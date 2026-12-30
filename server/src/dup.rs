// Запасной захват FPS: DXGI Output Duplication (порт из Python-версии).
// Меряет кадры на выходе монитора, поэтому работает для любых API
// (DX/OpenGL/Vulkan) и без прав администратора — в отличие от событий
// Present, которые ловит PresentMon. Запускается отдельным процессом
// (--fps-dup-helper), чтобы падение/зависание COM-вызовов не роняло сервер:
// хелпер раз в секунду печатает в stdout "fps frametime low1 low01".
//
// Индексы vtable и смещения структур сверены с dxgi.h / dxgi1_2.h
// SDK 10.0.26100.0:
//   IDXGIFactory1::EnumAdapters1        = 12
//   IDXGIAdapter::EnumOutputs           = 7
//   IDXGIOutput::GetDesc                = 7   (DXGI_OUTPUT_DESC: WCHAR[32]=64б,
//                                             RECT=16б, BOOL AttachedToDesktop@80)
//   IDXGIOutput1::DuplicateOutput       = 22  (у IDXGIOutput 12 методов, включая
//                                             void ReleaseOwnership)
//   IDXGIOutputDuplication::AcquireNextFrame = 8 (у интерфейса есть void GetDesc@7)
//   IDXGIOutputDuplication::ReleaseFrame    = 14
//   IUnknown::Release                   = 2

use std::collections::VecDeque;
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::ptr::null_mut;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::fps::fps_log;
use crate::win32;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

// ── FFI ────────────────────────────────────────────────────────────────

#[repr(C)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_DXGI_FACTORY1: GUID = GUID {
    data1: 0x7b71_66ec,
    data2: 0x21c7,
    data3: 0x44ae,
    data4: [0xb2, 0x1a, 0xc9, 0xae, 0x32, 0x1a, 0xe3, 0x69],
};

const IID_DXGI_OUTPUT1: GUID = GUID {
    data1: 0x00cd_dea8,
    data2: 0x939b,
    data3: 0x4b83,
    data4: [0xa3, 0x40, 0xa6, 0x85, 0x22, 0x66, 0x66, 0xcc],
};

// DXGI_ERROR_WAIT_TIMEOUT = 0x887A0027, DXGI_ERROR_ACCESS_LOST = 0x887A0026
// (winerror.h). В Python-версии константы были неверны (0x887A0007/06) —
// таймауты AcquireNextFrame считались фатальными ошибкой.
const WAIT_TIMEOUT: i32 = 0x887a_0027u32 as i32;
const ACCESS_LOST: i32 = 0x887a_0026u32 as i32;

const D3D_FEATURE_LEVEL_11_0: u32 = 0xB000;
const D3D11_SDK_VERSION: u32 = 7;

#[link(name = "dxgi")]
extern "system" {
    fn CreateDXGIFactory1(riid: *const GUID, pp_factory: *mut *mut c_void) -> i32;
}

#[link(name = "d3d11")]
extern "system" {
    fn D3D11CreateDevice(
        p_adapter: *const c_void,
        driver_type: u32,
        software: *const c_void,
        flags: u32,
        feature_levels: *const u32,
        feature_levels_count: u32,
        sdk_version: u32,
        pp_device: *mut *mut c_void,
        p_feature_level: *mut u32,
        pp_immediate_context: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceFrequency(lp_frequency: *mut i64) -> i32;
}

/// Указатель на слот vtable COM-объекта.
#[inline]
unsafe fn vtable_slot(ptr: *const c_void, idx: usize) -> *const c_void {
    let vtable = *(ptr as *const *const *const c_void);
    *vtable.add(idx)
}

unsafe fn release(ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    let f: extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(vtable_slot(ptr, 2));
    f(ptr);
}

unsafe fn query_interface(ptr: *mut c_void, iid: *const GUID) -> *mut c_void {
    let f: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_slot(ptr, 0));
    let mut out: *mut c_void = null_mut();
    if f(ptr, iid, &mut out) == 0 && !out.is_null() {
        out
    } else {
        if !out.is_null() {
            release(out);
        }
        null_mut()
    }
}

unsafe fn enum_adapters1(factory: *mut c_void, idx: u32, out: *mut *mut c_void) -> i32 {
    let f: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_slot(factory, 12));
    f(factory, idx, out)
}

unsafe fn enum_outputs(adapter: *mut c_void, idx: u32, out: *mut *mut c_void) -> i32 {
    let f: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_slot(adapter, 7));
    f(adapter, idx, out)
}

unsafe fn output_get_desc(output: *mut c_void, desc: *mut u8) -> i32 {
    let f: extern "system" fn(*mut c_void, *mut u8) -> i32 =
        std::mem::transmute(vtable_slot(output, 7));
    f(output, desc)
}

unsafe fn duplicate_output(out1: *mut c_void, device: *mut c_void, out: *mut *mut c_void) -> i32 {
    let f: extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_slot(out1, 22));
    f(out1, device, out)
}

unsafe fn acquire_next_frame(
    dup: *mut c_void,
    timeout_ms: u32,
    info: *mut u8,
    res: *mut *mut c_void,
) -> i32 {
    let f: extern "system" fn(*mut c_void, u32, *mut u8, *mut *mut c_void) -> i32 =
        std::mem::transmute(vtable_slot(dup, 8));
    f(dup, timeout_ms, info, res)
}

unsafe fn release_frame(dup: *mut c_void) -> i32 {
    let f: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(vtable_slot(dup, 14));
    f(dup)
}

// ── Хелпер: одна попытка измерения ────────────────────────────────────

unsafe fn cleanup(
    dup: *mut c_void,
    out1: *mut c_void,
    context: *mut c_void,
    device: *mut c_void,
    output: *mut c_void,
    adapter: *mut c_void,
    factory: *mut c_void,
) {
    release(dup);
    release(out1);
    release(context);
    release(device);
    release(output);
    release(adapter);
    release(factory);
}

/// Одна попытка DXGI Output Duplication. При DEVICE_REMOVED/смене режима
/// дисплея завершается с ошибкой — run_helper пересоздаёт всё с нуля.
unsafe fn dup_attempt(qpfreq: i64) -> Result<(), String> {
    // 1. Фабрика DXGI.
    let mut factory: *mut c_void = null_mut();
    let hr = CreateDXGIFactory1(&IID_DXGI_FACTORY1, &mut factory);
    if hr != 0 || factory.is_null() {
        return Err(format!("CreateDXGIFactory1 failed: {hr:#x}"));
    }

    // 2. Адаптер с выходом, подключённым к рабочему столу. Устройство и выход
    // обязаны быть на одном адаптере, иначе DuplicateOutput вернёт
    // DXGI_ERROR_INVALID_CALL (гибридная графика iGPU+dGPU).
    let mut adapter: *mut c_void = null_mut();
    let mut output: *mut c_void = null_mut();
    'find: for a_idx in 0..8u32 {
        let mut cand_adapter: *mut c_void = null_mut();
        let hr = enum_adapters1(factory, a_idx, &mut cand_adapter);
        if hr != 0 || cand_adapter.is_null() {
            break;
        }
        for o_idx in 0..8u32 {
            let mut cand_output: *mut c_void = null_mut();
            let hr = enum_outputs(cand_adapter, o_idx, &mut cand_output);
            if hr != 0 || cand_output.is_null() {
                break;
            }
            let mut desc = [0u8; 256];
            if output_get_desc(cand_output, desc.as_mut_ptr()) == 0 {
                // DXGI_OUTPUT_DESC: WCHAR DeviceName[32] (64 байта) + RECT (16)
                // + BOOL AttachedToDesktop@80.
                let attached = i32::from_ne_bytes(desc[80..84].try_into().unwrap());
                if attached != 0 {
                    adapter = cand_adapter;
                    output = cand_output;
                    break 'find;
                }
            }
            release(cand_output);
        }
        release(cand_adapter);
    }
    if output.is_null() {
        release(factory);
        return Err("No attached desktop output found".to_string());
    }

    // 3. D3D11-устройство на этом адаптере. С явным адаптером DriverType
    // обязан быть D3D_DRIVER_TYPE_UNKNOWN (0): с HARDWARE создание
    // возвращает ERROR_INVALID_PARAMETER.
    let fl = [D3D_FEATURE_LEVEL_11_0];
    let mut device: *mut c_void = null_mut();
    let mut context: *mut c_void = null_mut();
    let mut feat: u32 = 0;
    let hr = D3D11CreateDevice(
        adapter,
        0,
        null_mut(),
        0,
        fl.as_ptr(),
        1,
        D3D11_SDK_VERSION,
        &mut device,
        &mut feat,
        &mut context,
    );
    if hr != 0 || device.is_null() {
        release(output);
        release(adapter);
        release(factory);
        return Err(format!("D3D11CreateDevice failed: {hr:#x}"));
    }

    // 4. IDXGIOutput1 → DuplicateOutput (QI безопаснее прямого слота:
    // у виртуальных выводов IDXGIOutput1 может не быть).
    let out1 = query_interface(output, &IID_DXGI_OUTPUT1);
    if out1.is_null() {
        cleanup(null_mut(), null_mut(), context, device, output, adapter, factory);
        return Err("Output does not support IDXGIOutput1".to_string());
    }
    let mut dup: *mut c_void = null_mut();
    let hr = duplicate_output(out1, device, &mut dup);
    if hr != 0 || dup.is_null() {
        cleanup(null_mut(), out1, context, device, output, adapter, factory);
        return Err(format!("DuplicateOutput failed: {hr:#x}"));
    }

    // 5. Цикл измерения: кадры с LastPresentTime (QPC) → FPS/frametime/1% low.
    let mut accum: u64 = 0;
    let mut window_start = Instant::now();
    let mut last_present_qpc: Option<i64> = None;
    let mut intervals: VecDeque<f64> = VecDeque::new();
    let mut info = [0u8; 64];
    let mut dup_failures: u32 = 0;

    loop {
        if dup.is_null() {
            // Пересоздание дублирования после ACCESS_LOST.
            let mut d: *mut c_void = null_mut();
            let hr = duplicate_output(out1, device, &mut d);
            if hr != 0 || d.is_null() {
                dup_failures += 1;
                if dup_failures > 10 {
                    cleanup(null_mut(), out1, context, device, output, adapter, factory);
                    return Err(format!(
                        "DuplicateOutput keeps failing ({hr:#x}), recreating device"
                    ));
                }
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            dup = d;
            dup_failures = 0;
            accum = 0;
            window_start = Instant::now();
            last_present_qpc = None;
        }

        let mut res: *mut c_void = null_mut();
        let hr = acquire_next_frame(dup, 100, info.as_mut_ptr(), &mut res);
        if hr == WAIT_TIMEOUT {
            // Кадров в окне 100 мс не было — просто продолжаем.
        } else if hr == ACCESS_LOST {
            release(dup);
            dup = null_mut();
            continue;
        } else if hr != 0 {
            cleanup(dup, out1, context, device, output, adapter, factory);
            return Err(format!("AcquireNextFrame failed: {hr:#x}"));
        } else {
            // DXGI_OUTDUPL_FRAME_INFO: LastPresentTime (i64)@0,
            // LastMouseUpdateTime (i64)@8, AccumulatedFrames (u32)@16.
            let last_present = i64::from_ne_bytes(info[0..8].try_into().unwrap());
            let count = u32::from_ne_bytes(info[16..20].try_into().unwrap());
            let count = if count == 0 || count > 1000 { 1 } else { count as u64 };
            accum += count;
            if let Some(lp) = last_present_qpc {
                if last_present > lp {
                    let per_frame_ms =
                        (last_present - lp) as f64 * 1000.0 / qpfreq as f64 / count as f64;
                    if per_frame_ms > 0.0 && per_frame_ms < 1000.0 {
                        for _ in 0..count {
                            intervals.push_back(per_frame_ms);
                        }
                        while intervals.len() > 600 {
                            intervals.pop_front();
                        }
                    }
                }
            }
            last_present_qpc = Some(last_present);
            release(res);
            release_frame(dup);
        }

        let elapsed = window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let secs = elapsed.as_secs_f64();
            let fps = if secs > 0.0 { accum as f64 / secs } else { 0.0 };
            if fps > 0.0 {
                let ft = 1000.0 / fps;
                let (l1, l01) = if intervals.is_empty() {
                    (fps, fps)
                } else {
                    let mut srt: Vec<f64> = intervals.iter().copied().collect();
                    srt.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let low = |pct: f64| -> f64 {
                        let idx = ((srt.len() as f64) * pct) as usize;
                        let v = srt[idx.min(srt.len() - 1)];
                        if v > 0.0 {
                            1000.0 / v
                        } else {
                            0.0
                        }
                    };
                    (low(0.99), low(0.999))
                };
                emit(fps, ft, l1, l01);
            } else {
                emit(0.0, 0.0, 0.0, 0.0);
            }
            accum = 0;
            window_start = Instant::now();
        }
    }
}

fn emit(fps: f64, ft: f64, l1: f64, l01: f64) {
    println!("{:.1} {:.1} {:.1} {:.1}", fps, ft, l1, l01);
    let _ = std::io::stdout().flush();
}

/// Режим хелпера (--fps-dup-helper): вечный ретрай, процесс жив до kill
/// от родителя. Ошибки — в stderr (родитель пишет их в fps.log).
pub fn run_helper() -> i32 {
    unsafe {
        // COINIT_MULTITHREADED
        CoInitializeEx(null_mut(), 2);
    }
    let mut qpfreq: i64 = 0;
    unsafe {
        QueryPerformanceFrequency(&mut qpfreq);
    }
    if qpfreq <= 0 {
        qpfreq = 10_000_000;
    }
    loop {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            dup_attempt(qpfreq)
        }));
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                eprintln!("dup: {e}");
                let _ = std::io::stderr().flush();
            }
            Err(_) => {
                eprintln!("dup: attempt panicked");
                let _ = std::io::stderr().flush();
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

// ── Родительская сторона: сопровождение хелпера ───────────────────────

#[derive(Default)]
struct DupState {
    fps: f64,
    ft: f64,
    l1: f64,
    l01: f64,
    last_seen: Option<Instant>,
    /// Хелпер напечатал хотя бы одну строку с fps > 0.
    frames: bool,
    /// Последняя строка stderr со словом "failed" (быстрая диагностика).
    last_err: Option<String>,
}

pub struct DupTracker {
    child: Option<Child>,
    started_at: Option<Instant>,
    cooldown_until: Instant,
    state: Arc<Mutex<DupState>>,
    status: String,
    status_arg: String,
    last_logged: String,
    lang: String,
}

impl DupTracker {
    pub fn new(lang: String) -> Self {
        DupTracker {
            child: None,
            started_at: None,
            cooldown_until: Instant::now(),
            state: Arc::new(Mutex::new(DupState::default())),
            status: String::new(),
            status_arg: String::new(),
            last_logged: String::new(),
            lang,
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn set_status(&mut self, status: &str, arg: &str) {
        self.status = status.to_string();
        self.status_arg = arg.to_string();
    }

    /// Раз в тик телеметрии: следим за живым хелпером, перезапускаем при
    /// зависании (>10 с без строк) или быстрой смерти (кулдаун 10 с).
    pub fn ensure(&mut self) {
        if let Some(mut child) = self.child.take() {
            let alive = !matches!(child.try_wait(), Ok(Some(_)));
            if alive {
                let started_ok = self
                    .started_at
                    .map(|t| t.elapsed() <= Duration::from_secs(10))
                    .unwrap_or(false);
                let seen_ok = self
                    .state
                    .lock()
                    .unwrap()
                    .last_seen
                    .map(|t| t.elapsed() <= Duration::from_secs(10))
                    .unwrap_or(false);
                if started_ok || seen_ok {
                    self.child = Some(child);
                    self.log_status();
                    return;
                }
                // COM-сессия зависла (например, после DEVICE_REMOVED) —
                // убиваем процесс целиком, свежий стартует с чистым состоянием.
                fps_log("dup helper silent >10s, restarting process");
                self.set_status("failed", "silent restart");
                let _ = child.kill();
                let _ = child.wait();
            } else {
                let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
                fps_log(&format!("dup helper exited code={code}"));
                if self.status != "failed" {
                    self.set_status("failed", &format!("code {code}"));
                }
                if self
                    .started_at
                    .map(|t| t.elapsed() < Duration::from_secs(2))
                    .unwrap_or(false)
                {
                    self.cooldown_until = Instant::now() + Duration::from_secs(10);
                }
            }
        }
        if Instant::now() < self.cooldown_until {
            self.log_status();
            return;
        }
        self.spawn();
        self.log_status();
    }

    fn spawn(&mut self) {
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                self.set_status("failed", &format!("spawn: {e}"));
                fps_log(&format!("dup helper spawn failed: {e}"));
                return;
            }
        };
        let mut cmd = Command::new(exe);
        cmd.arg("--fps-dup-helper")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.set_status("failed", &format!("spawn: {e}"));
                fps_log(&format!("dup helper spawn failed: {e}"));
                return;
            }
        };
        {
            let mut st = self.state.lock().unwrap();
            *st = DupState::default();
        }
        self.started_at = Some(Instant::now());
        self.set_status("started", "");
        fps_log("dup helper spawned");

        // stdout: строки "fps frametime low1 low01" раз в секунду.
        if let Some(stdout) = child.stdout.take() {
            let state = Arc::clone(&self.state);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            if parts.len() != 4 {
                                continue;
                            }
                            let mut nums = [0f64; 4];
                            let mut ok = true;
                            for (i, p) in parts.iter().enumerate() {
                                match p.parse::<f64>() {
                                    Ok(v) => nums[i] = v,
                                    Err(_) => {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                            if !ok {
                                continue;
                            }
                            let mut st = state.lock().unwrap();
                            st.fps = nums[0];
                            st.ft = nums[1];
                            st.l1 = nums[2];
                            st.l01 = nums[3];
                            st.last_seen = Some(Instant::now());
                            if nums[0] > 0.0 {
                                st.frames = true;
                            }
                        }
                    }
                }
            });
        }
        // stderr: диагностика (дедуплим повторяющиеся строки, чтобы не заспамить лог).
        if let Some(stderr) = child.stderr.take() {
            let state = Arc::clone(&self.state);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                let mut last = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let trimmed = line.trim().to_string();
                            if trimmed.is_empty() || trimmed == last {
                                continue;
                            }
                            fps_log(&format!("dup helper stderr: {trimmed}"));
                            if trimmed.contains("failed") {
                                state.lock().unwrap().last_err = Some(trimmed.clone());
                            }
                            last = trimmed;
                        }
                    }
                }
            });
        }
        self.child = Some(child);
    }

    /// (fps, frametime_ms, 1% low, 0.1% low), если хелпер жив и недавно отчитался.
    pub fn stats(&self) -> Option<(f64, f64, Option<f64>, Option<f64>)> {
        let st = self.state.lock().unwrap();
        let seen = st.last_seen?;
        if seen.elapsed() > Duration::from_secs(3) {
            return None;
        }
        if st.fps <= 0.0 {
            return None;
        }
        Some((
            win32::round1(st.fps),
            win32::round1(st.ft),
            if st.l1 > 0.0 {
                Some(win32::round1(st.l1))
            } else {
                None
            },
            if st.l01 > 0.0 {
                Some(win32::round1(st.l01))
            } else {
                None
            },
        ))
    }

    fn log_status(&mut self) {
        let (frames, last_err) = {
            let st = self.state.lock().unwrap();
            (st.frames, st.last_err.clone())
        };
        let (status, arg) = if frames {
            ("frames", "")
        } else if self.status == "failed" {
            ("failed", self.status_arg.as_str())
        } else if last_err.is_some() {
            ("failed", last_err.as_deref().unwrap_or(""))
        } else {
            (self.status.as_str(), "")
        };
        if status.is_empty() {
            return;
        }
        let key = format!("{status}|{arg}");
        if key == self.last_logged {
            return;
        }
        let ru = self.lang == "ru";
        let msg = match status {
            "started" => {
                if ru {
                    "Запасной захват FPS запущен (DXGI)".to_string()
                } else {
                    "Fallback FPS capture started (DXGI)".to_string()
                }
            }
            "frames" => {
                if ru {
                    "Запасной захват FPS: кадры поступают".to_string()
                } else {
                    "Fallback FPS capture: frames are arriving".to_string()
                }
            }
            "failed" => {
                if ru {
                    format!("Запасной захват FPS завершился: {arg}")
                } else {
                    format!("Fallback FPS capture exited: {arg}")
                }
            }
            _ => return,
        };
        win32::log_line(&msg);
        self.last_logged = key;
    }
}