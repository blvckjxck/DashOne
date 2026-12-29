// Спавн LhmHelper.exe (крошечный .NET-процесс с LibreHardwareMonitorLib.dll)
// и чтение его JSON-строк. Логика маппинга сенсоров — в sensors.rs;
// здесь только транспорт, как DXGI-хелпер в Python-версии.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::win32;

#[derive(Debug, Clone)]
pub struct Sensor {
    pub hw: String,
    pub hw_type: String,
    pub name: String,
    pub sensor_type: String,
    pub value: Option<f64>,
}

pub struct Snapshot {
    pub sensors: Vec<Sensor>,
    pub at: Instant,
}

pub struct LhmState {
    latest: Arc<Mutex<Option<Arc<Snapshot>>>>,
    pid: Arc<AtomicU32>,
    shutdown: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
}

fn helper_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("DASHONE_LHM_HELPER") {
        if !p.is_empty() {
            v.push(PathBuf::from(p));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("LhmHelper.exe"));
            v.push(dir.join("lib").join("LhmHelper.exe"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        v.push(cwd.join("LhmHelper.exe"));
        v.push(cwd.join("server").join("dist").join("LhmHelper.exe"));
        v.push(cwd.join("dist").join("LhmHelper.exe"));
    }
    v
}

pub fn find_helper() -> Option<PathBuf> {
    helper_candidates().into_iter().find(|p| p.is_file())
}

pub fn parse_line(line: &str) -> Option<Vec<Sensor>> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let arr = value.get("sensors")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let get_str = |k: &str| item.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let val = item.get("value").and_then(|v| v.as_f64());
        out.push(Sensor {
            hw: get_str("hw"),
            hw_type: get_str("hwType"),
            name: get_str("name"),
            sensor_type: get_str("type"),
            value: val,
        });
    }
    Some(out)
}

impl LhmState {
    pub fn new(enabled: bool) -> Arc<Self> {
        let state = Arc::new(LhmState {
            latest: Arc::new(Mutex::new(None)),
            pid: Arc::new(AtomicU32::new(0)),
            shutdown: Arc::new(AtomicBool::new(false)),
            alive: Arc::new(AtomicBool::new(false)),
        });
        if enabled {
            let st = Arc::clone(&state);
            std::thread::spawn(move || st.reader_loop());
        }
        state
    }

    /// Свежий снимок (не старше 5 с) или None, если хелпер мёртв/не запущен.
    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        let guard = self.latest.lock().unwrap();
        match guard.as_ref() {
            Some(s) if s.at.elapsed() < std::time::Duration::from_secs(5) => Some(Arc::clone(s)),
            _ => None,
        }
    }

    /// Как snapshot(), но если хелпер жив и снимка ещё нет (старт процесса),
    /// подождать до 2,5 с первую строку — Python-версия в этот момент просто
    /// блокировалась на синхронном опросе LHM.
    pub fn snapshot_wait(&self) -> Option<Arc<Snapshot>> {
        if let Some(s) = self.snapshot() {
            return Some(s);
        }
        if !self.alive.load(Ordering::SeqCst) {
            return None;
        }
        let deadline = Instant::now() + std::time::Duration::from_millis(2500);
        while Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if let Some(s) = self.snapshot() {
                return Some(s);
            }
            if !self.alive.load(Ordering::SeqCst) {
                return None;
            }
        }
        None
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 4 {
            win32::kill_pid(pid);
        }
    }

    fn reader_loop(&self) {
        let helper = match find_helper() {
            Some(p) => p,
            None => {
                win32::log_line(
                    "LhmHelper.exe не найден рядом с сервером — температуры CPU/GPU будут пустыми (см. server\\build.ps1)",
                );
                return;
            }
        };
        let mut warned_missing = false;
        while !self.shutdown.load(Ordering::SeqCst) {
            if !helper.is_file() {
                if !warned_missing {
                    warned_missing = true;
                    win32::log_line("LhmHelper.exe исчез — температуры недоступны");
                }
                std::thread::sleep(std::time::Duration::from_secs(5));
                continue;
            }
            let mut cmd = Command::new(&helper);
            cmd.stdout(Stdio::piped()).stderr(Stdio::inherit());
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    win32::log_line(&format!("Не удалось запустить LhmHelper: {e}"));
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                }
            };
            self.pid.store(child.id(), Ordering::SeqCst);
            self.alive.store(true, Ordering::SeqCst);
            let stdout = child.stdout.take().expect("piped stdout");
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                if self.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let line = match line {
                    Ok(l) => l,
                    Err(_) => break,
                };
                if line.is_empty() {
                    continue;
                }
                if let Some(sensors) = parse_line(&line) {
                    let snap = Arc::new(Snapshot {
                        sensors,
                        at: Instant::now(),
                    });
                    *self.latest.lock().unwrap() = Some(snap);
                }
            }
            self.alive.store(false, Ordering::SeqCst);
            let _ = child.kill();
            if !self.shutdown.load(Ordering::SeqCst) {
                win32::log_line("LhmHelper завершился, перезапуск через 2 с");
                for _ in 0..20 {
                    if self.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    }
}
