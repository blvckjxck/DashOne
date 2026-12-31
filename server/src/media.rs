// Управление мультимедиа: медиаклавиши через keybd_event (оболочка Windows
// маршрутизирует их в активную мультимедийную сессию — работают даже когда
// плеер свёрнут), абсолютная громкость и состояние mute через COM
// IAudioEndpointVolume. Без внешних крейтов — тот же подход, что в win32.rs
// и dup.rs. Индексы vtable и GUID сверены с заголовками SDK
// (mmdeviceapi.h, endpointvolume.h) и на живом устройстве — не менять без
// повторной сверки.

use std::ffi::c_void;

use crate::strings::{fmt, strings};
use crate::win32;

// Виртуальные коды клавиш (winuser.h)
const VK_MEDIA_NEXT_TRACK: u16 = 0xB0;
const VK_MEDIA_PREV_TRACK: u16 = 0xB1;
const VK_MEDIA_STOP: u16 = 0xB2;
const VK_MEDIA_PLAY_PAUSE: u16 = 0xB3;
const VK_VOLUME_MUTE: u16 = 0xAD;
const VK_VOLUME_DOWN: u16 = 0xAE;
const VK_VOLUME_UP: u16 = 0xAF;
// Перемотки как таковой в медиаклавишах нет — шлём стрелки; шаг перемотки
// зависит от плеера (браузеры, VLC, Media Player и т.п.).
const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;

pub fn media_action(action: &str, level: &serde_json::Value, lang: &str) -> serde_json::Value {
    let s = strings(lang);
    let action = action.trim().to_lowercase();
    let ok = |message: &str| {
        serde_json::json!({"action": action, "success": true, "message": message})
    };
    let fail = |message: &str| {
        serde_json::json!({"action": action, "success": false, "message": message})
    };
    match action.as_str() {
        "play_pause" => {
            win32::send_key(VK_MEDIA_PLAY_PAUSE);
            ok(s.media_done)
        }
        "next" => {
            win32::send_key(VK_MEDIA_NEXT_TRACK);
            ok(s.media_done)
        }
        "previous" | "prev" => {
            win32::send_key(VK_MEDIA_PREV_TRACK);
            ok(s.media_done)
        }
        "stop" => {
            win32::send_key(VK_MEDIA_STOP);
            ok(s.media_done)
        }
        "volume_up" => {
            win32::send_key(VK_VOLUME_UP);
            ok(s.media_done)
        }
        "volume_down" => {
            win32::send_key(VK_VOLUME_DOWN);
            ok(s.media_done)
        }
        "mute" => {
            win32::send_key(VK_VOLUME_MUTE);
            ok(s.media_done)
        }
        "seek_forward" => {
            win32::send_key(VK_RIGHT);
            ok(s.media_done)
        }
        "seek_backward" => {
            win32::send_key(VK_LEFT);
            ok(s.media_done)
        }
        "volume_set" => {
            let percent = level
                .as_f64()
                .or_else(|| level.as_str().and_then(|t| t.trim().parse().ok()));
            match percent {
                Some(p) if (0.0..=100.0).contains(&p) => {
                    if set_volume_percent(p) {
                        ok(&fmt(
                            s.media_volume_set,
                            &[("level", &(p.round() as i32).to_string())],
                        ))
                    } else {
                        fail(s.media_volume_failed)
                    }
                }
                _ => fail(s.media_level_invalid),
            }
        }
        _ => fail(&fmt(s.media_unknown, &[("action", &action)])),
    }
}

// ─── COM: IAudioEndpointVolume ───────────────────────────────────────

#[repr(C)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const CLSID_MMDEVICE_ENUMERATOR: Guid = Guid {
    d1: 0xBCDE_0395,
    d2: 0xE52F,
    d3: 0x467C,
    d4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};
const IID_IMMDEVICE_ENUMERATOR: Guid = Guid {
    d1: 0xA956_64D2,
    d2: 0x9614,
    d3: 0x4F35,
    d4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};
