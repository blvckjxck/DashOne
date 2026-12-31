// Сборка телеметрии: маппинг сенсоров LHM — порт read_telemetry() из Python
// (те же правила по именам сенсоров), плюс нативные фолбэки без хелпера:
// RAM, имя/базовая частота CPU из реестра, загрузка по ядрам через
// NtQuerySystemInformation.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::config;
use crate::fps::{read_game_telemetry, FpsTracker};
use crate::lhm::LhmState;
use crate::media;
use crate::strings::strings;
use crate::win32;

#[derive(Default)]
struct CoreTmp {
    id: i32,
    name: String,
    frequency: Option<f64>,
    temperature: Option<f64>,
    load: Option<f64>,
}

/// Аналог regex `Core #?(\d+)` / `CPU Core #?(\d+)` без regex-крейта.
fn core_id_after(name: &str, marker: &str) -> Option<i32> {
    let pos = name.find(marker)? + marker.len();
    let rest = name[pos..].trim_start();
    let rest = rest.strip_prefix('#').unwrap_or(rest).trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub struct TelemetryState {
    lhm: Arc<LhmState>,
    fps: Mutex<FpsTracker>,
    native_prev: Mutex<Option<Vec<(u64, u64, u64)>>>,
    mac: String,
    lang: String,
}

impl TelemetryState {
    pub fn new(lhm: Arc<LhmState>, lang: String) -> Arc<Self> {
        Arc::new(TelemetryState {
            lhm,
            fps: Mutex::new(FpsTracker::new(lang.clone())),
            native_prev: Mutex::new(None),
            mac: win32::mac_address(),
            lang,
        })
    }

    pub fn stop_helpers(&self) {
        self.fps.lock().unwrap().stop();
    }

    fn native_core_loads(&self) -> Vec<Option<f64>> {
        let times = match win32::processor_times() {
            Some(t) => t,
            None => return Vec::new(),
        };
        let mut prev_guard = self.native_prev.lock().unwrap();
        let prev = prev_guard.take();
        let result: Vec<Option<f64>> = match prev {
            None => vec![None; times.len()],
            Some(prev) => times
                .iter()
                .enumerate()
                .map(|(i, &(idle, kernel, user))| {
                    let p = prev.get(i)?;
                    let d_idle = idle.wrapping_sub(p.0) as f64;
                    let d_total = (kernel.wrapping_sub(p.1) as f64)
                        + (user.wrapping_sub(p.2) as f64);
                    if d_total <= 0.0 {
                        None
                    } else {
                        let load = 100.0 * (1.0 - d_idle / d_total);
                        Some(win32::round0(load.clamp(0.0, 100.0)))
                    }
                })
                .collect(),
        };
        *prev_guard = Some(times);
        result
    }

    pub fn read_telemetry(&self) -> serde_json::Value {
        let s = strings(&self.lang);
        let (phys_used, phys_total, phys_pct) = win32::physical_ram();
        let base_mhz = win32::base_cpu_clock();
        let native_loads = self.native_core_loads();

        let total_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        let mut cores: BTreeMap<i32, CoreTmp> = BTreeMap::new();
        for i in 1..=(total_threads as i32) {
            cores.insert(
                i,
                CoreTmp {
                    id: i,
                    name: crate::strings::fmt(s.thread_name, &[("n", &i.to_string())]),
                    frequency: None,
                    temperature: None,
                    load: None,
                },
            );
        }

        let mut cpu_name = String::new();
        let mut cpu_temp: Option<f64> = None;
        let mut gpu_name = String::new();
        let mut gpu_temp: Option<f64> = None;
        let mut gpu_hotspot: Option<f64> = None;
        let mut gpu_vram_temp: Option<f64> = None;
        let mut gpu_usage: Option<f64> = None;
        let mut vram_used: Option<f64> = None;
        let mut vram_total: Option<f64> = None;

        if let Some(snap) = self.lhm.snapshot_wait() {
            let mut cpu_pkg_temp: Option<f64> = None;
            let mut core_freqs: Vec<f64> = Vec::new();
            for sensor in &snap.sensors {
                let v = match sensor.value {
                    Some(v) if v.is_finite() => v,
                    _ => continue,
                };
                let n = sensor.name.as_str();
                match sensor.hw_type.as_str() {
                    "Cpu" => {
                        if cpu_name.is_empty() {
                            cpu_name = sensor.hw.clone();
                        }
                        match sensor.sensor_type.as_str() {
                            "Temperature" => {
                                if n.contains("Tctl")
                                    || n.contains("Tdie")
                                    || n.contains("Package")
                                    || n.contains("CCD")
                                {
                                    cpu_pkg_temp = Some(win32::round1(v));
                                    cpu_temp = cpu_pkg_temp;
                                } else if cpu_temp.is_none() && n.contains("Core") {
                                    cpu_temp = Some(win32::round1(v));
                                }
                                if let Some(cid) = core_id_after(n, "Core") {
                                    if v > 0.0 {
                                        if let Some(c) = cores.get_mut(&cid) {
                                            c.temperature = Some(win32::round1(v));
                                        }
                                    }
                                }
                            }
                            "Clock" => {
                                if let Some(cid) = core_id_after(n, "Core") {
                                    if v > 100.0 {
                                        if let Some(c) = cores.get_mut(&cid) {
                                            c.frequency = Some(win32::round0(v));
                                        }
                                        let th1 = (cid - 1) * 2 + 1;
                                        let th2 = (cid - 1) * 2 + 2;
                                        if let Some(c) = cores.get_mut(&th1) {
                                            if c.frequency.is_none() {
                                                c.frequency = Some(win32::round0(v));
                                            }
                                        }
                                        if let Some(c) = cores.get_mut(&th2) {
                                            if c.frequency.is_none() {
                                                c.frequency = Some(win32::round0(v));
                                            }
                                        }
                                    }
                                }
                                if n.contains("Core") && v > 100.0 {
                                    core_freqs.push(v);
                                }
                            }
                            "Load" => {
                                if let Some(cid) = core_id_after(n, "CPU Core") {
                                    let entry = cores.entry(cid).or_insert_with(|| CoreTmp {
                                        id: cid,
                                        name: crate::strings::fmt(
                                            s.thread_name,
                                            &[("n", &cid.to_string())],
                                        ),
                                        frequency: None,
                                        temperature: None,
                                        load: None,
                                    });
                                    entry.load = Some(win32::round0(v));
                                }
                            }
                            _ => {}
                        }
                    }
                    "GpuNvidia" | "GpuAmd" | "GpuIntel" => {
                        if gpu_name.is_empty() {
                            gpu_name = sensor.hw.clone();
                        }
                        match sensor.sensor_type.as_str() {
                            "Temperature" => {
                                if n.contains("Hot Spot") || n.contains("Hotspot") {
                                    gpu_hotspot = Some(win32::round1(v));
                                } else if n.contains("Memory Junction")
                                    || n.contains("VRAM")
                                    || n.contains("Memory")
                                {
                                    gpu_vram_temp = Some(win32::round1(v));
                                } else if gpu_temp.is_none()
                                    && (n.contains("Core") || n.contains("GPU"))
                                {
                                    gpu_temp = Some(win32::round1(v));
                                }
                            }
                            "Load" => {
                                if n.contains("GPU Core") {
                                    gpu_usage = Some(win32::round1(v));
                                }
                            }
                            "SmallData" => {
                                if n.contains("GPU Memory Used") {
                                    vram_used = Some(win32::round0(v));
                                } else if n.contains("GPU Memory Total") {
                                    vram_total = Some(win32::round0(v));
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }

            let known: Vec<f64> = core_freqs.into_iter().filter(|f| *f > 100.0).collect();
            let avg_freq = if known.is_empty() {
                None
            } else {
                Some(win32::round0(known.iter().sum::<f64>() / known.len() as f64))
            };
            for (cid, c) in cores.iter_mut() {
                if c.temperature.is_none() {
                    c.temperature = cpu_pkg_temp;
                }
                if c.frequency.is_none() {
                    c.frequency = avg_freq.or(Some(base_mhz));
                }
                let _ = cid;
            }
            let cpu_freq_final = avg_freq.unwrap_or(base_mhz);

            return self.finish(
                cpu_name,
                cpu_temp,
                cpu_freq_final,
                cores,
                native_loads,
                phys_used,
                phys_total,
                phys_pct,
                gpu_name,
                gpu_temp,
                gpu_hotspot,
                gpu_vram_temp,
                gpu_usage,
                vram_used,
                vram_total,
            );
        }

        // Нет хелпера: имя CPU из реестра, остальное нативно.
        let cpu_name = win32::cpu_name();
        for c in cores.values_mut() {
            if c.frequency.is_none() {
                c.frequency = Some(base_mhz);
            }
        }
        self.finish(
            cpu_name,
            None,
            base_mhz,
            cores,
            native_loads,
            phys_used,
            phys_total,
            phys_pct,
            gpu_name,
            gpu_temp,
            gpu_hotspot,
            gpu_vram_temp,
            gpu_usage,
            vram_used,
            vram_total,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        cpu_name: String,
        cpu_temp: Option<f64>,
        cpu_freq: f64,
        mut cores: BTreeMap<i32, CoreTmp>,
        native_loads: Vec<Option<f64>>,
        phys_used: f64,
        phys_total: f64,
        phys_pct: f64,
        gpu_name: String,
        gpu_temp: Option<f64>,
        gpu_hotspot: Option<f64>,
        gpu_vram_temp: Option<f64>,
        gpu_usage: Option<f64>,
        vram_used: Option<f64>,
        vram_total: Option<f64>,
    ) -> serde_json::Value {
        for c in cores.values_mut() {
            if c.load.is_none() {
                let idx = (c.id - 1) as usize;
                if let Some(l) = native_loads.get(idx).copied().flatten() {
                    c.load = Some(l);
                }
            }
        }
        let cores_json: Vec<serde_json::Value> = cores
            .values()
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "name": c.name,
                    "frequency": c.frequency,
                    "temperature": c.temperature,
                    "load": c.load,
                })
            })
            .collect();

        let game = {
            let mut tracker = self.fps.lock().unwrap();
            read_game_telemetry(&mut tracker)
        };

        // Громкость основного аудиоустройства — для слайдера в приложении.
        let media_state = media::volume_state();

        serde_json::json!({
            "timestamp": config::now_ms(),
            "macAddress": self.mac,
            "cpu": {
                "name": cpu_name,
                "temperature": cpu_temp,
                "frequency": cpu_freq,
                "cores": cores_json,
            },
            "ram": {
                "usedGb": phys_used,
                "totalGb": phys_total,
                "usagePercent": phys_pct,
            },
            "gpu": {
                "name": gpu_name,
                "temperature": gpu_temp,
                "hotspotTemperature": gpu_hotspot,
                "vramTemperature": gpu_vram_temp,
                "usagePercent": gpu_usage,
                "vramUsedMb": vram_used,
                "vramTotalMb": vram_total,
            },
            "game": game,
            "media": {
                "volumePercent": media_state.map(|(v, _)| win32::round1(v)),
                "muted": media_state.map(|(_, m)| m),
            },
        })
    }
}
