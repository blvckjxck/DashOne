// Команды, питание, процессы: порты execute_command / power_action /
// get_processes_list / kill_process_by_pid из Python-версии.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::strings::{fmt, strings};
use crate::win32;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn decode_bytes(data: &[u8]) -> String {
    if data.is_empty() {
        return String::new();
    }
    if let Ok(s) = std::str::from_utf8(data) {
        return s.to_string();
    }
    // Русская Windows-консоль: OEM-страница CP866 — порядок как в Python.
    encoding_rs::IBM866.decode(data).0.into_owned()
}

struct Capture {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    code: i32,
    timed_out: bool,
    spawn_error: Option<String>,
}

fn run_capture(program: &str, args: &[&str], timeout_secs: u64) -> Capture {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Capture {
                stdout: Vec::new(),
                stderr: Vec::new(),
                code: -1,
                timed_out: false,
                spawn_error: Some(e.to_string()),
            }
        }
    };
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut timed_out = false;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    match child.wait() {
                        Ok(status) => break status.code().unwrap_or(-1),
                        Err(_) => break -1,
                    }
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break -1,
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Capture {
        stdout,
        stderr,
        code,
        timed_out,
        spawn_error: None,
    }
}

pub fn execute_command(shell: &str, command: &str, timeout_secs: u64, lang: &str) -> serde_json::Value {
    let s = strings(lang);
    let (program, args): (&str, Vec<&str>) = if shell.eq_ignore_ascii_case("powershell") {
        (
            "powershell",
            vec!["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command],
        )
    } else {
        ("cmd", vec!["/c", command])
    };
    let cap = run_capture(program, &args, timeout_secs);
    if let Some(err) = cap.spawn_error {
        return serde_json::json!({"output": "", "error": err, "exitCode": -1});
    }
    if cap.timed_out {
        return serde_json::json!({
            "output": "",
            "error": fmt(s.exec_timeout, &[("timeout", &timeout_secs.to_string())]),
            "exitCode": -1,
        });
    }
    serde_json::json!({
        "output": decode_bytes(&cap.stdout),
        "error": decode_bytes(&cap.stderr),
        "exitCode": cap.code,
    })
}

pub fn power_action(action: &str, lang: &str) -> serde_json::Value {
    let s = strings(lang);
    let action = action.trim().to_lowercase();
    let run = |program: &str, args: &[&str]| {
        let mut cmd = Command::new(program);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        match cmd.status() {
            Ok(_) => true,
            Err(e) => {
                win32::log_line(&format!("power: ошибка запуска {program}: {e}"));
                false
            }
        }
    };
    let ok = |message: &str| serde_json::json!({"action": action, "success": true, "message": message});
    match action.as_str() {
        "shutdown" => {
            run("shutdown", &["/s", "/t", "5", "/c", s.shutdown_comment]);
            ok(s.power_shutdown_msg)
        }
        "restart" => {
            run("shutdown", &["/r", "/t", "5", "/c", s.restart_comment]);
            ok(s.power_restart_msg)
        }
        "lock" => {
            win32::lock_workstation();
            ok(s.power_lock_msg)
        }
        "cancel_shutdown" => {
            run("shutdown", &["/a"]);
            ok(s.power_cancelled_msg)
        }
        _ => serde_json::json!({
            "action": action,
            "success": false,
            "message": fmt(s.power_unknown, &[("action", &action)]),
        }),
    }
}

// ─── Processes ───────────────────────────────────────────────────────

fn proc_cpu_cache() -> &'static Mutex<HashMap<u32, (u64, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<u32, (u64, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get_processes_list() -> Vec<serde_json::Value> {
    let entries = win32::snapshot_processes();
    let titles = win32::window_titles_by_pid();
    let now = Instant::now();
    let cpu_count = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0);
    let mut results: Vec<serde_json::Value> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();

    for (pid, name) in entries {
        seen.insert(pid);
        let (ws_bytes, total_100ns) = win32::process_handles(pid).unwrap_or((0, 0));
        let mem_mb = win32::round1(ws_bytes as f64 / (1024.0 * 1024.0));
        let mut cpu_pct = 0.0f64;
        if total_100ns > 0 {
            let prev = {
                let mut cache = proc_cpu_cache().lock().unwrap();
                let p = cache.insert(pid, (total_100ns, now));
                p
            };
            if let Some((prev_100ns, prev_t)) = prev {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.05 && total_100ns >= prev_100ns {
                    let cpu_sec = (total_100ns - prev_100ns) as f64 / 10_000_000.0;
                    cpu_pct = win32::round1(
                        ((cpu_sec / (dt * cpu_count)) * 100.0).clamp(0.0, 100.0),
                    );
                }
            }
        }
        let title = titles.get(&pid).cloned().unwrap_or_default();
        results.push(serde_json::json!({
            "pid": pid,
            "name": name,
            "title": title,
            "memoryMb": mem_mb,
            "cpuPercent": cpu_pct,
            "hasWindow": !title.is_empty(),
        }));
    }

    {
        let mut cache = proc_cpu_cache().lock().unwrap();
        cache.retain(|pid, _| seen.contains(pid));
    }

    results.sort_by(|a, b| {
        let ma = a["memoryMb"].as_f64().unwrap_or(0.0);
        let mb = b["memoryMb"].as_f64().unwrap_or(0.0);
        mb.partial_cmp(&ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let na = a["name"].as_str().unwrap_or("").to_lowercase();
                let nb = b["name"].as_str().unwrap_or("").to_lowercase();
                na.cmp(&nb)
            })
    });
    results
}

pub fn kill_process_by_pid(pid_value: &serde_json::Value, lang: &str) -> serde_json::Value {
    let s = strings(lang);
    let pid_opt: Option<i64> = pid_value
        .as_i64()
        .or_else(|| pid_value.as_str().and_then(|t| t.trim().parse().ok()));
    let pid = match pid_opt {
        Some(p) => p,
        None => {
            return serde_json::json!({"pid": 0, "success": false, "message": s.kill_invalid_pid})
        }
    };
    if pid <= 4 {
        return serde_json::json!({
            "pid": pid,
            "success": false,
            "message": fmt(s.kill_system_pid, &[("pid", &pid.to_string())]),
        });
    }
    if pid == std::process::id() as i64 {
        return serde_json::json!({"pid": pid, "success": false, "message": s.kill_self});
    }
    let cap = run_capture("taskkill", &["/PID", &pid.to_string(), "/F"], 10);
    if cap.timed_out {
        return serde_json::json!({
            "pid": pid,
            "success": false,
            "message": fmt(s.kill_timeout, &[("pid", &pid.to_string())]),
        });
    }
    if let Some(err) = cap.spawn_error {
        return serde_json::json!({"pid": pid, "success": false, "message": err});
    }
    let out = decode_bytes(&cap.stdout).trim().to_string();
    let err = decode_bytes(&cap.stderr).trim().to_string();
    if cap.code == 0 {
        let message = if out.is_empty() {
            fmt(s.kill_done_fallback, &[("pid", &pid.to_string())])
        } else {
            out
        };
        serde_json::json!({"pid": pid, "success": true, "message": message})
    } else {
        let message = if !err.is_empty() {
            err
        } else if !out.is_empty() {
            out
        } else {
            fmt(s.kill_error_fallback, &[("code", &cap.code.to_string())])
        };
        serde_json::json!({"pid": pid, "success": false, "message": message})
    }
}
