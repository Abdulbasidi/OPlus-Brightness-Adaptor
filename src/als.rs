#![allow(non_camel_case_types, non_snake_case)]

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use crate::logging::{log_d, log_e};

const ASENSOR_TYPE_LIGHT: c_int = 5;
const ALOOPER_PREPARE_ALLOW_NON_CALLBACKS: c_int = 1;
const ALS_EVENT_RATE_US: i32 = 250_000;
const LUX_DEADBAND_RATIO: f32 = 0.18;
const LUX_DEADBAND_MIN: f32 = 2.0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ASensorEvent {
    pub version: i32,
    pub sensor: i32,
    pub sensor_type: i32,
    pub reserved0: i32,
    pub timestamp: i64,
    pub data: [f32; 16],
    pub flags: u32,
    pub reserved1: [i32; 3],
}

impl Default for ASensorEvent {
    fn default() -> Self {
        Self {
            version: 0,
            sensor: 0,
            sensor_type: 0,
            reserved0: 0,
            timestamp: 0,
            data: [0.0; 16],
            flags: 0,
            reserved1: [0; 3],
        }
    }
}

type FnGetInstance = unsafe extern "C" fn() -> *mut c_void;
type FnGetDefaultSensor = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void;
type FnLooperPrepare = unsafe extern "C" fn(c_int) -> *mut c_void;
type FnLooperPollOnce =
    unsafe extern "C" fn(c_int, *mut c_int, *mut c_int, *mut *mut c_void) -> c_int;
type FnCreateQueue = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    c_int,
    *const c_void,
    *mut c_void,
) -> *mut c_void;
type FnEnableSensor = unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int;
type FnDisableSensor = unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int;
type FnSetEventRate = unsafe extern "C" fn(*mut c_void, *const c_void, i32) -> c_int;
type FnGetEvents = unsafe extern "C" fn(*mut c_void, *mut ASensorEvent, usize) -> isize;
type FnDestroyQueue = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;

struct SensorBridgeApi {
    _handle: *mut c_void,
    get_instance: FnGetInstance,
    get_default_sensor: FnGetDefaultSensor,
    looper_prepare: FnLooperPrepare,
    looper_poll_once: FnLooperPollOnce,
    create_event_queue: FnCreateQueue,
    enable_sensor: FnEnableSensor,
    disable_sensor: FnDisableSensor,
    set_event_rate: FnSetEventRate,
    get_events: FnGetEvents,
    destroy_event_queue: FnDestroyQueue,
}

unsafe fn load_sym<T>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = libc::dlsym(handle, name.as_ptr() as *const c_char);
    if ptr.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&ptr))
    }
}

