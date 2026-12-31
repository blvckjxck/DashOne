// WebSocket-сервер: порт протокола Python-версии 1-в-1
// (auth_required/auth_result с PIN, токенами и кулдауном, telemetry 1 Гц,
// exec/power/get_processes/kill_process, 60-секундный таймаут ожидания PIN).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Message};

use crate::config::{now_ms, ConfigStore, TrustedDevices};
use crate::exec;
use crate::media;
use crate::sensors::TelemetryState;
use crate::win32;

const AUTH_TIMEOUT_SECS: u64 = 60;
const PIN_MAX_ATTEMPTS: usize = 5;
const PIN_LOCKOUT_SECS: f64 = 60.0;

#[derive(Debug)]
enum OutMsg {
    Text(String),
    Close(u16, String),
}

#[derive(Default)]
struct PinAttempts {
    attempts: HashMap<String, Vec<Instant>>,
    locked_until: HashMap<String, Instant>,
}

impl PinAttempts {
    fn lock_remaining(&mut self, ip: &str) -> f64 {
        match self.locked_until.get(ip) {
            Some(until) => {
                let remaining = until.saturating_duration_since(Instant::now()).as_secs_f64();
                if remaining <= 0.0 {
                    self.locked_until.remove(ip);
                    0.0
                } else {
                    remaining
                }
            }
            None => 0.0,
        }
    }

    fn record_failure(&mut self, ip: &str) -> f64 {
        let now = Instant::now();
        let entry = self.attempts.entry(ip.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        entry.push(now);
        if entry.len() >= PIN_MAX_ATTEMPTS {
            self.locked_until
                .insert(ip.to_string(), now + Duration::from_secs(PIN_LOCKOUT_SECS as u64));
            PIN_LOCKOUT_SECS
        } else {
            0.0
        }
    }

    fn record_success(&mut self, ip: &str) {
        self.attempts.remove(ip);
        self.locked_until.remove(ip);
    }
}

pub struct ServerState {
    config: Arc<Mutex<ConfigStore>>,
    devices: Arc<Mutex<TrustedDevices>>,
    telemetry: Arc<TelemetryState>,
    pin_attempts: Mutex<PinAttempts>,
    authed_senders: Mutex<HashMap<u64, mpsc::UnboundedSender<OutMsg>>>,
    next_id: AtomicU64,
}

impl ServerState {
    pub fn new(
        config: Arc<Mutex<ConfigStore>>,
        devices: Arc<Mutex<TrustedDevices>>,
        telemetry: Arc<TelemetryState>,
    ) -> Arc<Self> {
        Arc::new(ServerState {
            config,
            devices,
            telemetry,
            pin_attempts: Mutex::new(PinAttempts::default()),
            authed_senders: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        })
    }

    fn next_client_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    fn server_lang(&self) -> String {
        self.config.lock().unwrap().lang()
    }

    fn mark_authed(
        &self,
        id: u64,
        tx: &mpsc::UnboundedSender<OutMsg>,
        authed: &mut bool,
    ) {
        self.authed_senders.lock().unwrap().insert(id, tx.clone());
        *authed = true;
    }

    fn unregister(&self, id: u64) {
        self.authed_senders.lock().unwrap().remove(&id);
    }

    async fn send_telemetry(&self, tx: &mpsc::UnboundedSender<OutMsg>) {
        let telemetry = Arc::clone(&self.telemetry);
        let data = tokio::task::spawn_blocking(move || telemetry.read_telemetry()).await;
        if let Ok(data) = data {
            let msg = serde_json::json!({"type": "telemetry", "data": data}).to_string();
            let _ = tx.send(OutMsg::Text(msg));
        }
    }

    async fn broadcast_loop(&self) {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            let telemetry = Arc::clone(&self.telemetry);
            let data = tokio::task::spawn_blocking(move || telemetry.read_telemetry()).await;
            let data = match data {
                Ok(d) => d,
                Err(_) => continue,
            };
            let msg = serde_json::json!({"type": "telemetry", "data": data}).to_string();
            let mut dead = Vec::new();
            {
                let senders = self.authed_senders.lock().unwrap();
                if senders.is_empty() {
                    continue;
                }
                for (id, tx) in senders.iter() {
                    if tx.send(OutMsg::Text(msg.clone())).is_err() {
                        dead.push(*id);
                    }
                }
            }
            if !dead.is_empty() {
                let mut senders = self.authed_senders.lock().unwrap();
                for id in dead {
                    senders.remove(&id);
                }
            }
        }
    }
}

fn send_json(tx: &mpsc::UnboundedSender<OutMsg>, value: serde_json::Value) {
    let _ = tx.send(OutMsg::Text(value.to_string()));
}

