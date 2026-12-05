use std::fs::OpenOptions;
use std::os::unix::io::AsRawFd;
use std::sync::{Arc, RwLock};

use crate::constants::SERVICE_NAME;
use crate::logging::{log_d, log_e};
use crate::paths::bright_path;
use crate::properties::{get_prop, read_debug_enabled, read_override_min_float};
use crate::range::BrightnessRange;
use crate::service::PanelService;
use crate::state::ensure_addon_dir;
use crate::utils::{get_max_brightness, get_min_brightness};

// debug check
pub fn dbg_on() -> bool {
    read_debug_enabled()
}

// main runner
fn sf_saturation_matrix(s: f32) -> [f32; 16] {
    // Column-major 4x4 for SurfaceFlinger. Row 0 is R' = M00*R + M01*G + M02*B,
    // so column 0 is [M00, M10, M20]. The previous version put the luminance
    // weights in the wrong columns, which rotated hue instead of changing only
    // saturation.
    let rw = 0.2126f32;
    let gw = 0.7152f32;
    let bw = 0.0722f32;
    let inv = 1.0f32 - s;
    [
        s + inv * rw, inv * rw,     inv * rw,     0.0,
        inv * gw,     s + inv * gw, inv * gw,     0.0,
        inv * bw,     inv * bw,     s + inv * bw, 0.0,
        0.0,          0.0,          0.0,          1.0,
    ]
}

fn apply_sf_saturation(kind: i32, dbg: bool) {
    let saturation = match kind {
        1 => crate::properties::get_prop_float(crate::paths::vendor_colormode_sf_natural())
            .or_else(|| crate::properties::get_prop_float(crate::paths::persist_colormode_sf_natural()))
            .unwrap_or(1.05f32),
        2 => crate::properties::get_prop_float(crate::paths::vendor_colormode_sf_vivid())
            .or_else(|| crate::properties::get_prop_float(crate::paths::persist_colormode_sf_vivid()))
            .unwrap_or(1.20f32),
        _ => 1.0f32,
    };

    let mut args: Vec<String> = vec![
        "call".into(), "SurfaceFlinger".into(), "1015".into(), "i32".into(),
    ];
    if saturation <= 1.01f32 {
        args.push("0".into());
    } else {
        args.push("1".into());
        for value in sf_saturation_matrix(saturation) {
            args.push("f".into());
            args.push(format!("{:.4}", value));
        }
    }
    let output = std::process::Command::new("/system/bin/service")
        .args(&args)
        .output();
    if dbg {
        match output {
            Ok(ref result) => log_d(&format!(
                "[ColorModeBridge] SF cmd={} stdout={} stderr={}",
                args.join(" "),
                String::from_utf8_lossy(&result.stdout).trim(),
                String::from_utf8_lossy(&result.stderr).trim()
            )),
            Err(ref err) => log_d(&format!(
                "[ColorModeBridge] SF cmd={} error={}",
                args.join(" "), err
            )),
        }
    }
}

