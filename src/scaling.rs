use crate::constants::STATE_CHANGE_LEVEL;

/// OOS `DisplayDeviceExt` sends ~0.499878 at manual slider max (8191), reserving
/// 0.50..1.00 for HBM (10239). Using 127/255 (~0.4980) ensures `lut[127]` reaches
/// 1.0 so `fcvtzs` in the hook payload outputs the exact `hw_max` at manual max.
pub const NORMAL_MAX_FLOAT: f32 = 127.0 / 255.0;

pub fn build_brightness_lut(hw_max: i32) -> [u8; 256 * 4] {
    // obright_min is the authoritative raw minimum. Without this conversion the
    // injected LUT keeps the vendor OOS float floor (e.g. ~0.55 on some panels)
    // and never lets the backlight go below ~280 even when obright_min=10.
    let hw_min = crate::utils::get_min_brightness(false).clamp(1, hw_max.max(1));
    let normal_max = crate::properties::read_override_normal_max(hw_max);
    let min_float = crate::properties::read_override_min()
        .filter(|&v| v > 0)
        .map(|v| v as f32 / hw_max.max(1) as f32)
        .or_else(crate::properties::read_override_min_float)
        .or_else(|| crate::oos_config::detect_vendor_oos_table().map(|t| t.min_float))
        .unwrap_or(0.0);
    build_brightness_lut_for_range(hw_min, normal_max, hw_max, min_float)
}

pub fn build_brightness_lut_with_floor(hw_max: i32, min_float: f32) -> [u8; 256 * 4] {
    build_brightness_lut_for_range(1, hw_max, hw_max, min_float)
}

pub fn build_brightness_lut_for_range(
    hw_min: i32,
    normal_max: i32,
    hw_max: i32,
    min_float: f32,
) -> [u8; 256 * 4] {
    let max_hw = hw_max.max(1);
    let min_hw = hw_min.clamp(1, max_hw);
    let norm_hw = normal_max.clamp(min_hw, max_hw);
    let normal_frac = if norm_hw >= max_hw || max_hw <= min_hw {
        1.0
    } else {
        (norm_hw - min_hw) as f32 / (max_hw - min_hw) as f32
    };

    let gamma = compute_dynamic_gamma(norm_hw);
    let floor = if min_float >= 1.0 / 255.0 {
        min_float.min(NORMAL_MAX_FLOAT * 0.9)
    } else {
        0.0
    };
    let span = (NORMAL_MAX_FLOAT - floor).max(1e-5);
    let hbm_span = (1.0 - NORMAL_MAX_FLOAT).max(1e-5);
    let mut lut = [0u8; 256 * 4];
    for i in 0..256 {
        let x = i as f32 / 255.0;
        let curved = if x <= floor {
            0.0
        } else if x <= NORMAL_MAX_FLOAT || normal_frac >= 0.9999 {
            let ratio = ((x - floor) / span).min(1.0);
            ratio.powf(gamma) * normal_frac
        } else {
            let hbm_ratio = ((x - NORMAL_MAX_FLOAT) / hbm_span).clamp(0.0, 1.0);
            normal_frac + (1.0 - normal_frac) * hbm_ratio
        };
        lut[i * 4..(i + 1) * 4].copy_from_slice(&curved.to_le_bytes());
    }
    lut
}

/// Calculates perceptual gamma exponent based on panel dynamic range.
///
/// Disables secondary compounding (gamma 1.0) on standard 511-step panels (typically AMOLED).
/// Increases gamma up to 1.51 on 4096-step panels (typically high-bit IPS hardware backlights) to avoid mid-range blowout.
pub fn compute_dynamic_gamma(hw_max: i32) -> f32 {
    let bits = (hw_max.max(1) as f32).log2();
    if bits <= 9.0 {
        1.0
    } else {
        (1.0 + (bits - 9.0) * 0.17).clamp(1.0, 1.8)
    }
}