fn merged_json(type_name: &str, payload: serde_json::Value) -> String {
    let mut obj = serde_json::json!({"type": type_name});
    if let (Some(dst), Some(src)) = (obj.as_object_mut(), payload.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    obj.to_string()
}

fn msg_str<'a>(msg: &'a serde_json::Value, key: &str) -> &'a str {
    msg.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    async fn handle_auth(
        &self,
        id: u64,
        authed: &mut bool,
        tx: &mpsc::UnboundedSender<OutMsg>,
        msg: &serde_json::Value,
        addr: &str,
        ip: &str,
    ) {
        if *authed {
            send_json(tx, serde_json::json!({"type": "auth_result", "success": true}));
            return;
        }

        let pin_enabled = self.config.lock().unwrap().pin_enabled();
        if !pin_enabled {
            self.mark_authed(id, tx, authed);
            send_json(tx, serde_json::json!({"type": "auth_result", "success": true}));
            self.send_telemetry(tx).await;
            return;
        }

        let token = msg_str(msg, "token");
        let device_id = msg_str(msg, "deviceId");
        if !token.is_empty() {
            let checked = if !device_id.is_empty() {
                self.devices.lock().unwrap().check(device_id, token)
            } else {
                None
            };
            match checked {
                Some(name) => {
                    self.mark_authed(id, tx, authed);
                    win32::log_line(&format!("Клиент {addr} авторизован по токену устройства (\u{00ab}{name}\u{00bb})"));
                    send_json(tx, serde_json::json!({"type": "auth_result", "success": true}));
                    self.send_telemetry(tx).await;
                }
                None => {
                    win32::log_line(&format!("Недействительный токен устройства от {addr}"));
                    send_json(tx, serde_json::json!({
                        "type": "auth_result", "success": false, "reason": "token_invalid",
                    }));
                }
            }
            return;
        }

        {
            let remaining = self.pin_attempts.lock().unwrap().lock_remaining(ip);
            if remaining > 0.0 {
                send_json(tx, serde_json::json!({
                    "type": "auth_result", "success": false,
                    "reason": "too_many_attempts", "retryAfterSec": remaining as u64 + 1,
                }));
                return;
            }
        }

        let pin = msg_str(msg, "pin").trim().to_string();
        let pin_format_ok = pin.len() == 4 && pin.chars().all(|c| c.is_ascii_digit());
        let matches = pin_format_ok && self.config.lock().unwrap().pin_matches(&pin);
        if matches {
            self.pin_attempts.lock().unwrap().record_success(ip);
            self.mark_authed(id, tx, authed);
            win32::log_line(&format!("Клиент {addr} авторизован по PIN"));
            let mut result = serde_json::json!({"type": "auth_result", "success": true});
            let remember = msg.get("remember").and_then(|v| v.as_bool()).unwrap_or(false);
            if remember && !device_id.is_empty() {
                let device_name = msg_str(msg, "deviceName");
                let token =
                    self.devices
                        .lock()
                        .unwrap()
                        .issue(device_id, if device_name.is_empty() { device_id } else { device_name });
                result["token"] = serde_json::Value::String(token);
            }
            send_json(tx, result);
            self.send_telemetry(tx).await;
        } else {
            let lock_for = self.pin_attempts.lock().unwrap().record_failure(ip);
            win32::log_line(&format!("Неверный PIN от {addr}"));
            let (reason, retry) = if lock_for > 0.0 {
                win32::log_line(&format!(
                    "Перебор PIN от {addr}: IP временно заблокирован на {} сек",
                    lock_for as u64
                ));
                ("too_many_attempts", lock_for as u64)
            } else {
                ("wrong_pin", 0u64)
            };
            send_json(tx, serde_json::json!({
                "type": "auth_result", "success": false,
                "reason": reason, "retryAfterSec": retry,
            }));
        }
    }

    async fn handle_message(
        &self,
        id: u64,
        authed: &mut bool,
        tx: &mpsc::UnboundedSender<OutMsg>,
        raw: &str,
        addr: &str,
        ip: &str,
    ) {
        let msg: serde_json::Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(_) => return,
        };
        let msg_type = msg_str(&msg, "type").to_string();
        let lang = match msg.get("lang").and_then(|v| v.as_str()) {
            Some(l @ ("ru" | "en")) => l.to_string(),
            _ => self.server_lang(),
        };

        if msg_type == "auth" {
            self.handle_auth(id, authed, tx, &msg, addr, ip).await;
            return;
        }
        if !*authed {
            win32::log_line(&format!(
                "Запрос от неавторизованного клиента {addr} ({}), требуется PIN",
                if msg_type.is_empty() { "?" } else { &msg_type }
            ));
            send_json(tx, serde_json::json!({"type": "auth_required"}));
            return;
        }

        match msg_type.as_str() {
            "exec" => {
                let shell = msg_str(&msg, "shell").to_string();
                let shell = if shell.is_empty() { "cmd".to_string() } else { shell };
                let command = msg_str(&msg, "command").to_string();
                let shown: String = command.chars().take(80).collect();
                win32::log_line(&format!("Команда [{shell}] от {addr}: {shown}"));
                let result = tokio::task::spawn_blocking(move || {
                    exec::execute_command(&shell, &command, 30, &lang)
                })
                .await;
                if let Ok(result) = result {
                    let _ = tx.send(OutMsg::Text(merged_json("exec_result", result)));
                }
            }
            "power" => {
                let action = msg_str(&msg, "action").to_string();
                win32::log_line(&format!("Питание [{action}] от {addr}"));
                let result = tokio::task::spawn_blocking(move || exec::power_action(&action, &lang))
                    .await;
                if let Ok(result) = result {
                    let _ = tx.send(OutMsg::Text(merged_json("power_result", result)));
                }
            }
            "media" => {
                let action = msg_str(&msg, "action").to_string();
                let level = msg.get("level").cloned().unwrap_or(serde_json::Value::Null);
                win32::log_line(&format!("Медиа [{action}] от {addr}"));
                let result =
                    tokio::task::spawn_blocking(move || media::media_action(&action, &level, &lang))
                        .await;
                if let Ok(result) = result {
                    let _ = tx.send(OutMsg::Text(merged_json("media_result", result)));
                }
            }
            "get_processes" => {
                let procs = tokio::task::spawn_blocking(exec::get_processes_list).await;
                if let Ok(procs) = procs {
                    let total = procs.len();
                    send_json(tx, serde_json::json!({
                        "type": "processes_list",
                        "processes": procs,
                        "totalCount": total,
                        "timestamp": now_ms(),
                    }));
                }
            }
            "kill_process" => {
                let pid_value = msg.get("pid").cloned().unwrap_or(serde_json::Value::Null);
                win32::log_line(&format!("Завершение процесса PID={pid_value} от {addr}"));
                let result = tokio::task::spawn_blocking(move || {
                    exec::kill_process_by_pid(&pid_value, &lang)
                })
                .await;
                if let Ok(result) = result {
                    let _ = tx.send(OutMsg::Text(merged_json("kill_process_result", result)));
                }
            }
            _ => {}
        }
    }
}

