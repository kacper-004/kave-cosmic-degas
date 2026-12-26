//! Charging limits (18 W / 33 W / MAX) with a battery temperature guard, and
//! "cooling while charging", which also tones down boost and refresh rate.
//! Kave Thermal steps boost and refresh rate down as the battery warms up. It
//! only ever adds limits on top of the system's own thermal protection.
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

/// 0.1 C. From here on the system charging policy takes over again.
const GUARD: i64 = 440;
const GUARD_RESUME: i64 = 410;
/// 0.1 C. With cooling enabled, MAX drops to 33 W from here.
const WARM: i64 = 400;
const WARM_RESUME: i64 = 380;
const MAX_UA: i64 = 22_000_000;

static MODE: Mutex<String> = Mutex::new(String::new());
static COOLING_ENABLED: AtomicBool = AtomicBool::new(true);
static COOLING: AtomicBool = AtomicBool::new(false);
static LEVEL: AtomicU8 = AtomicU8::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

pub fn configure(mode: &str, cooling_enabled: bool) {
    if let Ok(mut m) = MODE.lock() {
        *m = mode.to_string();
    }
    COOLING_ENABLED.store(cooling_enabled, Ordering::Relaxed);
}

/// True while a charger is connected and cooling is switched on.
pub fn cooling() -> bool {
    COOLING.load(Ordering::Relaxed)
}

/// Thermal level from battery temperature (0.1 C): 0 normal, 1 warm, 2 hot.
/// Stepping back down needs 2 C of margin, so it does not flap.
fn next_level(current: u8, temp: Option<i64>) -> u8 {
    match temp {
        None => current,
        Some(t) if t >= 500 => 2,
        Some(t) if current == 2 && t > 480 => 2,
        Some(t) if t >= 470 => 1,
        Some(t) if current >= 1 && t > 450 => 1,
        Some(_) => 0,
    }
}

/// CPU and GPU boost is only allowed while cool and not cooling on the charger.
pub fn boost_allowed() -> bool {
    !cooling() && LEVEL.load(Ordering::Relaxed) == 0
}

/// Highest refresh rate allowed right now.
pub fn max_fps() -> u32 {
    match LEVEL.load(Ordering::Relaxed) {
        2 => 90,
        1 => 120,
        _ if cooling() => 120,
        _ => 144,
    }
}

struct Charger {
    supply: PathBuf,
    /// Current limit from before we took over; `None` while the system is in charge.
    original: Option<String>,
    limit_ma: Option<i64>,
    last_mode: String,
    hot: bool,
    warm: bool,
}

impl Charger {
    fn new(supply: impl Into<PathBuf>) -> Self {
        Self {
            supply: supply.into(),
            original: None,
            limit_ma: None,
            last_mode: String::new(),
            hot: false,
            warm: false,
        }
    }

    fn read(&self, node: &str) -> Option<String> {
        fs::read_to_string(self.supply.join(node)).ok().map(|s| s.trim().to_string())
    }

    fn number(&self, node: &str) -> Option<i64> {
        self.read(node)?.parse().ok()
    }

    fn write(&self, node: &str, value: &str) {
        let path = self.supply.join(node);
        if path.exists() {
            let _ = fs::write(path, value);
        }
    }

    fn plugged(&self) -> bool {
        self.read("usb/online").as_deref() == Some("1")
            || self.read("battery/status").as_deref() == Some("Charging")
    }

    fn release(&mut self) {
        if let Some(original) = self.original.take() {
            self.write("battery/constant_charge_current", &original);
            self.write("usb/thermal_remove", "0");
            self.limit_ma = None;
        }
    }

    fn take_over(&mut self, limit_ua: i64) {
        if self.original.is_none() {
            self.original = self.read("battery/constant_charge_current");
        }
        self.write("usb/thermal_remove", "1");
        self.write("battery/charge_control_limit", "0");
        self.write("battery/constant_charge_current", &limit_ua.to_string());
    }

    /// Adjusts the current limit until the battery takes about `target_mw`.
    fn regulate(&mut self, target_mw: i64) {
        let uv = self.number("battery/voltage_now").unwrap_or(4_000_000);
        let mv = if uv / 1000 < 3000 { 4000 } else { uv / 1000 };
        let ua = self.number("battery/current_now").unwrap_or(0).saturating_abs();
        let power_mw = ua / 1000 * mv / 1000;
        let charging = self.read("battery/status").as_deref() == Some("Charging");
        let next = match self.limit_ma {
            None => target_mw * 1000 / mv,
            Some(l) if charging && power_mw > 500 => {
                (l * target_mw / power_mw).clamp(l * 70 / 100, l * 130 / 100)
            }
            Some(l) => l,
        };
        let next = next.min(target_mw * 6 / 7).min(MAX_UA / 1000).max(1000);
        self.limit_ma = Some(next);
        self.take_over(next * 1000);
    }

