// Игровая телеметрия: RTSS shared memory, MSI Afterburner (MAHM),
// PresentMon subprocess (lib\PresentMon.exe), DXGI Output Duplication
// (запасной захват, dup.rs) и фокусное окно.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::config;
use crate::dup::DupTracker;
use crate::win32;

const PM_EXCLUDE: &[&str] = &[
    "dwm.exe", "explorer.exe", "csrss.exe", "winlogon.exe", "fontdrvhost.exe",
    "dashoneserver.exe", "presentmon.exe", "sihost.exe",
    "ctfmon.exe", "conhost.exe", "searchhost.exe", "startmenuexperiencehost.exe",
    "textinputhost.exe", "widgets.exe", "widgetservice.exe", "chrome.exe", "msedge.exe",
    "firefox.exe", "windowsterminal.exe", "code.exe", "spotify.exe", "discord.exe",
];

fn excluded(name_lower: &str) -> bool {
    PM_EXCLUDE.contains(&name_lower)
}

pub(crate) fn fps_log(msg: &str) {
    let path = config::config_dir().join("fps.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    let line = format!("[{}] {}\n", win32::local_time_hms(), msg);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn stem(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(i) if i > 0 => file_name[..i].to_string(),
        _ => file_name.to_string(),
    }
}

struct PmInner {
    header: Option<HashMap<String, usize>>,
    by_process: HashMap<String, VecDeque<f64>>,
    status: String,
    status_arg: String,
}

impl PmInner {
    fn parse_line(&mut self, raw_line: &str) {
        let line = raw_line.trim();
        if line.is_empty() {
            return;
        }
        let parts: Vec<&str> = line.split(',').collect();
        if self.header.is_none() {
            let low: Vec<String> = parts.iter().map(|p| p.trim().to_lowercase()).collect();
            if low.iter().any(|p| p == "msbetweenpresents")
                && (low.iter().any(|p| p == "application") || low.iter().any(|p| p == "processname"))
            {
                let mut m = HashMap::new();
                for (i, name) in low.iter().enumerate() {
                    m.insert(name.clone(), i);
                }
                self.header = Some(m);
                return;
            }
            if parts[0].trim().to_lowercase().ends_with(".exe") {
                let mut m = HashMap::new();
                m.insert("application".to_string(), 0usize);
                m.insert("msbetweenpresents".to_string(), 11usize);
                self.header = Some(m);
            } else {
                return;
            }
        }
        let header = self.header.as_ref().unwrap();
        let idx_app = header
            .get("application")
            .or_else(|| header.get("processname"))
            .copied()
            .unwrap_or(0);
        let idx_between = match header.get("msbetweenpresents") {
            Some(v) => *v,
            None => return,
        };
        if parts.len() <= idx_app.max(idx_between) {
            return;
        }
        let app_name = parts[idx_app].trim().to_lowercase();
        if !app_name.ends_with(".exe") {
            return;
        }
        let raw = parts[idx_between].trim();
        if raw.is_empty() || raw == "NA" {
            return;
        }
        let val: f64 = match raw.parse() {
            Ok(v) => v,
            Err(_) => return,
        };
        if !(0.0 < val && val < 1000.0) {
            return;
        }
        let samples = self.by_process.entry(app_name.clone()).or_default();
        samples.push_back(val);
        while samples.len() > 240 {
            samples.pop_front();
        }
        let count = samples.len();
        if self.by_process.len() > 64 {
            self.by_process.retain(|_, v| v.len() >= 10);
        }
        if count == 10 && !excluded(&app_name) && self.status != "samples" {
            self.status = "samples".to_string();
            self.status_arg = app_name.clone();
            fps_log(&format!("PM first frames from {app_name}"));
        }
    }
}

pub struct FpsTracker {
    inner: Arc<Mutex<PmInner>>,
    child: Option<Child>,
    started_at: Option<Instant>,
    cooldown_until: Instant,
    stderr_tail: Arc<Mutex<Vec<String>>>,
    dup: DupTracker,
    fps_history: VecDeque<f64>,
    frametime_history: VecDeque<f64>,
    lang: String,
    last_pm_status_logged: String,
}