impl SensorBridgeApi {
    fn load(dbg: bool) -> Option<Self> {
        for path in [
            b"/vendor/lib64/libsensorndkbridge.so\0".as_slice(),
            b"/system/lib64/libsensorndkbridge.so\0".as_slice(),
        ] {
            let handle = unsafe {
                libc::dlopen(
                    path.as_ptr() as *const c_char,
                    libc::RTLD_NOW | libc::RTLD_LOCAL,
                )
            };
            if handle.is_null() {
                continue;
            }
            unsafe {
                let Some(get_instance) = load_sym(handle, b"ASensorManager_getInstance\0") else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(get_default_sensor) =
                    load_sym(handle, b"ASensorManager_getDefaultSensor\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(looper_prepare) = load_sym(handle, b"ALooper_prepare\0") else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(looper_poll_once) = load_sym(handle, b"ALooper_pollOnce\0") else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(create_event_queue) =
                    load_sym(handle, b"ASensorManager_createEventQueue\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(enable_sensor) =
                    load_sym(handle, b"ASensorEventQueue_enableSensor\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(disable_sensor) =
                    load_sym(handle, b"ASensorEventQueue_disableSensor\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(set_event_rate) =
                    load_sym(handle, b"ASensorEventQueue_setEventRate\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(get_events) = load_sym(handle, b"ASensorEventQueue_getEvents\0") else {
                    libc::dlclose(handle);
                    continue;
                };
                let Some(destroy_event_queue) =
                    load_sym(handle, b"ASensorManager_destroyEventQueue\0")
                else {
                    libc::dlclose(handle);
                    continue;
                };
                if dbg {
                    log_d("[DozeALS] Loaded sensor bridge");
                }
                return Some(Self {
                    _handle: handle,
                    get_instance,
                    get_default_sensor,
                    looper_prepare,
                    looper_poll_once,
                    create_event_queue,
                    enable_sensor,
                    disable_sensor,
                    set_event_rate,
                    get_events,
                    destroy_event_queue,
                });
            }
        }
        log_e("[DozeALS] Failed to load libsensorndkbridge.so");
        None
    }
}

pub struct AlsSession {
    api: Option<SensorBridgeApi>,
    mgr: *mut c_void,
    sensor: *const c_void,
    queue: *mut c_void,
    last_lux: Option<f32>,
    init_failed: bool,
}

impl AlsSession {
    pub fn new() -> Self {
        Self {
            api: None,
            mgr: ptr::null_mut(),
            sensor: ptr::null(),
            queue: ptr::null_mut(),
            last_lux: None,
            init_failed: false,
        }
    }

    pub fn last_lux(&self) -> Option<f32> {
        self.last_lux
    }

    pub fn ensure_active(&mut self, dbg: bool) -> bool {
        if !self.queue.is_null() {
            return true;
        }
        if self.init_failed {
            return false;
        }
        if self.api.is_none() {
            self.api = SensorBridgeApi::load(dbg);
            if self.api.is_none() {
                self.init_failed = true;
                return false;
            }
        }
        let api = self.api.as_ref().unwrap();
        unsafe {
            let mgr = (api.get_instance)();
            if mgr.is_null() {
                log_e("[DozeALS] ASensorManager_getInstance returned null");
                self.init_failed = true;
                return false;
            }
            let sensor = (api.get_default_sensor)(mgr, ASENSOR_TYPE_LIGHT);
            if sensor.is_null() {
                log_e("[DozeALS] Default LIGHT sensor not found");
                self.init_failed = true;
                return false;
            }
            let looper = (api.looper_prepare)(ALOOPER_PREPARE_ALLOW_NON_CALLBACKS);
            if looper.is_null() {
                log_e("[DozeALS] ALooper_prepare returned null");
                self.init_failed = true;
                return false;
            }
            let queue = (api.create_event_queue)(mgr, looper, 1, ptr::null(), ptr::null_mut());
            if queue.is_null() {
                log_e("[DozeALS] createEventQueue returned null");
                return false;
            }
            let rc = (api.enable_sensor)(queue, sensor);
            if rc < 0 {
                log_e(&format!("[DozeALS] enableSensor failed: {}", rc));
                (api.destroy_event_queue)(mgr, queue);
                return false;
            }
            let _ = (api.set_event_rate)(queue, sensor, ALS_EVENT_RATE_US);
            self.mgr = mgr;
            self.sensor = sensor;
            self.queue = queue;
            if dbg {
                log_d("[DozeALS] LIGHT sensor enabled for AOD");
            }
            true
        }
    }

    pub fn stop(&mut self, dbg: bool) {
        if let Some(api) = self.api.as_ref() {
            unsafe {
                if !self.queue.is_null() {
                    if !self.sensor.is_null() {
                        (api.disable_sensor)(self.queue, self.sensor);
                    }
                    (api.destroy_event_queue)(self.mgr, self.queue);
                    self.queue = ptr::null_mut();
                    if dbg {
                        log_d("[DozeALS] LIGHT sensor disabled on AOD exit");
                    }
                }
            }
        }
    }

    pub fn poll_lux(&mut self, wait_ms: i32, dbg: bool) -> Option<f32> {
        if !self.ensure_active(dbg) {
            return self.last_lux;
        }
        let api = self.api.as_ref().unwrap();
        unsafe {
            (api.looper_poll_once)(wait_ms, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            let mut events = [ASensorEvent::default(); 16];
            loop {
                let n = (api.get_events)(self.queue, events.as_mut_ptr(), events.len());
                if n <= 0 {
                    break;
                }
                for ev in &events[..(n as usize).min(events.len())] {
                    if ev.sensor_type == ASENSOR_TYPE_LIGHT {
                        let lux = ev.data[0];
                        if lux.is_finite() && lux >= 0.0 {
                            self.last_lux = Some(lux);
                        }
                    }
                }
            }
        }
        self.last_lux
    }
}

impl Drop for AlsSession {
    fn drop(&mut self) {
        self.stop(false);
    }
}

/// Maps ambient light (`lux`) to an AOD/doze backlight value using piecewise
/// log interpolation anchored to Xiaomi ruby's 4095 scale and scaled cleanly
/// to the panel's `[hw_min, normal_max]`.
pub fn lux_to_doze_level(lux: f32, hw_min: i32, normal_max: i32, hw_max: i32) -> i32 {
    let min_bri = hw_min.max(1);
    let max_bri = hw_max.max(min_bri);
    let norm_max = normal_max.clamp(min_bri, max_bri);

    // Piecewise anchors (lux, 4095-scale raw AOD brightness):
    //   <= 2 lux      : ~12   (bedroom / dark, legible without glare)
    //   2..20 lux     : ~12..44 (dim indoor)
    //   20..150 lux   : ~44..128 (typical indoor)
    //   150..1000 lux : ~128..320 (bright office / overcast)
    //   1000..10000+  : ~320..820 (outdoor / sunlight)
    const ANCHORS: [(f32, f32); 6] = [
        (0.0, 12.0),
        (2.0, 12.0),
        (20.0, 44.0),
        (150.0, 128.0),
        (1000.0, 320.0),
        (10000.0, 820.0),
    ];

    let clamped_lux = if lux.is_finite() {
        lux.clamp(0.0, 10000.0)
    } else {
        50.0
    };

    let mut raw_4095 = ANCHORS[ANCHORS.len() - 1].1;
    for w in ANCHORS.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if clamped_lux <= x1 {
            let t = if x1 > x0 {
                if x0 >= 1.0 {
                    ((clamped_lux.max(x0).ln() - x0.ln()) / (x1.ln() - x0.ln())).clamp(0.0, 1.0)
                } else {
                    ((clamped_lux - x0) / (x1 - x0)).clamp(0.0, 1.0)
                }
            } else {
                0.0
            };
            raw_4095 = y0 + (y1 - y0) * t;
            break;
        }
    }

    let scale = (norm_max as f32) / 2047.0;
    let aod_floor = (min_bri * 3).max(min_bri).min(norm_max);
    let aod_cap = ((norm_max as f32 * 0.45).round() as i32)
        .max(aod_floor)
        .min(max_bri);
    let scaled = (raw_4095 * scale).round() as i32;
    scaled.clamp(aod_floor, aod_cap)
}

/// Applies hysteresis so minor ambient noise doesn't oscillate AOD brightness,
/// and steps smoothly toward the target value.
pub struct DozeAlsTracker {
    accepted_lux: Option<f32>,
    target_hw: Option<i32>,
    current_hw: Option<i32>,
}

impl DozeAlsTracker {
    pub fn new() -> Self {
        Self {
            accepted_lux: None,
            target_hw: None,
            current_hw: None,
        }
    }

    pub fn reset(&mut self) {
        self.accepted_lux = None;
        self.target_hw = None;
        self.current_hw = None;
    }

    pub fn step(&mut self, lux: f32, hw_min: i32, normal_max: i32, hw_max: i32) -> i32 {
        let should_update = match self.accepted_lux {
            None => true,
            Some(prev) => {
                let threshold = (prev * LUX_DEADBAND_RATIO).max(LUX_DEADBAND_MIN);
                (lux - prev).abs() >= threshold
            }
        };
        if should_update {
            self.accepted_lux = Some(lux);
            self.target_hw = Some(lux_to_doze_level(lux, hw_min, normal_max, hw_max));
        }

        let target = self
            .target_hw
            .unwrap_or_else(|| lux_to_doze_level(lux, hw_min, normal_max, hw_max));

        let next = match self.current_hw {
            None => target,
            Some(cur) if cur == target => cur,
            Some(cur) => {
                let diff = target - cur;
                let step = if diff.abs() <= 4 {
                    diff
                } else {
                    (diff as f32 * 0.35).round() as i32
                };
                cur + if step == 0 { diff.signum() } else { step }
            }
        };
        self.current_hw = Some(next);
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asensor_event_size_matches_android_ndk_64bit() {
        assert_eq!(std::mem::size_of::<ASensorEvent>(), 104);
    }

    #[test]
    fn lux_to_doze_level_ruby_monotonic_and_bounded() {
        let dark = lux_to_doze_level(0.0, 4, 2047, 4095);
        let dim = lux_to_doze_level(10.0, 4, 2047, 4095);
        let indoor = lux_to_doze_level(150.0, 4, 2047, 4095);
        let bright = lux_to_doze_level(1000.0, 4, 2047, 4095);
        let sun = lux_to_doze_level(15000.0, 4, 2047, 4095);

        assert_eq!(dark, 12);
        assert!(dim > dark && dim < indoor);
        assert_eq!(indoor, 128);
        assert!(bright > indoor && bright < sun);
        assert_eq!(sun, 820);
    }

    #[test]
    fn tracker_hysteresis_ignores_small_noise() {
        let mut tracker = DozeAlsTracker::new();
        let first = tracker.step(100.0, 4, 2047, 4095);
        let tiny_jitter = tracker.step(108.0, 4, 2047, 4095);
        assert_eq!(first, tiny_jitter);

        let jumped = tracker.step(1000.0, 4, 2047, 4095);
        assert!(jumped > first);
    }
}
