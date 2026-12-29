// Конфиг и PIN/токены: %APPDATA%\DashOne\config.json и trusted_devices.json,
// свой PIN хранится только PBKDF2-хэшем с солью, токены устройств — SHA-256.
// При первом запуске файлы мигрируют из старой папки %APPDATA%\DashKotlin
// (прежний проект), если новой ещё нет.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use rand::{Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::win32;

pub const PIN_ITERATIONS: u32 = 100_000;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| {
            let home = std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            home.join("AppData").join("Roaming")
        });
    let dir = base.join("DashOne");
    let _ = std::fs::create_dir_all(&dir);
    // Миграция прежнего проекта: переносим конфиг/PIN-хэш и доверенные
    // устройства, только если в новой папке соответствующего файла ещё нет
    // (старая папка не удаляется и не трогается).
    let legacy = base.join("DashKotlin");
    if legacy.is_dir() {
        for name in ["config.json", "trusted_devices.json"] {
            let dst = dir.join(name);
            if !dst.exists() {
                let _ = std::fs::copy(legacy.join(name), dst);
            }
        }
    }
    dir
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Some(out)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32) -> Vec<u8> {
    // dkLen = 32 = размер одного блока SHA-256, дальше не нужно.
    type H = Hmac<Sha256>;
    let mut mac = <H as Mac>::new_from_slice(password).expect("hmac key");
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u = mac.finalize().into_bytes().to_vec();
    let mut t = u.clone();
    for _ in 1..iterations {
        let mut mac = <H as Mac>::new_from_slice(password).expect("hmac key");
        mac.update(&u);
        u = mac.finalize().into_bytes().to_vec();
        for (x, y) in t.iter_mut().zip(u.iter()) {
            *x ^= *y;
        }
    }
    t
}

pub fn generate_random_pin() -> String {
    let mut rng = rand::thread_rng();
    format!("{:04}", rng.gen_range(0..10_000u32))
}

pub struct ConfigStore {
    path: PathBuf,
    pub value: serde_json::Value,
    pub random_pin: String,
}

impl ConfigStore {
    pub fn load() -> Self {
        let path = config_dir().join("config.json");
        let value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        ConfigStore {
            path,
            value,
            random_pin: generate_random_pin(),
        }
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string(&self.value) {
            let _ = std::fs::write(&self.path, s);
        }
    }

    fn obj(&mut self) -> &mut serde_json::Map<String, serde_json::Value> {
        self.value.as_object_mut().expect("config object")
    }

    pub fn lang(&self) -> String {
        match self.value.get("lang").and_then(|v| v.as_str()) {
            Some("ru") => "ru".to_string(),
            Some("en") => "en".to_string(),
            _ => win32::system_language(),
        }
    }

    pub fn set_lang(&mut self, lang: &str) {
        self.obj().insert("lang".into(), lang.into());
        self.save();
    }

    /// Код интервала проверки обновлений (ключи совместимы с прежней версией).
    pub fn update_interval(&self) -> String {
        match self.value.get("update_interval").and_then(|v| v.as_str()) {
            Some(c @ ("every_launch" | "daily" | "weekly" | "monthly" | "never")) => {
                c.to_string()
            }
            _ => "every_launch".to_string(),
        }
    }

    pub fn set_update_interval(&mut self, code: &str) {
        self.obj().insert("update_interval".into(), code.into());
        self.save();
    }