impl FpsTracker {
    pub fn new(lang: String) -> Self {
        FpsTracker {
            inner: Arc::new(Mutex::new(PmInner {
                header: None,
                by_process: HashMap::new(),
                status: String::new(),
                status_arg: String::new(),
            })),
            child: None,
            started_at: None,
            cooldown_until: Instant::now(),
            stderr_tail: Arc::new(Mutex::new(Vec::new())),
            dup: DupTracker::new(lang.clone()),
            fps_history: VecDeque::new(),
            frametime_history: VecDeque::new(),
            lang,
            last_pm_status_logged: String::new(),
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.dup.stop();
        let mut inner = self.inner.lock().unwrap();
        inner.header = None;
        inner.by_process.clear();
    }

    fn pm_exe_path() -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(p) = std::env::var("DASHONE_PRESENTMON") {
            if !p.is_empty() {
                candidates.push(PathBuf::from(p));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("lib").join("PresentMon.exe"));
                candidates.push(dir.join("PresentMon.exe"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("lib").join("PresentMon.exe"));
            candidates.push(cwd.join("server").join("lib").join("PresentMon.exe"));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    fn pm_start(&mut self) -> bool {
        let exe = match Self::pm_exe_path() {
            Some(p) => p,
            None => {
                self.inner.lock().unwrap().status = "missing".to_string();
                return false;
            }
        };
        self.stop_child_only();
        self.stderr_tail.lock().unwrap().clear();
        let mut cmd = Command::new(exe);
        cmd.arg("--session_name")
            .arg("DashOnePM")
            .arg("--stop_existing_session")
            .arg("--output_stdout")
            .arg("--no_console_stats")
            .arg("--exclude_dropped")
            .arg("--no_track_display")
            .arg("--no_track_input")
            .arg("--no_track_gpu")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                self.inner.lock().unwrap().status = "failed".to_string();
                fps_log("PM spawn failed");
                return false;
            }
        };
        {
            let mut inner = self.inner.lock().unwrap();
            inner.header = None;
            inner.by_process.clear();
            inner.status = "started".to_string();
            inner.status_arg.clear();
        }
        self.started_at = Some(Instant::now());
        // Поток непрерывно читает CSV, иначе буфер пайпа забьётся.
        if let Some(stdout) = child.stdout.take() {
            let inner = Arc::clone(&self.inner);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut buf: Vec<u8> = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buf);
                            let mut guard = inner.lock().unwrap();
                            guard.parse_line(&line);
                        }
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let tail = Arc::clone(&self.stderr_tail);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut buf: Vec<u8> = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buf).trim().to_string();
                            if !line.is_empty() {
                                let mut t = tail.lock().unwrap();
                                t.push(line.clone());
                                while t.len() > 8 {
                                    t.remove(0);
                                }
                                drop(t);
                                fps_log(&format!("PM stderr: {line}"));
                            }
                        }
                    }
                }
            });
        }
        self.child = Some(child);
        fps_log("PM started (stdout mode)");
        true
    }

    fn stop_child_only(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn pm_pump(&mut self) {
        let exited = match self.child.as_mut() {
            None => false,
            Some(child) => matches!(child.try_wait(), Ok(Some(_))),
        };
        if exited {
            self.child = None;
            let mut inner = self.inner.lock().unwrap();
            inner.status = "failed".to_string();
            inner.status_arg = "exit".to_string();
            if let Some(started) = self.started_at {
                if started.elapsed() < Duration::from_secs(2) {
                    self.cooldown_until = Instant::now() + Duration::from_secs(10);
                }
            }
            fps_log("PM exited");
            return;
        }
        let (status, started_at) = {
            let inner = self.inner.lock().unwrap();
            (inner.status.clone(), self.started_at)
        };
        if status == "started" {
            if let Some(started) = started_at {
                if started.elapsed() > Duration::from_secs(15) {
                    let inner = self.inner.lock().unwrap();
                    let has_candidate = inner
                        .by_process
                        .iter()
                        .any(|(k, v)| v.len() >= 10 && !excluded(k));
                    if !has_candidate {
                        drop(inner);
                        let mut inner = self.inner.lock().unwrap();
                        inner.status = "nosamples".to_string();
                        fps_log("PM nosamples: no candidate process with >=10 frames");
                    }
                }
            }
        }
    }

    fn pm_ensure(&mut self) {
        if self.child.is_some() {
            self.pm_pump();
            self.log_pm_status();
            return;
        }
        if Instant::now() < self.cooldown_until {
            return;
        }
        if self.pm_start() {
            self.pm_pump();
        }
        self.log_pm_status();
    }

    fn log_pm_status(&mut self) {
        let (status, arg) = {
            let inner = self.inner.lock().unwrap();
            (inner.status.clone(), inner.status_arg.clone())
        };
        if status.is_empty() || status == self.last_pm_status_logged {
            return;
        }
        let ru = self.lang == "ru";
        let msg = match status.as_str() {
            "started" => {
                if ru { "Встроенный захват FPS запущен (PresentMon)".into() } else { "Built-in FPS capture started (PresentMon)".into() }
            }
            "missing" => {
                if ru { "PresentMon.exe не найден в пакете сервера".into() } else { "PresentMon.exe not found in the server bundle".into() }
            }
            "failed" => format!("{} (код {})", if ru { "Встроенный захват FPS завершился" } else { "Built-in FPS capture exited" }, arg),
            "samples" => format!("{}: {}", if ru { "Захват FPS: получены кадры от" } else { "FPS capture receiving frames from" }, arg),
            "nosamples" => {
                if ru { "PresentMon запущен, но кадры не поступают".into() } else { "PresentMon started but no frames are arriving".into() }
            }
            _ => return,
        };
        win32::log_line(&msg);
        self.last_pm_status_logged = status;
    }

    fn pm_stats_for(&self, proc_lower: &str) -> Option<(f64, f64, Option<f64>, Option<f64>)> {
        let inner = self.inner.lock().unwrap();
        let samples: Vec<f64> = inner
            .by_process
            .get(proc_lower)
            .map(|v| v.iter().copied().collect())
            .unwrap_or_default();
        drop(inner);
        if samples.len() < 10 {
            return None;
        }
        let recent = &samples[samples.len().saturating_sub(60)..];
        let avg = recent.iter().sum::<f64>() / recent.len() as f64;
        if avg <= 0.0 {
            return None;
        }
        let mut srt = samples.clone();
        srt.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let low = |pct: f64| -> Option<f64> {
            let idx = ((srt.len() as f64) * pct) as usize;
            let v = srt[idx.min(srt.len() - 1)];
            if v > 0.0 {
                Some(win32::round1(1000.0 / v))
            } else {
                None
            }
        };
        Some((
            win32::round1(1000.0 / avg),
            win32::round1(avg),
            low(0.99),
            low(0.999),
        ))
    }

    fn pm_best_candidate(&self) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        inner
            .by_process
            .iter()
            .filter(|(k, _)| !excluded(k))
            .max_by_key(|(_, v)| v.len())
            .map(|(k, _)| k.clone())
    }

    fn pm_has_any(&self) -> bool {
        !self.inner.lock().unwrap().by_process.is_empty()
    }
}

