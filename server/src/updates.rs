// Проверка и скачивание обновлений сервера с GitHub (WinHTTP, без внешних
// HTTP-крейтов). Репозиторий и имена ассетов — те же, что у Android-клиента:
// релизный ассет DashOneServer-<версия>-x64.msi.

use std::ffi::c_void;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

use crate::config;
use crate::win32;

const API_LATEST_URL: &str =
    "https://api.github.com/repos/blvckjxck/DashOne/releases/latest";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub asset_name: String,
    pub url: String,
    pub size: i64,
    pub sha256: Option<String>,
}

pub fn updates_dir() -> PathBuf {
    let dir = config::config_dir().join("updates");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

type HHandle = *mut c_void;

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        user_agent: *const u16,
        access_type: u32,
        proxy_name: *const u16,
        proxy_bypass: *const u16,
        flags: u32,
    ) -> HHandle;
    fn WinHttpConnect(
        session: HHandle,
        server_name: *const u16,
        server_port: u16,
        reserved: u32,
    ) -> HHandle;
    fn WinHttpOpenRequest(
        connect: HHandle,
        verb: *const u16,
        object_name: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept_types: *const u16,
        flags: u32,
    ) -> HHandle;
    fn WinHttpSendRequest(
        request: HHandle,
        headers: *const u16,
        headers_len: u32,
        optional: *mut c_void,
        optional_len: u32,
        total_len: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: HHandle, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        request: HHandle,
        info_level: u32,
        name: *const u16,
        buffer: *mut c_void,
        buffer_len: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpQueryDataAvailable(request: HHandle, available: *mut u32) -> i32;
    fn WinHttpReadData(
        request: HHandle,
        buffer: *mut c_void,
        to_read: u32,
        read: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(handle: HHandle) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLastError() -> u32;
}

const WINHTTP_ACCESS_NO_PROXY: u32 = 1; // WINHTTP_ACCESS_TYPE_NO_PROXY; прямой доступ
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;

fn last_error() -> String {
    format!("ошибка WinHTTP {}", unsafe { GetLastError() })
}

fn last_error_at(step: &str) -> String {
    format!("{step}: ошибка WinHTTP {}", unsafe { GetLastError() })
}

/// HTTPS GET целиком в память (API GitHub и MSI ~1-2 МБ влезают спокойно).
fn http_get(url: &str) -> Result<Vec<u8>, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("поддерживается только https://: {url}"))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    unsafe {
        let ua_w = win32::wide(&format!("DashOneServer/{}", env!("CARGO_PKG_VERSION")));
        let session = WinHttpOpen(
            ua_w.as_ptr(),
            WINHTTP_ACCESS_NO_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if session.is_null() {
            return Err(last_error_at("WinHttpOpen"));
        }
        let host_w = win32::wide(host);
        let connect = WinHttpConnect(session, host_w.as_ptr(), 443, 0);
        if connect.is_null() {
            WinHttpCloseHandle(session);
            return Err(last_error_at("WinHttpConnect"));
        }
        let verb_w = win32::wide("GET");
        let path_w = win32::wide(path);
        let request = WinHttpOpenRequest(
            connect,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            WinHttpCloseHandle(connect);
            WinHttpCloseHandle(session);
            return Err(last_error_at("WinHttpOpenRequest"));
        }
        let result = (|| -> Result<Vec<u8>, String> {
            if WinHttpSendRequest(
                request,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                0,
                0,
            ) == 0
            {
                return Err(last_error_at("WinHttpSendRequest"));
            }
            if WinHttpReceiveResponse(request, std::ptr::null_mut()) == 0 {
                return Err(last_error_at("WinHttpReceiveResponse"));
            }
            // HTTP-статус: WINHTTP_QUERY_STATUS_CODE(19) | WINHTTP_QUERY_FLAG_NUMBER
            let mut status: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                request,
                19 | 0x2000_0000,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut status_len,
                std::ptr::null_mut(),
            ) != 0
                && status != 200
            {
                return Err(format!("HTTP {status}"));
            }
            let mut body: Vec<u8> = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut available: u32 = 0;
                if WinHttpQueryDataAvailable(request, &mut available) == 0 {
                    return Err(last_error());
                }
                if available == 0 {
                    break;
                }
                let mut read: u32 = 0;
                if WinHttpReadData(
                    request,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut read,
                ) == 0
                {
                    return Err(last_error());
                }
                body.extend_from_slice(&buf[..read as usize]);
            }
            Ok(body)
        })();
        WinHttpCloseHandle(request);
        WinHttpCloseHandle(connect);
        WinHttpCloseHandle(session);
        result
    }
}