async fn handle_connection(state: Arc<ServerState>, stream: TcpStream, peer: SocketAddr) {
    let addr = peer.to_string();
    let ip = peer.ip().to_string();
    let ws = match accept_async(stream).await {
        Ok(ws) => ws,
        Err(_) => return,
    };
    let (mut sink, mut source) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<OutMsg>();
    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            match msg {
                OutMsg::Text(t) => {
                    if sink.send(Message::Text(t.into())).await.is_err() {
                        break;
                    }
                }
                OutMsg::Close(code, reason) => {
                    let frame = CloseFrame {
                        code: code.into(),
                        reason: reason.into(),
                    };
                    let _ = sink.send(Message::Close(Some(frame))).await;
                    break;
                }
            }
        }
    });

    let id = state.next_client_id();
    let mut authed = false;
    let pin_enabled = state.config.lock().unwrap().pin_enabled();
    if pin_enabled {
        win32::log_line(&format!("Подключение без авторизации: {addr} (ожидается PIN)"));
        send_json(&tx, serde_json::json!({"type": "auth_required"}));
    } else {
        state.mark_authed(id, &tx, &mut authed);
        win32::log_line(&format!("Подключился: {addr}"));
        state.send_telemetry(&tx).await;
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(AUTH_TIMEOUT_SECS);
    loop {
        let pending = tokio::time::sleep(Duration::from_secs(AUTH_TIMEOUT_SECS * 100));
        let timeout_fut = if pin_enabled && !authed {
            tokio::time::sleep_until(deadline)
        } else {
            pending
        };
        tokio::pin!(timeout_fut);
        tokio::select! {
            _ = &mut timeout_fut, if pin_enabled && !authed => {
                win32::log_line(&format!(
                    "Клиент {addr} не ввёл PIN за {AUTH_TIMEOUT_SECS} сек, соединение закрыто"
                ));
                let _ = tx.send(OutMsg::Close(4002, "PIN timeout".to_string()));
                tokio::time::sleep(Duration::from_millis(100)).await;
                break;
            }
            msg = source.next() => {
                match msg {
                    Some(Ok(Message::Text(t))) => {
                        state.handle_message(id, &mut authed, &tx, &t, &addr, &ip).await;
                    }
                    Some(Ok(Message::Close(_))) => break,
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => {
                        win32::log_line(&format!("Ошибка соединения {addr}: {e}"));
                        break;
                    }
                    None => break,
                }
            }
        }
    }

    let was_authed = authed;
    state.unregister(id);
    writer.abort();
    if was_authed {
        win32::log_line(&format!("Отключился: {addr}"));
    }
}

pub async fn run(
    state: Arc<ServerState>,
    port: u16,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    win32::log_line(&format!(
        "WebSocket сервер запущен на ws://{}:{port}",
        win32::local_ip()
    ));
    let broadcast_state = Arc::clone(&state);
    let broadcast = tokio::spawn(async move {
        broadcast_state.broadcast_loop().await;
    });
    let result: Result<(), Box<dyn std::error::Error>> = loop {
        tokio::select! {
            res = listener.accept() => {
                match res {
                    Ok((stream, peer)) => {
                        let conn_state = Arc::clone(&state);
                        tokio::spawn(handle_connection(conn_state, stream, peer));
                    }
                    Err(e) => break Err(Box::new(e)),
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break Ok(());
                }
            }
        }
    };
    broadcast.abort();
    result
}