    /// One control step. Returns the mode actually applied.
    fn step(&mut self, mode: &str, cooling: bool) -> &'static str {
        // A missing temperature reading counts as overheating.
        match self.number("battery/temp") {
            None => (self.hot, self.warm) = (true, true),
            Some(t) => {
                if t >= GUARD {
                    self.hot = true;
                } else if t <= GUARD_RESUME {
                    self.hot = false;
                }
                if t >= WARM {
                    self.warm = true;
                } else if t <= WARM_RESUME {
                    self.warm = false;
                }
            }
        }
        let effective = match mode {
            _ if self.hot => "auto",
            "max" if cooling && self.warm => "w33",
            "max" => "max",
            "w33" => "w33",
            "w18" => "w18",
            _ => "auto",
        };
        if effective != self.last_mode {
            self.limit_ma = None;
            self.last_mode = effective.to_string();
        }
        match effective {
            "w18" => self.regulate(18_000),
            "w33" => self.regulate(33_000),
            "max" => self.take_over(MAX_UA),
            _ => self.release(),
        }
        effective
    }
}

extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// Runs the charging loop. `on_cooling_change` fires when cooling starts or ends.
pub fn spawn<F: Fn() + Send + 'static>(on_cooling_change: F) {
    let kpcore = std::path::Path::new("/data/adb/modules/chargectl");
    let other_controller = kpcore.is_dir() && !kpcore.join("disable").exists();
    if other_controller {
        eprintln!("charge: KPCore is enabled, leaving charging to it");
    }
    let handler = stop as extern "C" fn(libc::c_int) as libc::sighandler_t;
    unsafe {
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
    std::thread::spawn(move || {
        let mut charger = Charger::new("/sys/class/power_supply");
        if !other_controller {
            // Undo anything a killed instance may have left behind.
            charger.write("usb/thermal_remove", "0");
        }
        let _ = fs::create_dir_all("/data/adb/kave_charge");
        loop {
            let plugged = charger.plugged();
            let cool = plugged && COOLING_ENABLED.load(Ordering::Relaxed);
            let level = next_level(LEVEL.load(Ordering::Relaxed), charger.number("battery/temp"));
            let cooling_changed = COOLING.swap(cool, Ordering::Relaxed) != cool;
            if LEVEL.swap(level, Ordering::Relaxed) != level || cooling_changed {
                on_cooling_change();
            }
            let mode = MODE.lock().map(|m| m.clone()).unwrap_or_default();
            let effective = if other_controller { "kpcore" } else { charger.step(&mode, cool) };
            let _ = fs::write(
                "/data/adb/kave_charge/status",
                format!(
                    "mode={mode} effective={effective} cooling={cool} level={level} temp={:?} cc={:?} ccl={:?} bat_ua={:?}\n",
                    charger.number("battery/temp"),
                    charger.number("battery/constant_charge_current"),
                    charger.number("battery/charge_control_limit"),
                    charger.number("battery/current_now"),
                ),
            );
            let idle = !plugged || effective == "auto";
            for _ in 0..if idle { 9 } else { 3 } {
                if STOP.load(Ordering::SeqCst) {
                    charger.release();
                    std::process::exit(0);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(name: &str, temp: &str) -> Charger {
        let dir = std::env::temp_dir().join(format!("kave-charge-{name}-{}", std::process::id()));
        for (node, value) in [
            ("battery/temp", temp),
            ("battery/constant_charge_current", "3000000"),
            ("battery/charge_control_limit", "3"),
            ("battery/status", "Charging"),
            ("battery/voltage_now", "4000000"),
            ("battery/current_now", "1000000"),
            ("usb/thermal_remove", "0"),
        ] {
            let path = dir.join(node);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, value).unwrap();
        }
        Charger::new(dir)
    }

    #[test]
    fn max_takes_over_and_auto_restores() {
        let mut c = fake("max", "350");
        assert_eq!(c.step("max", true), "max");
        assert_eq!(c.read("usb/thermal_remove").unwrap(), "1");
        assert_eq!(c.read("battery/constant_charge_current").unwrap(), "22000000");
        assert_eq!(c.step("auto", true), "auto");
        assert_eq!(c.read("usb/thermal_remove").unwrap(), "0");
        assert_eq!(c.read("battery/constant_charge_current").unwrap(), "3000000");
    }

    #[test]
    fn temperature_limits() {
        let mut c = fake("temp", "405");
        assert_eq!(c.step("max", true), "w33");
        assert_eq!(c.step("max", false), "max");
        c.write("battery/temp", "445");
        assert_eq!(c.step("max", false), "auto");
        assert_eq!(c.read("usb/thermal_remove").unwrap(), "0");
        c.write("battery/temp", "420");
        assert_eq!(c.step("max", false), "auto");
        c.write("battery/temp", "370");
        assert_eq!(c.step("max", true), "max");
    }

    #[test]
    fn thermal_levels_have_hysteresis() {
        let steps = [(350, 0), (469, 0), (470, 1), (455, 1), (450, 0), (500, 2), (485, 2), (480, 1), (370, 0)];
        let mut level = 0;
        for (temp, expected) in steps {
            level = next_level(level, Some(temp));
            assert_eq!(level, expected, "at {temp}");
        }
        assert_eq!(next_level(2, None), 2);
    }

    #[test]
    fn missing_temperature_is_treated_as_hot() {
        let mut c = fake("missing", "");
        assert_eq!(c.step("max", false), "auto");
    }

    #[test]
    fn regulation_stays_within_bounds() {
        let mut c = fake("reg", "300");
        for _ in 0..20 {
            c.step("w18", false);
        }
        let ua: i64 = c.number("battery/constant_charge_current").unwrap();
        assert!((1_000_000..=18_000 * 6 / 7 * 1000).contains(&ua), "{ua}");
    }
}
