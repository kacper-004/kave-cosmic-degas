//! Idle FPS Auto-Drop: pin 60 Hz after a period without touch, restore on touch.
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use crate::{display_mon, runtime, system_ctrl};

/// Input devices flagged INPUT_PROP_DIRECT, i.e. touchscreens.
fn touchscreens() -> Vec<File> {
    let Ok(dir) = fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !name.starts_with("event") {
                return None;
            }
            let props = fs::read_to_string(e.path().join("device/properties")).ok()?;
            let bits = u64::from_str_radix(props.split_whitespace().last()?, 16).ok()?;
            if bits & 2 == 0 {
                return None;
            }
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(format!("/dev/input/{name}"))
                .ok()
        })
        .collect()
}

/// Waits up to `timeout` for input and drains it. True if anything arrived.
fn wait_touch(devices: &mut [File], timeout: Duration) -> bool {
    let mut fds: Vec<libc::pollfd> = devices
        .iter()
        .map(|f| libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 })
        .collect();
    let ms = timeout.as_millis() as libc::c_int;
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) } <= 0 {
        return false;
    }
    let mut buf = [0u8; 4096];
    for device in devices.iter_mut() {
        while matches!(device.read(&mut buf), Ok(n) if n > 0) {}
    }
    true
}

pub fn spawn() {
    std::thread::spawn(|| {
        let mut devices = touchscreens();
        eprintln!("idle-fps: {} touchscreen device(s)", devices.len());
        if devices.is_empty() {
            return;
        }
        let tick = Duration::from_secs(1);
        let mut last_touch = Instant::now();
        let mut dropped = false;
        loop {
            let (enabled, timeout, active) = {
                let Ok(guard) = runtime().lock() else { return };
                let p = &guard.state["profiler"];
                let active = match p["refresh_rate_mode"].as_str() {
                    Some("hz60") => 60,
                    Some("hz90") => 90,
                    Some("hz144") => 144,
                    _ => 120,
                };
                (
                    p["idle_fps_enabled"].as_bool().unwrap_or(false),
                    Duration::from_millis(p["idle_fps_timeout_ms"].as_u64().unwrap_or(1500).max(500)),
                    active,
                )
            };
            if !enabled && !dropped {
                std::thread::sleep(Duration::from_secs(2));
                last_touch = Instant::now();
                continue;
            }
            let wait = if !dropped {
                timeout.saturating_sub(last_touch.elapsed()).clamp(Duration::from_millis(100), tick)
            } else {
                tick
            };
            let touched = wait_touch(&mut devices, wait);
            if touched {
                last_touch = Instant::now();
                if !dropped {
                    // A swipe reports hundreds of times a second; one look is enough.
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            if dropped && (touched || !enabled) {
                system_ctrl::pin_fps(system_ctrl::capped_fps(active));
                dropped = false;
            } else if enabled
                && !dropped
                && active > 60
                && display_mon::is_screen_on()
                && last_touch.elapsed() >= timeout
                && system_ctrl::gpu_busy_pct() < 25
            {
                system_ctrl::pin_fps(60);
                dropped = true;
            }
        }
    });
}