fn round_opt(v: Option<f64>) -> Option<f64> {
    v.map(win32::round1)
}

pub fn read_game_telemetry(tracker: &mut FpsTracker) -> serde_json::Value {
    let mut fps_val: Option<f64> = None;
    let mut frametime_val: Option<f64> = None;
    let mut fps_1_low: Option<f64> = None;
    let mut fps_01_low: Option<f64> = None;
    let mut game_name = String::new();
    let mut proc_name = String::new();
    let mut is_active = false;

    // 1. RTSS Shared Memory (RTSSSharedMemoryV2)
    if let Some(map) = win32::open_mapping("RTSSSharedMemoryV2") {
        let entry_size = win32::read_u32_le(map.ptr, 8) as usize;
        let arr_offset = win32::read_u32_le(map.ptr, 12) as usize;
        let arr_size = win32::read_u32_le(map.ptr, 16) as usize;
        if entry_size >= 1024 && arr_size <= 256 {
            for i in 0..arr_size {
                let entry_off = arr_offset + i * entry_size;
                let pid = win32::read_u32_le(map.ptr, entry_off);
                if pid == 0 {
                    continue;
                }
                let name_raw = win32::read_bytes(map.ptr, entry_off + 4, 260);
                let name_end = name_raw.iter().position(|&b| b == 0).unwrap_or(name_raw.len());
                let app_name = String::from_utf8_lossy(&name_raw[..name_end]).to_string();
                let lower = app_name.to_lowercase();
                if app_name.is_empty() || lower == "dwm.exe" || lower == "explorer.exe" {
                    continue;
                }
                proc_name = app_name.clone();
                game_name = stem(&app_name);
                let dw_frame_time = win32::read_u32_le(map.ptr, entry_off + 280);
                let dw_stat_fps = win32::read_u32_le(map.ptr, entry_off + 284);
                if dw_stat_fps > 0 || dw_frame_time > 0 {
                    fps_val = Some(if dw_stat_fps < 10000 {
                        dw_stat_fps as f64
                    } else {
                        dw_stat_fps as f64 / 1000.0
                    });
                    frametime_val = Some(if dw_frame_time > 0 {
                        dw_frame_time as f64 / 1000.0
                    } else if let Some(f) = fps_val {
                        if f > 0.0 { 1000.0 / f } else { continue }
                    } else {
                        continue
                    });
                    is_active = true;

                    let buf_count = win32::read_u32_le(map.ptr, entry_off + 4400) as usize;
                    if buf_count > 10 {
                        let sample_count = buf_count.min(1024);
                        let mut ft_samples: Vec<f64> = Vec::new();
                        for j in 0..sample_count {
                            let x = win32::read_u32_le(map.ptr, entry_off + 288 + j * 4);
                            if x > 0 {
                                ft_samples.push(x as f64 / 1000.0);
                            }
                        }
                        if ft_samples.len() >= 10 {
                            ft_samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
                            let idx99 = ((ft_samples.len() as f64) * 0.99) as usize;
                            let idx999 = ((ft_samples.len() as f64) * 0.999) as usize;
                            let t99 = ft_samples[idx99.min(ft_samples.len() - 1)];
                            let t999 = ft_samples[idx999.min(ft_samples.len() - 1)];
                            if t99 > 0.0 {
                                fps_1_low = Some(win32::round1(1000.0 / t99));
                            }
                            if t999 > 0.0 {
                                fps_01_low = Some(win32::round1(1000.0 / t999));
                            }
                        }
                    }
                    break;
                }
            }
        }
    }

    // 2. MSI Afterburner (MAHM), если RTSS FPS не дал
    if fps_val.is_none() {
        if let Some(map) = win32::open_mapping("MAHMSharedMemory") {
            let h_size = win32::read_u32_le(map.ptr, 8) as usize;
            let num_entries = win32::read_u32_le(map.ptr, 12) as usize;
            let entry_size = win32::read_u32_le(map.ptr, 16) as usize;
            if entry_size >= 1304 && num_entries <= 512 {
                for i in 0..num_entries {
                    let off = h_size + i * entry_size;
                    let name_raw = win32::read_bytes(map.ptr, off, 260);
                    let name_end = name_raw.iter().position(|&b| b == 0).unwrap_or(name_raw.len());
                    let name: String = name_raw[..name_end]
                        .iter()
                        .map(|&b| b as char)
                        .collect::<String>()
                        .trim()
                        .to_string();
                    let val = win32::read_f32_le(map.ptr, off + 1300) as f64;
                    if val.is_nan() || val <= 0.0 {
                        continue;
                    }
                    let n = name.to_lowercase();
                    if n.contains("framerate 1% low") || n.contains("1% low") {
                        fps_1_low = Some(win32::round1(val));
                    } else if n.contains("framerate 0.1% low") || n.contains("0.1% low") {
                        fps_01_low = Some(win32::round1(val));
                    } else if n.contains("frametime") {
                        frametime_val = Some(win32::round1(val));
                    } else if n.contains("framerate") || n == "fps" {
                        fps_val = Some(win32::round1(val));
                        is_active = true;
                    }
                }
            }
        }
    }

    // 3. Фокусное окно
    let (fg_title, fg_proc) = win32::foreground_window_info();
    let fg_lower = fg_proc.to_lowercase();
    if !fg_proc.is_empty()
        && !matches!(
            fg_lower.as_str(),
            "explorer.exe" | "dashoneserver.exe" | "cmd.exe"
                | "powershell.exe" | "taskmgr.exe"
        )
    {
        if proc_name.is_empty() {
            proc_name = fg_proc.clone();
        }
        if game_name.is_empty() {
            game_name = if !fg_title.is_empty() {
                fg_title.clone()
            } else {
                stem(&fg_proc)
            };
        }
    }

    // 4. PresentMon, если RTSS/Afterburner не дали FPS
    if fps_val.is_none() {
        tracker.pm_ensure();
        let mut pm = if !proc_name.is_empty() {
            tracker.pm_stats_for(&proc_name.to_lowercase())
        } else {
            None
        };
        let mut has_candidate = false;
        if pm.is_none() && tracker.pm_has_any() {
            if let Some(best) = tracker.pm_best_candidate() {
                has_candidate = true;
                pm = tracker.pm_stats_for(&best);
                proc_name = best.clone();
                if fg_lower == best && !fg_title.is_empty() {
                    game_name = fg_title.clone();
                } else {
                    game_name = stem(&best);
                }
            }
        }
        if let Some((fps, ft, l1, l01)) = pm {
            fps_val = Some(fps);
            frametime_val = Some(ft);
            fps_1_low = l1;
            fps_01_low = l01;
            is_active = true;
        }

        // 4b. Запасной захват DXGI Output Duplication: работает без прав
        // администратора и для любых API (Vulkan/OpenGL), где PresentMon
        // не видит кадров. Запускается, если процесс в фокусе не входит в
        // список исключений (dwm, браузеры и т.п.) или у PM есть кандидаты.
        if fps_val.is_none() {
            let proc_ok = !proc_name.is_empty() && !excluded(&proc_name.to_lowercase());
            if proc_ok || has_candidate {
                tracker.dup.ensure();
                let mut dstats = tracker.dup.stats();
                if dstats.is_some() && proc_name.is_empty() {
                    // Фокус у не-игрового окна и процесс не определился —
                    // кадр дисплея честный, но без имени не показываем.
                    dstats = None;
                }
                if let Some((fps, ft, l1, l01)) = dstats {
                    fps_val = Some(fps);
                    frametime_val = Some(ft);
                    fps_1_low = l1;
                    fps_01_low = l01;
                    is_active = true;
                }
            }
        }
    }

    // 5. История FPS/frametime (60 точек)
    if let Some(fps) = fps_val.filter(|f| *f > 0.0) {
        is_active = true;
        if frametime_val.is_none() && fps > 0.0 {
            frametime_val = Some(win32::round1(1000.0 / fps));
        }
        tracker.fps_history.push_back(win32::round1(fps));
        while tracker.fps_history.len() > 60 {
            tracker.fps_history.pop_front();
        }
        if let Some(ft) = frametime_val {
            tracker.frametime_history.push_back(win32::round1(ft));
            while tracker.frametime_history.len() > 60 {
                tracker.frametime_history.pop_front();
            }
        }
        if fps_1_low.is_none() && tracker.frametime_history.len() >= 5 {
            let mut srt: Vec<f64> = tracker.frametime_history.iter().copied().collect();
            srt.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let idx = ((srt.len() as f64) * 0.95) as usize;
            let v = srt[idx.min(srt.len() - 1)];
            if v > 0.0 {
                fps_1_low = Some(win32::round1(1000.0 / v));
            }
        }
        if fps_01_low.is_none() && tracker.frametime_history.len() >= 5 {
            let mut srt: Vec<f64> = tracker.frametime_history.iter().copied().collect();
            srt.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let v = *srt.last().unwrap();
            if v > 0.0 {
                fps_01_low = Some(win32::round1(1000.0 / v));
            }
        }
    }

    serde_json::json!({
        "active": is_active,
        "name": game_name,
        "process": proc_name,
        "fps": round_opt(fps_val),
        "frametimeMs": round_opt(frametime_val),
        "fps1PercentLow": round_opt(fps_1_low),
        "fps01PercentLow": round_opt(fps_01_low),
        "frametimeHistory": tracker.frametime_history.iter().copied().collect::<Vec<_>>(),
        "fpsHistory": tracker.fps_history.iter().copied().collect::<Vec<_>>(),
    })
}

// Глушим неиспользуемый импорт Read в сборках без Reader-потоков.
#[allow(dead_code)]
fn _unused(_: &dyn Read) {}
