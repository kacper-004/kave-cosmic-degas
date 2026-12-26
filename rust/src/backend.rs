use std::ffi::{CStr, CString, c_char, c_void};
use std::fs;
use std::ptr;
use std::sync::OnceLock;

use crate::state::{
    CosmicAction, CosmicState, TelemetrySnapshot,
};

const HAL_SERVICE_NAME: &str = "vendor.hoshikv.cosmic.ICosmic/default";
const HAL_DESCRIPTOR: &str = "vendor.hoshikv.cosmic.ICosmic";
const TX_GET_STATE_JSON: u32 = 1;
const TX_APPLY_ACTION_JSON: u32 = 2;
const TX_GET_TELEMETRY_JSON: u32 = 3;
const STATUS_OK: i32 = 0;

#[repr(C)]
struct AIBinder {
    _private: [u8; 0],
}
#[repr(C)]
struct AIBinder_Class {
    _private: [u8; 0],
}
#[repr(C)]
struct AParcel {
    _private: [u8; 0],
}

type OnCreate = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type OnDestroy = unsafe extern "C" fn(*mut c_void);
type OnTransact = unsafe extern "C" fn(*mut AIBinder, u32, *const AParcel, *mut AParcel) -> i32;
type StringAllocator = unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool;

unsafe extern "C" fn dummy_on_create(_args: *mut c_void) -> *mut c_void {
    ptr::null_mut()
}
unsafe extern "C" fn dummy_on_destroy(_user: *mut c_void) {}
unsafe extern "C" fn dummy_on_transact(
    _b: *mut AIBinder,
    _c: u32,
    _d: *const AParcel,
    _r: *mut AParcel,
) -> i32 {
    -22
}

struct BinderClientApi {
    check_service: unsafe extern "C" fn(*const c_char) -> *mut AIBinder,
    class_define: unsafe extern "C" fn(*const c_char, OnCreate, OnDestroy, OnTransact) -> *mut AIBinder_Class,
    associate_class: unsafe extern "C" fn(*mut AIBinder, *const AIBinder_Class) -> bool,
    dec_strong: unsafe extern "C" fn(*mut AIBinder),
    prepare_tx: unsafe extern "C" fn(*mut AIBinder, *mut *mut AParcel) -> i32,
    transact: unsafe extern "C" fn(*mut AIBinder, u32, *mut *mut AParcel, *mut *mut AParcel, u32) -> i32,
    parcel_delete: unsafe extern "C" fn(*mut AParcel),
    write_str: unsafe extern "C" fn(*mut AParcel, *const c_char, i32) -> i32,
    read_i32: unsafe extern "C" fn(*const AParcel, *mut i32) -> i32,
    read_str: unsafe extern "C" fn(*const AParcel, *mut c_void, StringAllocator) -> i32,
    client_class: *mut AIBinder_Class,
}

unsafe impl Send for BinderClientApi {}
unsafe impl Sync for BinderClientApi {}

static BINDER_API: OnceLock<Option<BinderClientApi>> = OnceLock::new();

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&p) })
    }
}

fn binder_api() -> Option<&'static BinderClientApi> {
    BINDER_API
        .get_or_init(|| unsafe {
            let handle = libc::dlopen(c"libbinder_ndk.so".as_ptr(), 2);
            if handle.is_null() {
                return None;
            }
            let class_define: unsafe extern "C" fn(
                *const c_char,
                OnCreate,
                OnDestroy,
                OnTransact,
            ) -> *mut AIBinder_Class = load_sym(handle, c"AIBinder_Class_define")?;
            let desc = CString::new(HAL_DESCRIPTOR).ok()?;
            let client_class = class_define(
                desc.as_ptr(),
                dummy_on_create,
                dummy_on_destroy,
                dummy_on_transact,
            );
            if client_class.is_null() {
                return None;
            }
            Some(BinderClientApi {
                check_service: load_sym(handle, c"AServiceManager_checkService")?,
                class_define,
                associate_class: load_sym(handle, c"AIBinder_associateClass")?,
                dec_strong: load_sym(handle, c"AIBinder_decStrong")?,
                prepare_tx: load_sym(handle, c"AIBinder_prepareTransaction")?,
                transact: load_sym(handle, c"AIBinder_transact")?,
                parcel_delete: load_sym(handle, c"AParcel_delete")?,
                write_str: load_sym(handle, c"AParcel_writeString")?,
                read_i32: load_sym(handle, c"AParcel_readInt32")?,
                read_str: load_sym(handle, c"AParcel_readString")?,
                client_class,
            })
        })
        .as_ref()
}

unsafe extern "C" fn vec_allocator(
    data: *mut c_void,
    length: i32,
    out_buf: *mut *mut c_char,
) -> bool {
    if data.is_null() || out_buf.is_null() || length < 0 {
        return false;
    }
    let vec = unsafe { &mut *(data as *mut Vec<u8>) };
    vec.resize(length as usize, 0);
    unsafe {
        *out_buf = vec.as_mut_ptr() as *mut c_char;
    }
    true
}

