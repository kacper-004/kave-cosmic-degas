use std::ffi::{CStr, CString, c_char, c_void};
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

        // No HAL: the app itself is not allowed to read these sysfs nodes.
        TelemetrySnapshot {
            cpu_load_pct: 0,
            gpu_busy_pct: 0,
            board_temp_c: 0.0,
            display_temp_c: 0.0,
            active_sconfig: 0,
            frozen_procs: 0,
            touch_ioctl_ok: false,
            hal_connected: false,
            hal_version: "direct".to_string(),
        }
    }
}