/// Dynamically calculates the intermediate level written during screen state transitions.
///
/// Ensures the intermediate pulse level remains visibly illuminated and above
/// the panel's own minimum:
/// - hw_max = 511  -> 10
/// - hw_max = 4096 -> 80
pub fn compute_state_change_level(hw_min: i32, hw_max: i32) -> i32 {
    let level = ((hw_max.max(1) as f32) * (STATE_CHANGE_LEVEL as f32 / 511.0)).round() as i32;
    level.max(hw_min)
}

pub(crate) fn scale_brightness_curved(
    val: i32,
    hw_min: i32,
    hw_max: i32,
    input_min: i32,
    input_max: i32,
) -> i32 {
    scale_brightness_curved_with_normal(val, hw_min, hw_max, hw_max, input_min, input_max)
}

pub(crate) fn scale_brightness_curved_with_normal(
    val: i32,
    hw_min: i32,
    normal_max: i32,
    hw_max: i32,
    input_min: i32,
    input_max: i32,
) -> i32 {
    let effective_min = hw_min.clamp(1, hw_max.max(1));
    let max_hw = hw_max.max(effective_min);
    let norm_hw = normal_max.clamp(effective_min, max_hw);
    if val <= input_min {
        return effective_min;
    }
    if val <= input_max || norm_hw >= max_hw {
        if val >= input_max {
            return norm_hw;
        }
        let range_input = (input_max - input_min).max(1) as f32;
        let range_hw = (norm_hw - effective_min) as f32;
        let ratio = (val - input_min) as f32 / range_input;
        let gamma = compute_dynamic_gamma(norm_hw);
        let curve = ratio.powf(gamma);
        return (effective_min as f32 + curve * range_hw).round() as i32;
    }

    // HBM tail above manual slider max (e.g. ColorOS 8192..10239 -> 2047..4095)
    let hbm_input_max = if input_max >= 8191 {
        10239
    } else {
        input_max + ((input_max - input_min).max(4) / 4)
    };
    if val >= hbm_input_max {
        return max_hw;
    }
    let ratio = (val - input_max) as f32 / (hbm_input_max - input_max).max(1) as f32;
    (norm_hw as f32 + ratio * (max_hw - norm_hw) as f32).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_state_change_level() {
        assert_eq!(compute_state_change_level(1, 255), 5);
        assert_eq!(compute_state_change_level(1, 511), 10);
        assert_eq!(compute_state_change_level(1, 1023), 20);
        assert_eq!(compute_state_change_level(1, 2047), 40);
        assert_eq!(compute_state_change_level(1, 4096), 80);
        assert_eq!(compute_state_change_level(15, 511), 15);
    }

    #[test]
    fn test_dynamic_gamma_scaling() {
        let g255 = compute_dynamic_gamma(255);
        assert_eq!(g255, 1.0, "g255 = {}", g255);

        let g511 = compute_dynamic_gamma(511);
        assert_eq!(g511, 1.0, "g511 = {}", g511);

        let g1023 = compute_dynamic_gamma(1023);
        assert!((g1023 - 1.17).abs() < 0.02, "g1023 = {}", g1023);

        let g2047 = compute_dynamic_gamma(2047);
        assert!((g2047 - 1.34).abs() < 0.02, "g2047 = {}", g2047);

        let g4095 = compute_dynamic_gamma(4095);
        assert!((g4095 - 1.51).abs() < 0.02, "g4095 = {}", g4095);

        let g4096 = compute_dynamic_gamma(4096);
        assert!((g4096 - 1.51).abs() < 0.02, "g4096 = {}", g4096);

        let g8191 = compute_dynamic_gamma(8191);
        assert!((g8191 - 1.68).abs() < 0.02, "g8191 = {}", g8191);
    }

    #[test]
    fn test_scale_curved_511_vs_4096() {
        // At 35% on 511 panel: gamma is 1.0 (linear), preserves ideal 511 curve
        let val_35_511 = 222 + (0.35 * (8191 - 222) as f32) as i32;
        let out_511 = scale_brightness_curved(val_35_511, 1, 511, 222, 8191);
        // Ratio = 0.35 -> 1 + 0.35 * 510 = 179 (f32 rounding)
        assert_eq!(out_511, 179);

        // At 35% on 4096 panel: gamma is 1.51, prevents mid-range blowout
        let val_35_4096 = 222 + (0.35 * (8191 - 222) as f32) as i32;
        let out_4096 = scale_brightness_curved(val_35_4096, 1, 4096, 222, 8191);
        // Ratio = 0.35^1.51 ~ 0.2049 -> 1 + 0.2049 * 4095 = 840
        assert_eq!(out_4096, 840);
    }

    #[test]
    fn test_build_brightness_lut_manual_max_reaches_one() {
        let lut = build_brightness_lut(511);
        let read_f32 = |idx: usize| -> f32 {
            f32::from_le_bytes(lut[idx * 4..(idx + 1) * 4].try_into().unwrap())
        };
        assert_eq!(read_f32(0), 0.0);
        assert_eq!(read_f32(127), 1.0);
        assert_eq!(read_f32(128), 1.0);
        assert_eq!(read_f32(255), 1.0);
    }

    #[test]
    fn test_lut_floor_maps_non_zero_oos_min_to_zero() {
        let lut = build_brightness_lut_with_floor(4095, 300.0 / 4095.0);
        let read_f32 = |idx: usize| -> f32 {
            f32::from_le_bytes(lut[idx * 4..(idx + 1) * 4].try_into().unwrap())
        };
        assert_eq!(read_f32(0), 0.0);
        assert_eq!(read_f32(18), 0.0);
        assert!(read_f32(19) > 0.0);
        assert_eq!(read_f32(127), 1.0);
        assert_eq!(read_f32(255), 1.0);
    }

    #[test]
    fn test_lut_floor_from_obright_min_allows_low_backlight() {
        // obright_min=10 on a 511-step panel must not keep the vendor OOS
        // floor (~0.3-0.45) which pinned the panel around 160-280.
        let floor = 10.0f32 / 511.0;
        let lut = build_brightness_lut_with_floor(511, floor);
        let read_f32 = |idx: usize| -> f32 {
            f32::from_le_bytes(lut[idx * 4..(idx + 1) * 4].try_into().unwrap())
        };
        assert_eq!(read_f32(0), 0.0);
        assert_eq!(read_f32(4), 0.0); // 4/255 = 0.0157 < floor
        assert!(read_f32(5) > 0.0);
        assert_eq!(read_f32(127), 1.0);
    }

    #[test]
    fn test_lut_tiny_floor_matches_zero_floor() {
        let a = build_brightness_lut_with_floor(511, 8.0 / 4095.0);
        let b = build_brightness_lut_with_floor(511, 0.0);
        assert_eq!(a, b);
    }

    #[test]
    fn test_ruby_two_segment_lut_and_scale() {
        let lut = build_brightness_lut_for_range(4, 2047, 4095, 4.0 / 4095.0);
        let read_f32 = |idx: usize| -> f32 {
            f32::from_le_bytes(lut[idx * 4..(idx + 1) * 4].try_into().unwrap())
        };
        assert_eq!(read_f32(0), 0.0);
        let at_manual_max = 4 + (read_f32(127) * (4095 - 4) as f32).round() as i32;
        assert_eq!(at_manual_max, 2047);
        let at_hbm_max = 4 + (read_f32(255) * (4095 - 4) as f32).round() as i32;
        assert_eq!(at_hbm_max, 4095);

        assert_eq!(scale_brightness_curved_with_normal(222, 4, 2047, 4095, 222, 8191), 4);
        assert_eq!(scale_brightness_curved_with_normal(8191, 4, 2047, 4095, 222, 8191), 2047);
        assert_eq!(scale_brightness_curved_with_normal(10239, 4, 2047, 4095, 222, 8191), 4095);
    }
}