pub fn parse_version_parts(value: &str) -> Vec<i64> {
    let digits = value
        .trim_start_matches(|c: char| !(c.is_ascii_digit()))
        .trim_end_matches(|c: char| !(c.is_ascii_digit()));
    if digits.is_empty() {
        return Vec::new();
    }
    digits
        .split('.')
        .map(|p| p.parse::<i64>().unwrap_or(0))
        .collect()
}

fn compare_versions(candidate: &str, current: &str) -> i64 {
    let a = parse_version_parts(candidate);
    let b = parse_version_parts(current);
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return if x > y { 1 } else { -1 };
        }
    }
    0
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) > 0
}

/// Запросить последний релиз и найти в нём MSI-ассет сервера.
pub fn check_latest() -> Result<UpdateInfo, String> {
    let body = http_get(API_LATEST_URL)?;
    let text = String::from_utf8_lossy(&body);
    let root: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("некорректный ответ GitHub: {e}"))?;
    let tag = root
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let assets = root
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "в ответе GitHub нет списка assets".to_string())?;
    for asset in assets {
        let name = asset
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let lower = name.to_lowercase();
        if !(lower.starts_with("dashoneserver-") && lower.ends_with("-x64.msi")) {
            continue;
        }
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if url.is_empty() {
            continue;
        }
        // DashOneServer-<версия>-x64.msi
        let version_from_name = name
            .strip_prefix("DashOneServer-")
            .and_then(|s| s.strip_suffix("-x64.msi"))
            .unwrap_or("")
            .trim()
            .to_string();
        let version = if !version_from_name.is_empty() {
            version_from_name
        } else {
            tag.trim_start_matches('v').trim_start_matches('V').to_string()
        };
        let size = asset.get("size").and_then(|v| v.as_i64()).unwrap_or(-1);
        let sha256 = asset
            .get("digest")
            .and_then(|v| v.as_str())
            .map(|d| d.trim().strip_prefix("sha256:").unwrap_or(d.trim()).to_string())
            .filter(|s| !s.is_empty());
        return Ok(UpdateInfo {
            version,
            asset_name: name,
            url,
            size,
            sha256,
        });
    }
    Err("в последнем релизе нет ассета DashOneServer-*-x64.msi".to_string())
}

/// Скачать MSI в updates_dir с проверкой размера и SHA-256 (если digest есть).
pub fn download(info: &UpdateInfo) -> Result<PathBuf, String> {
    let bytes = http_get(&info.url)?;
    if info.size > 0 && bytes.len() as i64 != info.size {
        return Err(format!(
            "размер скачанного MSI не совпал: ожидалось {}, получено {}",
            info.size,
            bytes.len()
        ));
    }
    if let Some(expected) = &info.sha256 {
        let mut h = Sha256::new();
        h.update(&bytes);
        let actual = h
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("контрольная сумма SHA-256 скачанного MSI не совпала".to_string());
        }
    }
    let path = updates_dir().join(&info.asset_name);
    std::fs::write(&path, &bytes).map_err(|e| format!("не удалось записать {}: {e}", path.display()))?;
    Ok(path)
}