const IID_IAUDIO_ENDPOINT_VOLUME: Guid = Guid {
    d1: 0x5CDF_2C82,
    d2: 0x841E,
    d3: 0x4546,
    d4: [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_ALL: u32 = 0x17;
const DATA_FLOW_RENDER: u32 = 0; // eRender
const ROLE_MULTIMEDIA: u32 = 1; // eMultimedia

// Слоты vtable (после IUnknown: 0=QueryInterface, 1=AddRef, 2=Release),
// сверены с mmdeviceapi.h / endpointvolume.h SDK 10.0.26100.0:
// IMMDeviceEnumerator: 3=EnumAudioEndpoints, 4=GetDefaultAudioEndpoint, 5=GetDevice
// IMMDevice: 3=Activate, 4=OpenPropertyStore, 5=GetId, 6=GetState
// IAudioEndpointVolume: 7=SetMasterVolumeLevelScalar, 9=GetMasterVolumeLevelScalar, 15=GetMute
const SLOT_RELEASE: usize = 2;
const SLOT_GET_DEFAULT_ENDPOINT: usize = 4;
const SLOT_ACTIVATE: usize = 3;
const SLOT_SET_MASTER_VOLUME_SCALAR: usize = 7;
const SLOT_GET_MASTER_VOLUME_SCALAR: usize = 9;
const SLOT_GET_MUTE: usize = 15;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        punk_outer: *mut c_void,
        cls_context: u32,
        riid: *const Guid,
        pp_interface: *mut *mut c_void,
    ) -> i32;
}

type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> i32;
type GetDefaultEndpointFn =
    unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32;
type ActivateFn = unsafe extern "system" fn(
    *mut c_void,
    *const Guid,
    u32,
    *mut c_void,
    *mut *mut c_void,
) -> i32;
type SetMasterVolumeFn = unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> i32;
type GetMasterVolumeFn = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
type GetMuteFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;

/// Слот vtable → указатель на метод (дальше transmuted в конкретный тип).
unsafe fn slot(obj: *mut c_void, index: usize) -> *const c_void {
    let vtable = *(obj as *mut *const *const c_void);
    *vtable.add(index)
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: ReleaseFn = std::mem::transmute(slot(obj, SLOT_RELEASE));
        f(obj);
    }
}

/// Выполнить `f` на IAudioEndpointVolume устройства вывода по умолчанию.
/// COM инициализируется/освобождается на вызывающем потоке: потоки
/// spawn_blocking иначе COM не трогают, поэтому безопасно из любого потока
/// (в т.ч. из телеметрии и из обработчика WebSocket).
fn with_volume<R>(f: impl FnOnce(*mut c_void) -> R) -> Option<R> {
    unsafe {
        let hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
        if hr < 0 {
            // На потоке уже есть COM с другой моделью apartment — не рискуем.
            return None;
        }
        let mut enumerator: *mut c_void = std::ptr::null_mut();
        let mut device: *mut c_void = std::ptr::null_mut();
        let mut volume: *mut c_void = std::ptr::null_mut();
        let mut out: Option<R> = None;
        if CoCreateInstance(
            &CLSID_MMDEVICE_ENUMERATOR,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMMDEVICE_ENUMERATOR,
            &mut enumerator,
        ) >= 0
            && !enumerator.is_null()
        {
            let get_endpoint: GetDefaultEndpointFn =
                std::mem::transmute(slot(enumerator, SLOT_GET_DEFAULT_ENDPOINT));
            if get_endpoint(enumerator, DATA_FLOW_RENDER, ROLE_MULTIMEDIA, &mut device) >= 0
                && !device.is_null()
            {
                let activate: ActivateFn = std::mem::transmute(slot(device, SLOT_ACTIVATE));
                if activate(
                    device,
                    &IID_IAUDIO_ENDPOINT_VOLUME,
                    CLSCTX_ALL,
                    std::ptr::null_mut(),
                    &mut volume,
                ) >= 0
                    && !volume.is_null()
                {
                    out = Some(f(volume));
                    release(volume);
                }
                release(device);
            }
            release(enumerator);
        }
        CoUninitialize();
        out
    }
}

/// Текущая главная громкость (0–100) и mute; None — если аудиоустройства нет.
pub fn volume_state() -> Option<(f64, bool)> {
    with_volume(|volume| unsafe {
        let get_volume: GetMasterVolumeFn =
            std::mem::transmute(slot(volume, SLOT_GET_MASTER_VOLUME_SCALAR));
        let get_mute: GetMuteFn = std::mem::transmute(slot(volume, SLOT_GET_MUTE));
        let mut level = 0.0f32;
        let mut mute = 0i32;
        if get_volume(volume, &mut level) < 0 {
            return None;
        }
        let _ = get_mute(volume, &mut mute);
        Some((level as f64 * 100.0, mute != 0))
    })
    .flatten()
}

/// Установить главную громкость в процентах 0–100. true — если вышло.
pub fn set_volume_percent(percent: f64) -> bool {
    let level = (percent.clamp(0.0, 100.0) / 100.0) as f32;
    with_volume(|volume| unsafe {
        let set_volume: SetMasterVolumeFn =
            std::mem::transmute(slot(volume, SLOT_SET_MASTER_VOLUME_SCALAR));
        set_volume(volume, level, std::ptr::null()) >= 0
    })
    .unwrap_or(false)
}