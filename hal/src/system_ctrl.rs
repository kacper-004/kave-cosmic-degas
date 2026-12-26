use std::sync::atomic::{AtomicBool, Ordering};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::touch::{
    self, TouchDriver, MODE_AIM_SENSITIVITY, MODE_DOUBLETAP, MODE_EDGE_FILTER, MODE_GAME,
    MODE_TAP_SENSITIVITY, MODE_TOLERANCE, MODE_UP_THRESHOLD,
};

pub const STATE_DIR: &str = "/data/vendor/kave_cosmic";
pub const STATE_FILE: &str = "/data/vendor/kave_cosmic/state.json";
pub const IDLE_FPS_CONF: &str = "/data/vendor/kave_cosmic/idle_fps.conf";
pub const FREEZER_CONF: &str = "/data/vendor/kave_cosmic/freezer.conf";
pub const FREEZER_WHITELIST_PATH: &str = "/data/vendor/urcc/freezer_whitelist.txt";

const SCONFIG_PATH: &str = "/sys/class/thermal/thermal_message/sconfig";
const BOARD_TEMP_PATH: &str = "/sys/class/thermal/thermal_message/board_sensor_temp";
const DISPLAY_TEMP_PATH: &str = "/sys/class/thermal/thermal_message/display_therm_temp";
const GPU_BUSY_PATH: &str = "/sys/kernel/ged/hal/gpu_utilization";
const FREEZER_PROCS_PATH: &str = "/dev/freezer/idle_frozen/cgroup.procs";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub cpu_load_pct: i32,
    pub gpu_busy_pct: i32,
    pub board_temp_c: f32,
    pub display_temp_c: f32,
    pub active_sconfig: i32,
    pub frozen_procs: i32,
    pub touch_ioctl_ok: bool,
    pub hal_version: String,
}

static BOARD_THERMAL_ZONE_PATH: OnceLock<Option<String>> = OnceLock::new();
static LAST_COLOROS_PROFILE: Mutex<Option<String>> = Mutex::new(None);
static LAST_REFRESH_MODE: Mutex<Option<String>> = Mutex::new(None);

fn write_node(path: &str, value: &str) {
    let _ = fs::write(path, value);
}

fn write_atomic(path: &str, content: &str) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)
}

fn read_int_from_node(path: &str) -> Option<i32> {
    let raw = fs::read_to_string(path).ok()?;
    raw.split(|c: char| !c.is_ascii_digit() && c != '-')
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse::<i32>().ok())
}

fn parse_temp_c(raw_val: Option<i32>) -> f32 {
    match raw_val {
        Some(v) if v > 1000 => (v as f32) / 1000.0,
        Some(v) if v > 100 => (v as f32) / 10.0,
        Some(v) if v > 0 => v as f32,
        _ => 0.0,
    }
}

fn resolve_board_thermal_zone() -> Option<String> {
    let preferred = ["quiet_therm", "xo-therm", "battery"];
    let entries = fs::read_dir("/sys/class/thermal").ok()?;
    let mut found: Vec<(usize, String)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if !s.starts_with("thermal_zone") {
            continue;
        }
        let zpath = entry.path();
        let Ok(ztype) = fs::read_to_string(zpath.join("type")) else {
            continue;
        };
        let ztype = ztype.trim();
        if let Some(rank) = preferred.iter().position(|&t| t == ztype) {
            if let Some(p) = zpath.join("temp").to_str() {
                found.push((rank, p.to_string()));
            }
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    for (_, path) in found {
        let t = parse_temp_c(read_int_from_node(&path));
        if t > 5.0 && t < 120.0 {
            return Some(path);
        }
    }
    None
}

fn read_board_temp_c() -> f32 {
    let direct = parse_temp_c(read_int_from_node(BOARD_TEMP_PATH));
    if direct > 5.0 && direct < 120.0 {
        return direct;
    }
    if let Some(path) = BOARD_THERMAL_ZONE_PATH.get_or_init(resolve_board_thermal_zone) {
        let t = parse_temp_c(read_int_from_node(path));
        if t > 5.0 && t < 120.0 {
            return t;
        }
    }
    0.0
}

/// CPU load from /proc/stat deltas (no vendor node on MT6897).
fn read_cpu_load_pct() -> i32 {
    static PREV: Mutex<(u64, u64)> = Mutex::new((0, 0));
    let Ok(stat) = fs::read_to_string("/proc/stat") else {
        return 0;
    };
    let v: Vec<u64> = stat
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|x| x.parse().ok())
        .collect();
    if v.len() < 5 {
        return 0;
    }
    let total: u64 = v.iter().sum();
    let idle = v[3] + v[4];
    let Ok(mut prev) = PREV.lock() else { return 0 };
    let dt = total.saturating_sub(prev.0);
    let di = idle.saturating_sub(prev.1);
    *prev = (total, idle);
    if dt == 0 {
        0
    } else {
        (100 * dt.saturating_sub(di) / dt) as i32
    }
}