    /// Запускать ли автозапуск свёрнутым (в трей). По умолчанию true —
    /// прежнее поведение, когда автозапуск всегда стартовал скрытым.
    pub fn autostart_minimized(&self) -> bool {
        self.value
            .get("autostart_minimized")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    pub fn set_autostart_minimized(&mut self, value: bool) {
        self.obj().insert("autostart_minimized".into(), value.into());
        self.save();
    }

    pub fn last_update_checked(&self) -> i64 {
        self.value
            .get("update_last_checked_at")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    }

    pub fn set_last_update_checked(&mut self, ts: i64) {
        self.obj()
            .insert("update_last_checked_at".into(), ts.into());
        self.save();
    }

    pub fn pin_enabled(&self) -> bool {
        self.value
            .get("pin_enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    pub fn set_pin_enabled(&mut self, enabled: bool) {
        self.obj().insert("pin_enabled".into(), enabled.into());
        self.save();
    }

    pub fn pin_is_custom(&self) -> bool {
        self.custom_pin_parts().is_some()
    }

    fn custom_pin_parts(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let custom = self.value.get("pin_custom")?;
        let salt = hex_decode(custom.get("salt")?.as_str()?)?;
        let hash = hex_decode(custom.get("hash")?.as_str()?)?;
        if salt.is_empty() || hash.is_empty() {
            None
        } else {
            Some((salt, hash))
        }
    }

    pub fn pin_matches(&self, candidate: &str) -> bool {
        if let Some((salt, hash)) = self.custom_pin_parts() {
            let computed = pbkdf2_sha256(candidate.as_bytes(), &salt, PIN_ITERATIONS);
            return ct_eq(&computed, &hash);
        }
        ct_eq(candidate.as_bytes(), self.random_pin.as_bytes())
    }

    pub fn set_custom_pin(&mut self, pin: &str) {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let hash = pbkdf2_sha256(pin.as_bytes(), &salt, PIN_ITERATIONS);
        self.obj().insert(
            "pin_custom".into(),
            serde_json::json!({
                "salt": hex_encode(&salt),
                "hash": hex_encode(&hash),
            }),
        );
        self.save();
    }

    pub fn clear_custom_pin(&mut self) {
        self.obj().remove("pin_custom");
        self.random_pin = generate_random_pin();
        self.save();
    }

    /// Что показать в консоли вместо PIN в шапке GUI.
    pub fn display_pin(&self) -> String {
        if !self.pin_enabled() {
            "—".to_string()
        } else if self.pin_is_custom() {
            "••••".to_string()
        } else {
            self.random_pin.clone()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub name: String,
    #[serde(rename = "tokenHash")]
    pub token_hash: String,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    #[serde(rename = "lastSeenAt")]
    pub last_seen_at: i64,
}

pub struct TrustedDevices {
    path: PathBuf,
    pub map: HashMap<String, TrustedDevice>,
}

fn token_hash(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex_encode(&h.finalize())
}

impl TrustedDevices {
    pub fn load() -> Self {
        let path = config_dir().join("trusted_devices.json");
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<HashMap<String, TrustedDevice>>(&s).ok())
            .unwrap_or_default();
        TrustedDevices { path, map }
    }

    fn save(&self) {
        if let Ok(s) = serde_json::to_string(&self.map) {
            let _ = std::fs::write(&self.path, s);
        }
    }

    pub fn issue(&mut self, device_id: &str, device_name: &str) -> String {
        let mut token_bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut token_bytes);
        let token = hex_encode(&token_bytes);
        let now = now_ms();
        self.map.insert(
            device_id.to_string(),
            TrustedDevice {
                name: if device_name.is_empty() {
                    device_id.to_string()
                } else {
                    device_name.to_string()
                },
                token_hash: token_hash(&token),
                created_at: now,
                last_seen_at: now,
            },
        );
        self.save();
        token
    }

    /// Забыть устройство (удалить запись и сохранить). true — было такое.
    pub fn forget(&mut self, device_id: &str) -> bool {
        if self.map.remove(device_id).is_some() {
            self.save();
            true
        } else {
            false
        }
    }

    /// Совпал ли токен; возвращает имя устройства и обновляет lastSeenAt.
    pub fn check(&mut self, device_id: &str, token: &str) -> Option<String> {
        let dev = self.map.get_mut(device_id)?;
        if !ct_eq(token_hash(token).as_bytes(), dev.token_hash.as_bytes()) {
            return None;
        }
        dev.last_seen_at = now_ms();
        let name = dev.name.clone();
        self.save();
        Some(name)
    }
}