fn hal_transact_string(code: u32, payload: Option<&str>) -> Option<String> {
    let api = binder_api()?;
    let svc = CString::new(HAL_SERVICE_NAME).ok()?;
    let binder = unsafe { (api.check_service)(svc.as_ptr()) };
    if binder.is_null() {
        return None;
    }
    let _ = api.class_define;
    if !unsafe { (api.associate_class)(binder, api.client_class) } {
        unsafe { (api.dec_strong)(binder) };
        return None;
    }

    let mut in_parcel: *mut AParcel = ptr::null_mut();
    let mut out_parcel: *mut AParcel = ptr::null_mut();

    let rc = unsafe { (api.prepare_tx)(binder, &mut in_parcel) };
    if rc != STATUS_OK || in_parcel.is_null() {
        unsafe { (api.dec_strong)(binder) };
        return None;
    }

    if let Some(s) = payload {
        let wrc = unsafe { (api.write_str)(in_parcel, s.as_ptr() as *const c_char, s.len() as i32) };
        if wrc != STATUS_OK {
            unsafe {
                (api.parcel_delete)(in_parcel);
                (api.dec_strong)(binder);
            }
            return None;
        }
    }

    let trc = unsafe { (api.transact)(binder, code, &mut in_parcel, &mut out_parcel, 0) };
    unsafe { (api.dec_strong)(binder) };

    if trc != STATUS_OK || out_parcel.is_null() {
        if !out_parcel.is_null() {
            unsafe { (api.parcel_delete)(out_parcel) };
        }
        return None;
    }

    let mut status: i32 = -1;
    let src = unsafe { (api.read_i32)(out_parcel, &mut status) };
    if src != STATUS_OK || status != 0 {
        unsafe { (api.parcel_delete)(out_parcel) };
        return None;
    }

    let mut buf: Vec<u8> = Vec::new();
    let rrc = unsafe {
        (api.read_str)(
            out_parcel,
            &mut buf as *mut Vec<u8> as *mut c_void,
            vec_allocator,
        )
    };
    unsafe { (api.parcel_delete)(out_parcel) };
    if rrc != STATUS_OK {
        return None;
    }
    if buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}

fn read_int_from_node(path: &str) -> Option<i32> {
    let raw = fs::read_to_string(path).ok()?;
    raw.split(|c: char| !c.is_ascii_digit() && c != '-')
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse::<i32>().ok())
}

fn parse_temp_c(raw: Option<i32>) -> f32 {
    match raw {
        Some(v) if v > 1000 => (v as f32) / 1000.0,
        Some(v) if v > 100 => (v as f32) / 10.0,
        Some(v) if v > 0 => v as f32,
        _ => 0.0,
    }
}

fn find_thermal_zone_temp(preferred_types: &[&str]) -> f32 {
    let Ok(entries) = fs::read_dir("/sys/class/thermal") else {
        return 0.0;
    };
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
        if let Some(rank) = preferred_types.iter().position(|&t| t == ztype) {
            if let Some(p) = zpath.join("temp").to_str() {
                found.push((rank, p.to_string()));
            }
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    for (_, path) in found {
        let t = parse_temp_c(read_int_from_node(&path));
        if t > 5.0 && t < 120.0 {
            return t;
        }
    }
    0.0
}

fn read_board_temp_c() -> f32 {
    let direct = parse_temp_c(read_int_from_node(
        "/sys/class/thermal/thermal_message/board_sensor_temp",
    ));
    if direct > 5.0 && direct < 120.0 {
        return direct;
    }
    find_thermal_zone_temp(&["quiet_therm", "xo-therm", "battery"])
}

pub trait HardwareBackend: Send + Sync {
    fn detect_mode(&self) -> &'static str;
    fn load_initial(&self) -> Option<CosmicState>;
    fn sync(&self, state: &CosmicState, _action: &CosmicAction) -> &'static str;
    fn read_telemetry(&self) -> TelemetrySnapshot;
}

pub struct CosmicHardwareBackend;

impl HardwareBackend for CosmicHardwareBackend {
    fn detect_mode(&self) -> &'static str {
        if hal_transact_string(TX_GET_STATE_JSON, None).is_some() {
            return "aidl_hal";
        }
        "simulated_stub"
    }

    fn load_initial(&self) -> Option<CosmicState> {
        let raw = hal_transact_string(TX_GET_STATE_JSON, None)?;
        serde_json::from_str::<CosmicState>(&raw).ok()
    }

    fn sync(&self, state: &CosmicState, _action: &CosmicAction) -> &'static str {
        if let Ok(json) = serde_json::to_string(state) {
            if hal_transact_string(TX_APPLY_ACTION_JSON, Some(&json)).is_some() {
                return "aidl_hal";
            }
        }
        "simulated_stub"
    }

    fn read_telemetry(&self) -> TelemetrySnapshot {
        if let Some(raw) = hal_transact_string(TX_GET_TELEMETRY_JSON, None) {
            if let Ok(mut parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(obj) = parsed.as_object_mut() {
                    obj.insert("hal_connected".to_string(), serde_json::Value::Bool(true));
                }
                if let Ok(snap) = serde_json::from_value::<TelemetrySnapshot>(parsed) {
                    return snap;
                }
            }
        }

        // Direct read-only fallback (works without root on /dev/urcc_cpu_loading & sysfs)
        TelemetrySnapshot {
            cpu_load_pct: read_int_from_node("/dev/urcc_cpu_loading")
                .unwrap_or(0)
                .clamp(0, 100),
            gpu_busy_pct: read_int_from_node("/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage")
                .unwrap_or(0)
                .clamp(0, 100),
            board_temp_c: read_board_temp_c(),
            display_temp_c: parse_temp_c(read_int_from_node(
                "/sys/class/thermal/thermal_message/display_therm_temp",
            )),
            active_sconfig: read_int_from_node("/sys/class/thermal/thermal_message/sconfig")
                .unwrap_or(0),
            frozen_procs: 0,
            touch_ioctl_ok: false,
            hal_connected: false,
            hal_version: "direct".to_string(),
        }
    }
}