pub fn run() {
    let dbg = dbg_on();
    // Diagnostic modes are dev-only: the argument alone must not trigger them
    // on a production device.
    if dbg && std::env::args().any(|a| a == "--selftest") {
        match crate::selftest::run() {
            Ok(r) => log_d(&format!(
                "[HwcSelftest] page={:#x} state={:#x} support_ret={} support={} set_ret={} set_val={} node_set={} off_ret={} node_off={} write_ret={}",
                r.page, r.state_page, r.support_result, r.support_flag, r.set_result, r.set_value,
                r.node_after_set, r.off_result, r.node_after_off, r.write_result
            )),
            Err(e) => log_e(&format!("[HwcSelftest] failed: {}", e)),
        }
        return;
    }

    if dbg && std::env::args().any(|a| a == "--gui-hook") {
        match crate::gui_hook::install() {
            Ok(report) => log_d(&format!(
                "[GuiHook] installed: pid={} page={:#x} fd={} range={}..{}",
                report.pid, report.page, report.led_fd, report.min_bri, report.max_bri
            )),
            Err(e) => log_e(&format!("[GuiHook] install failed: {}", e)),
        }
        return;
    }

    if dbg && std::env::args().any(|a| a == "--hook-only") {
        let res = crate::gui_hook::install().or_else(|_| crate::hwc_hook::install());
        match res {
            Ok(report) => log_d(&format!(
                "[Hook] installed: pid={} page={:#x} fd={} range={}..{}",
                report.pid, report.page, report.led_fd, report.min_bri, report.max_bri
            )),
            Err(e) => log_e(&format!("[Hook] install failed: {}", e)),
        }
        return;
    }

    log_d("[DisplayAdaptor] Starting vendor.oplus.hardware.displaypanelfeature-service AIDL HAL...");

    ensure_addon_dir();

    if let Err(err) = rsbinder::ProcessState::init_default() {
        log_e(&format!("[DisplayAdaptor] Failed to init ProcessState: {}", err));
        std::process::exit(1);
    }
    rsbinder::ProcessState::start_thread_pool();

    let (hw_min, hw_max, bright_node) = match crate::hwc_hook::discover_backlight() {
        Ok(bl) => (bl.min, bl.max, bl.node),
        Err(_) => (
            get_min_brightness(dbg),
            get_max_brightness(dbg),
            bright_path().to_string(),
        ),
    };
    if dbg {
        log_d(&format!(
            "[DisplayAdaptor] Detected hardware brightness limits: min={}, max={}, node={}",
            hw_min, hw_max, bright_node
        ));
    }

    let mut range = BrightnessRange::init();
    range.refresh_range();
    if dbg {
        log_d(&format!(
            "[DisplayAdaptor] Initialized input range: min={}, max={}",
            range.min, range.max
        ));
    }
    let range_arc = Arc::new(RwLock::new(range));

    let file_fd = match OpenOptions::new().write(true).open(&bright_node) {
        Ok(file) => {
            let fd = file.as_raw_fd();
            std::mem::forget(file);
            Some(fd)
        }
        Err(e) => {
            log_e(&format!(
                "[DisplayAdaptor] Could not open sysfs brightness file {}: {}",
                bright_node,
                e
            ));
            None
        }
    };

    let (service, inner) = PanelService::new(hw_min, hw_max, Arc::clone(&range_arc), file_fd);

    if let Err(err) = service.register() {
        log_e(&format!(
            "[DisplayAdaptor] Failed to register service {}: {:?}",
            SERVICE_NAME, err
        ));
        std::process::exit(1);
    }
    log_d(&format!("[DisplayAdaptor] Registered {}", SERVICE_NAME));

    // Keep the configured doze/AOD backlight level stable and, when adaptive
    // AOD is enabled, dynamically sample the ambient light sensor while in
    // DOZE/AOD so AOD brightness adapts smoothly to room/outdoor lighting.
    let doze_inner = Arc::clone(&inner);
    std::thread::spawn(move || {
        let mut als = crate::als::AlsSession::new();
        let mut tracker = crate::als::DozeAlsTracker::new();
        let mut last_logged_target = -1i32;
        loop {
            if !doze_inner.is_doze_or_aod() {
                als.stop(dbg);
                tracker.reset();
                doze_inner.adaptive_doze_target.store(-1, std::sync::atomic::Ordering::Relaxed);
                last_logged_target = -1;
                std::thread::sleep(std::time::Duration::from_millis(120));
                continue;
            }

            if crate::properties::doze_adaptive_enabled() {
                let lux_opt = als.poll_lux(250, dbg);
                if let Some(lux) = lux_opt {
                    let hw_min = doze_inner.hw_min();
                    let hw_max = doze_inner.hw_max();
                    let normal_max = crate::properties::read_override_normal_max(hw_max);
                    let target = tracker.step(lux, hw_min, normal_max, hw_max);
                    doze_inner
                        .adaptive_doze_target
                        .store(target, std::sync::atomic::Ordering::Relaxed);
                    if dbg && (last_logged_target < 0 || (target - last_logged_target).abs() >= 2) {
                        log_d(&format!(
                            "[DozeALS] lux={:.1} -> aod_target={}",
                            lux, target
                        ));
                        last_logged_target = target;
                    }
                }
            } else {
                als.stop(dbg);
                tracker.reset();
                doze_inner.adaptive_doze_target.store(-1, std::sync::atomic::Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }

            doze_inner.enforce_doze_brightness(dbg);
        }
    });

    // AOSP Settings writes display_color_mode. OPlus color tuning watches
    // oplus_customize_color_mode. Mirror the mode so the OPlus PQ path runs.
    std::thread::spawn(move || {
        let mut last_mode = -1;
        let mut last_oplus_mode = -1;
        let mut was_enabled = false;
        loop {
            if !crate::properties::colormode_bridge_enabled() {
                if was_enabled {
                    apply_sf_saturation(0, dbg);
                    was_enabled = false;
                    if dbg {
                        log_d("[ColorModeBridge] disabled; SF transform cleared");
                    }
                }
                // No setting reads and no SF calls while disabled. Wake only
                // occasionally to notice the opt-in property.
                std::thread::sleep(std::time::Duration::from_millis(1000));
                continue;
            }
            was_enabled = true;
            std::thread::sleep(std::time::Duration::from_millis(200));
            let Ok(output) = std::process::Command::new("/system/bin/settings")
                .args(["get", "system", "display_color_mode"])
                .output()
            else {
                continue;
            };
            let mode = String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<i32>()
                .unwrap_or(-1);
            if mode != last_mode {
                last_mode = mode;
                let sf_kind = match mode { 301 => Some(0), 303 => Some(1), 307 => Some(2), _ => None };
                if let Some(kind) = sf_kind {
                    apply_sf_saturation(kind, dbg);
                }
                if let Some(target) = crate::properties::colormode_target(mode) {
                    let _ = std::process::Command::new("/system/bin/settings")
                        .args(["put", "secure", "oplus_customize_color_mode", &target.to_string()])
                        .status();
                    if dbg {
                        log_d(&format!(
                            "[ColorModeBridge] display_color_mode={} -> oplus_customize_color_mode={}",
                            mode, target
                        ));
                    }
                }
            }

            // This Settings screen writes oplus_customize_color_mode directly.
            // Its colour-management values 10/11/12 are not handled by
            // OplusFeatureColorMode, so translate them to the PQ modes.
            let Ok(output2) = std::process::Command::new("/system/bin/settings")
                .args(["get", "secure", "oplus_customize_color_mode"])
                .output()
            else {
                continue;
            };
            let oplus_mode = String::from_utf8_lossy(&output2.stdout)
                .trim()
                .parse::<i32>()
                .unwrap_or(-1);
            if oplus_mode == last_oplus_mode {
                continue;
            }
            last_oplus_mode = oplus_mode;
            // Apply the visible saturation change directly. Do not rewrite the
            // setting: the Settings radio button owns 10/11/12 and must stay
            // selected. The PQ-only translation is not needed for the UI effect.
            let sf_kind = match oplus_mode { 10 => Some(0), 11 => Some(1), 12 => Some(2), _ => None };
            if let Some(kind) = sf_kind {
                apply_sf_saturation(kind, dbg);
            }
        }
    });

    // Inject brightness interceptor into system_server (libgui.so) without scanning /proc
    // during early HAL startup. system_server's PID is captured from Binder IPC first, with
    // a capped post-boot fallback only if no Binder call arrives.
    std::thread::spawn(move || {
        let mut installed_pid = 0;
        let mut applied_bounds = (hw_min, hw_max);
        let mut applied_min_float_bits = read_override_min_float().unwrap_or(0.0).to_bits();
        let mut consecutive_failures = 0u32;
        let mut fallback_scans = 0u32;

        loop {
            if installed_pid > 0 {
                let alive = std::fs::read_to_string(format!("/proc/{}/status", installed_pid))
                    .map(|s| !s.contains("State:\tZ"))
                    .unwrap_or(false);
                if !alive {
                    inner.hook_signal.clear_pid_if(installed_pid);
                    installed_pid = 0;
                    consecutive_failures = 0;
                    continue;
                }

                let cur_min_float_bits = read_override_min_float().unwrap_or(0.0).to_bits();
                if let Ok(bl) = crate::hwc_hook::discover_backlight() {
                    if (bl.min, bl.max) != applied_bounds
                        || cur_min_float_bits != applied_min_float_bits
                    {
                        inner.update_hw_bounds(bl.min, bl.max);
                        if let Ok(report) = crate::gui_hook::install_for_pid(installed_pid) {
                            applied_bounds = (report.min_bri, report.max_bri);
                            applied_min_float_bits = cur_min_float_bits;
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }

            let candidate_pid = inner.hook_signal.wait_timeout(std::time::Duration::from_secs(2));
            if candidate_pid > 0 {
                match crate::gui_hook::install_for_pid(candidate_pid) {
                    Ok(report) => {
                        log_d(&format!(
                            "[Hook] installed: pid={} page={:#x} fd={} range={}..{}",
                            report.pid, report.page, report.led_fd, report.min_bri, report.max_bri
                        ));
                        inner.update_hw_bounds(report.min_bri, report.max_bri);
                        installed_pid = report.pid;
                        applied_bounds = (report.min_bri, report.max_bri);
                        applied_min_float_bits = read_override_min_float().unwrap_or(0.0).to_bits();
                        consecutive_failures = 0;
                    }
                    Err(e) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        log_e(&format!("[Hook] install failed: {}", e));
                        if !crate::gui_hook::is_system_server_pid(candidate_pid) {
                            inner.hook_signal.clear_pid_if(candidate_pid);
                        }
                        let delay_secs = (1u64 << consecutive_failures.min(6)).min(60);
                        std::thread::sleep(std::time::Duration::from_secs(delay_secs));
                    }
                }
                continue;
            }

            if get_prop("sys.boot_completed").as_deref() == Some("1") && fallback_scans < 3 {
                fallback_scans += 1;
                match crate::gui_hook::install() {
                    Ok(report) => {
                        log_d(&format!(
                            "[Hook] installed (post-boot fallback): pid={} page={:#x} fd={} range={}..{}",
                            report.pid, report.page, report.led_fd, report.min_bri, report.max_bri
                        ));
                        inner.update_hw_bounds(report.min_bri, report.max_bri);
                        installed_pid = report.pid;
                        applied_bounds = (report.min_bri, report.max_bri);
                        applied_min_float_bits = read_override_min_float().unwrap_or(0.0).to_bits();
                        consecutive_failures = 0;
                    }
                    Err(e) => {
                        log_e(&format!("[Hook] fallback install failed: {}", e));
                        std::thread::sleep(std::time::Duration::from_secs(5 * fallback_scans as u64));
                    }
                }
            }
        }
    });

    if let Err(err) = rsbinder::ProcessState::join_thread_pool() {
        log_e(&format!("[DisplayAdaptor] Binder thread pool exited: {:?}", err));
        std::process::exit(1);
    }
}