pub fn read_telemetry(touch: &TouchDriver) -> TelemetrySnapshot {
    let cpu_load_pct = read_cpu_load_pct().clamp(0, 100);
    let gpu_busy_pct = read_int_from_node(GPU_BUSY_PATH)
        .unwrap_or(0)
        .clamp(0, 100);
    let board_temp_c = read_board_temp_c();
    let display_temp_c = parse_temp_c(read_int_from_node(DISPLAY_TEMP_PATH));
    let active_sconfig = read_int_from_node(SCONFIG_PATH).unwrap_or(0);
    let frozen_procs = fs::read_to_string(FREEZER_PROCS_PATH)
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count() as i32)
        .unwrap_or(0);

    TelemetrySnapshot {
        cpu_load_pct,
        gpu_busy_pct,
        board_temp_c,
        display_temp_c,
        active_sconfig,
        frozen_procs,
        touch_ioctl_ok: touch.is_available(),
        hal_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

pub fn apply_touch_json(touch: &TouchDriver, state_val: &serde_json::Value) {
    let Some(t) = state_val.get("touch") else {
        return;
    };
    let dt2w = t
        .get("double_tap_to_wake")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let edge_en = t
        .get("edge_filter_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let edge_lvl = t
        .get("edge_filter_level")
        .and_then(|v| v.as_str())
        .unwrap_or("medium");
    let aim_en = t
        .get("touch_aim_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let aim_str = t
        .get("touch_aim_strength")
        .and_then(|v| v.as_i64())
        .unwrap_or(55) as i32;
    let game_en = t
        .get("touch_game_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let active_en = t
        .get("touch_active_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let expert_en = t
        .get("touch_expert_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let expert_sens = t
        .get("expert_sensitivity")
        .and_then(|v| v.as_i64())
        .unwrap_or(3) as i32;
    let tolerance = t
        .get("touch_tolerance")
        .and_then(|v| v.as_i64())
        .unwrap_or(3) as i32;
    let tap_mode = t
        .get("tap_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("standard");

    let _ = touch.set_mode(MODE_DOUBLETAP, i32::from(dt2w));
    let _ = touch.set_mode(MODE_GAME, i32::from(game_en));

    let edge_val = if !edge_en {
        0
    } else {
        match edge_lvl {
            "off" => 0,
            "narrow" => 1,
            "medium" => 2,
            "wide" => 3,
            "gaming_lock" => 4,
            _ => 2,
        }
    };
    let _ = touch.set_mode(MODE_EDGE_FILTER, edge_val);

    let aim_val = if aim_en {
        ((aim_str.clamp(1, 100) + 19) / 20).clamp(1, 5)
    } else {
        0
    };
    let _ = touch.set_mode(MODE_AIM_SENSITIVITY, aim_val);

    let tap_val = match tap_mode {
        "standard" => 0,
        "single_tap" => 1,
        "fast_tap" => 2,
        "precision" => 3,
        _ => 0,
    };
    let _ = touch.set_mode(MODE_TAP_SENSITIVITY, tap_val);
    let _ = touch.set_mode(MODE_UP_THRESHOLD, expert_sens.clamp(1, 5));
    let _ = touch.set_mode(MODE_TOLERANCE, tolerance.clamp(0, 10));

    let _ = (active_en, expert_en, touch::TOUCH_PATH);
}

// MT6897 (degas): GPU is driven by MediaTek GED, clocks are selected by OPP index
// (0 = fastest). devfreq uses a "dummy" governor, so min/max_freq writes are useless.
const GED_FLOOR_PATH: &str = "/sys/kernel/ged/hal/custom_boost_gpu_freq";
const GED_LEVEL_COUNT_PATH: &str = "/sys/kernel/ged/hal/total_gpu_freq_level_count";
const GPU_OPP_TABLE_PATH: &str = "/proc/gpufreqv2/gpu_working_opp_table";
const GPU_LOCK_FLOOR_KHZ: u32 = 700_000;
static GPU_FLOOR_ACTIVE: Mutex<bool> = Mutex::new(false);

/// Index of the first OPP at or below `GPU_LOCK_FLOOR_KHZ`.
fn gpu_floor_index() -> Option<usize> {
    let table = fs::read_to_string(GPU_OPP_TABLE_PATH).ok()?;
    table.lines().find_map(|line| {
        let (idx, rest) = line.trim().strip_prefix('[')?.split_once(']')?;
        let freq = rest.split("freq:").nth(1)?.split(',').next()?.trim();
        (freq.parse::<u32>().ok()? <= GPU_LOCK_FLOOR_KHZ)
            .then(|| idx.trim().parse().ok())
            .flatten()
    })
}

fn set_gpu_floor(enable: bool) {
    let Ok(mut active) = GPU_FLOOR_ACTIVE.lock() else {
        return;
    };
    if enable {
        if let Some(idx) = gpu_floor_index() {
            set_locked(GED_FLOOR_PATH, false);
            write_node(GED_FLOOR_PATH, &idx.to_string());
            set_locked(GED_FLOOR_PATH, true);
            *active = true;
        }
    } else if *active {
        set_locked(GED_FLOOR_PATH, false);
        // Only undo our own floor; never touch GED otherwise.
        if let Some(n) = read_int_from_node(GED_LEVEL_COUNT_PATH).filter(|n| *n > 0) {
            write_node(GED_FLOOR_PATH, &(n - 1).to_string());
            *active = false;
        }
    }
}

/// CPU tuning nodes touched by the HAL; their values at HAL start are "stock".
const CPU_NODES: [&str; 7] = [
    "/sys/devices/system/cpu/cpufreq/policy0/sugov_ext/down_rate_limit_us",
    "/sys/devices/system/cpu/cpufreq/policy4/sugov_ext/down_rate_limit_us",
    "/sys/devices/system/cpu/cpufreq/policy7/sugov_ext/down_rate_limit_us",
    "/dev/cpuctl/top-app/cpu.uclamp.min",
    "/dev/cpuctl/top-app/cpu.uclamp.latency_sensitive",
    "/dev/cpuctl/foreground/cpu.uclamp.min",
    "/dev/cpuctl/foreground/cpu.uclamp.latency_sensitive",
];
static STOCK: OnceLock<Vec<Option<String>>> = OnceLock::new();

fn stock_values() -> &'static [Option<String>] {
    STOCK.get_or_init(|| {
        CPU_NODES
            .iter()
            .map(|p| fs::read_to_string(p).ok().map(|s| s.trim().to_string()))
            .collect()
    })
}

/// The vendor perf service resets uclamp within seconds; a read-only node
/// makes its write fail, so one write by the HAL holds.
fn set_locked(path: &str, locked: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if locked { 0o444 } else { 0o644 };
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

static BOOSTED: AtomicBool = AtomicBool::new(false);

fn apply_cpu(profile: &str, cpu_boost: bool, screen_on: bool) {
    // Unlock first so every change starts from a writable node.
    for path in &CPU_NODES[3..] {
        set_locked(path, false);
    }
    let stock = stock_values();
    // (governor down-rate hold us, top-app uclamp.min, foreground uclamp.min)
    let boost = match (profile, cpu_boost) {
        ("pro_gamer", _) => Some(("20000", "45", "25")),
        ("performance", _) => Some(("12000", "35", "15")),
        ("battery", false) => None,
        (_, true) => Some(("4000", "25", "15")),
        _ => None,
    };
    match boost.filter(|_| screen_on) {
        Some((hold, top, fg)) => {
            BOOSTED.store(true, Ordering::Relaxed);
            for path in &CPU_NODES[..3] {
                write_node(path, hold);
            }
            write_node(CPU_NODES[3], top);
            write_node(CPU_NODES[4], "1");
            write_node(CPU_NODES[5], fg);
            write_node(CPU_NODES[6], "1");
            for path in &CPU_NODES[3..] {
                set_locked(path, true);
            }
        }
        None => {
            for (path, value) in CPU_NODES[..3].iter().zip(stock) {
                if let Some(value) = value {
                    write_node(path, value);
                }
            }
            // Only undo our own boost; otherwise the system manages uclamp.
            if BOOSTED.swap(false, Ordering::Relaxed) {
                for path in &CPU_NODES[3..] {
                    write_node(path, "0");
                }
            }
        }
    }
}

fn put_setting(ns: &str, key: &str, val: &str) -> bool {
    Command::new("/system/bin/cmd")
        .args(["settings", "put", ns, key, val])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn delete_setting(ns: &str, key: &str) {
    let _ = Command::new("/system/bin/cmd")
        .args(["settings", "delete", ns, key])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn set_power_save_mode(enable: bool) -> bool {
    Command::new("/system/bin/cmd")
        .args(["power", "set-mode", if enable { "1" } else { "0" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn apply_coloros_power_mode_now(profile: &str) -> bool {
    let _ = put_setting("system", "high_performance_mode_on_when_shutdown", "0");
    match profile {
        "battery" => {
            let a = put_setting("system", "high_performance_mode_on", "0");
            let b = put_setting("system", "gt_mode_state_setting", "0");
            let c = set_power_save_mode(true);
            let d = put_setting("global", "low_power", "1");
            a && b && c && d
        }
        "performance" => {
            let a = set_power_save_mode(false);
            let b = put_setting("global", "low_power", "0");
            let c = put_setting("system", "gt_mode_state_setting", "0");
            let d = put_setting("system", "high_performance_mode_on", "1");
            a && b && c && d
        }
        "pro_gamer" => {
            let a = set_power_save_mode(false);
            let b = put_setting("global", "low_power", "0");
            let c = put_setting("system", "high_performance_mode_on", "1");
            let d = put_setting("system", "gt_mode_state_setting", "1");
            a && b && c && d
        }
        _ => {
            let a = set_power_save_mode(false);
            let b = put_setting("global", "low_power", "0");
            let c = put_setting("system", "high_performance_mode_on", "0");
            let d = put_setting("system", "gt_mode_state_setting", "0");
            a && b && c && d
        }
    }
}

fn sync_coloros_power_mode(profile: &str) {
    if let Ok(last) = LAST_COLOROS_PROFILE.lock() {
        if last.as_deref() == Some(profile) {
            return;
        }
    }
    if apply_coloros_power_mode_now(profile) {
        if let Ok(mut last) = LAST_COLOROS_PROFILE.lock() {
            *last = Some(profile.to_string());
        }
    }
}

pub fn sync_coloros_power_mode_force(profile: &str) -> bool {
    let ok = apply_coloros_power_mode_now(profile);
    if ok {
        if let Ok(mut last) = LAST_COLOROS_PROFILE.lock() {
            *last = Some(profile.to_string());
        }
    }
    ok
}

/// SurfaceFlinger mode index for `fps`: DisplayManager ids are 1-based.
fn sf_mode_index(dump: &str, fps: u32) -> Option<u32> {
    dump.split("id=").skip(1).find_map(|entry| {
        let id: u32 = entry.split(',').next()?.trim().parse().ok()?;
        let rest = entry.split("fps=").nth(1)?;
        let end = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let hz: f32 = rest[..end].parse().ok()?;
        (hz.round() as u32 == fps).then(|| id.checked_sub(1)).flatten()
    })
}

/// ColorOS ignores min/peak settings for 90/144 Hz, so pin the panel mode in
/// SurfaceFlinger. There is no release call: "auto" returns after a reboot.
fn force_display_mode(mode: &str) {
    let Some(fps) = mode.strip_prefix("hz").and_then(|v| v.parse::<u32>().ok()) else {
        return;
    };
    pin_fps(fps);
}

pub fn pin_fps(fps: u32) {
    // The mode list is fixed for a panel, so read it once to keep wake-up quick.
    static MODES: OnceLock<String> = OnceLock::new();
    let cached = MODES.get().cloned().or_else(|| {
        let out = Command::new("/system/bin/dumpsys").arg("display").output().ok()?;
        let dump = String::from_utf8_lossy(&out.stdout).into_owned();
        sf_mode_index(&dump, 60)?;
        Some(MODES.get_or_init(|| dump).clone())
    });
    let Some(index) = cached.and_then(|dump| sf_mode_index(&dump, fps)) else {
        return;
    };
    let _ = Command::new("/system/bin/service")
        .args(["call", "SurfaceFlinger", "1035", "i32", &index.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn gpu_busy_pct() -> i32 {
    read_int_from_node(GPU_BUSY_PATH).unwrap_or(0)
}

/// Re-applies the saved refresh rate once the system has finished booting.
pub fn reapply_refresh_rate(state_val: &serde_json::Value) {
    if let Some(mode) = state_val
        .get("profiler")
        .and_then(|p| p.get("refresh_rate_mode"))
        .and_then(|v| v.as_str())
    {
        force_display_mode(mode);
    }
}

fn apply_refresh_rate(mode: &str, idle_fps_enabled: bool) {
    let key_state = format!("{mode}:{idle_fps_enabled}");
    if let Ok(mut last) = LAST_REFRESH_MODE.lock() {
        if last.as_deref() == Some(key_state.as_str()) {
            return;
        }
        *last = Some(key_state);
    }
    match mode {
        "hz60" => {
            put_setting("secure", "oplus_customize_screen_refresh_rate", "2");
            put_setting("system", "min_refresh_rate", "60.0");
            put_setting("system", "peak_refresh_rate", "60.0");
        }
        "hz90" => {
            put_setting("secure", "oplus_customize_screen_refresh_rate", "3");
            put_setting("system", "min_refresh_rate", "90.0");
            put_setting("system", "peak_refresh_rate", "90.0");
        }
        "hz144" => {
            put_setting("secure", "oplus_customize_screen_refresh_rate", "0");
            put_setting("system", "min_refresh_rate", "144.0");
            put_setting("system", "peak_refresh_rate", "144.0");
        }
        "hz120" => {
            // Exact b88dc9a gold pipeline: oplus_rr=0, min_refresh_rate=null (28.3ms ColorOS
            // pipelined 120fps choreographer -> 0.00% ring jank), peak_refresh_rate=120.0.
            put_setting("secure", "oplus_customize_screen_refresh_rate", "0");
            delete_setting("system", "min_refresh_rate");
            put_setting("system", "peak_refresh_rate", "120.0");
        }
        _ => {
            put_setting("secure", "oplus_customize_screen_refresh_rate", "0");
            delete_setting("system", "min_refresh_rate");
            put_setting("system", "peak_refresh_rate", "144.0");
        }
    }
    force_display_mode(mode);
}

/// Applies screen-state-aware GPU floor & CPU boost. Charging is deliberately
/// left to the vendor stack: degas node semantics differ from peridot and
/// writing them would bypass thermal charge throttling.
pub fn apply_screen_dependent(state_val: &serde_json::Value, screen_on: bool) {
    let Some(p) = state_val.get("profiler") else {
        return;
    };
    let profile = p
        .get("profile")
        .and_then(|v| v.as_str())
        .unwrap_or("balanced");
    let flag = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    set_gpu_floor(flag("gpu_freq_lock_enabled") && screen_on);
    apply_charging(state_val, screen_on);
    apply_cpu(profile, flag("cpu_boost_enabled"), screen_on);
}

const CHARGE_DIR: &str = "/data/adb/kave_charge";
/// Mode for charge.sh. With "Apply When = Screen Off", 33W and MAX are
/// held at 18W while the screen is on.
fn charge_mode(speed: &str, scope: &str, screen_on: bool) -> &'static str {
    let mode = match speed {
        "18w" | "slow_18w" => "w18",
        "33w" | "normal_33w" => "w33",
        "max" | "fast_67w" | "max_90w" => "max",
        _ => "auto",
    };
    if screen_on && scope == "screen_off" && matches!(mode, "w33" | "max") {
        "w18"
    } else {
        mode
    }
}

/// charge.sh owns the charging nodes and the battery temperature guard;
/// the HAL only tells it which mode the user wants.
fn apply_charging(state_val: &serde_json::Value, screen_on: bool) {
    let p = &state_val["profiler"];
    let mode = charge_mode(
        p["charging_speed"].as_str().unwrap_or("auto"),
        p["charging_speed_scope"].as_str().unwrap_or("screen_off"),
        screen_on,
    );
    let _ = fs::create_dir_all(CHARGE_DIR);
    let _ = fs::write(format!("{CHARGE_DIR}/mode"), mode);
}

pub fn apply_profiler_json(state_val: &serde_json::Value) {
    let Some(p) = state_val.get("profiler") else {
        return;
    };
    let profile = p
        .get("profile")
        .and_then(|v| v.as_str())
        .unwrap_or("balanced");
    let idle_fps_enabled = p
        .get("idle_fps_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let idle_fps_timeout_ms = p
        .get("idle_fps_timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(1500)
        .clamp(500, 30000);
    let refresh_rate_mode = p
        .get("refresh_rate_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("auto");

    // 1. Sync ColorOS native power mode (triggers kave-thermalized ColorOsModeWatcher!)
    sync_coloros_power_mode(profile);

    // 2. Refresh Rate Lock
    apply_refresh_rate(refresh_rate_mode, idle_fps_enabled);

    // 3. Screen-aware GPU floor & CPU boost
    apply_screen_dependent(state_val, crate::display_mon::is_screen_on());

    // 5. Write runtime config atomically for kave-thermalized (idle_fps.rs watches via inotify!)
    let _ = fs::create_dir_all(STATE_DIR);
    let _ = write_atomic(
        IDLE_FPS_CONF,
        &format!(
            "enabled={}\ntimeout_ms={}\nrefresh_rate={}\n",
            u8::from(idle_fps_enabled),
            idle_fps_timeout_ms,
            refresh_rate_mode
        ),
    );
    let _ = FREEZER_CONF;
}

pub fn read_freezer_whitelist() -> String {
    fs::read_to_string(FREEZER_WHITELIST_PATH).unwrap_or_default()
}

pub fn write_freezer_whitelist(entries: &str) -> i32 {
    if let Some(parent) = Path::new(FREEZER_WHITELIST_PATH).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if write_atomic(FREEZER_WHITELIST_PATH, entries).is_ok() {
        0
    } else {
        -1
    }
}

pub fn persist_state(json: &str) {
    let _ = fs::create_dir_all(STATE_DIR);
    let _ = write_atomic(STATE_FILE, json);
}

pub fn load_persisted_state() -> Option<String> {
    fs::read_to_string(STATE_FILE).ok()
}
