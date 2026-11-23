//! MTK sysfs fallback node mapping for the Oplus DisplayPanelFeature HAL.
//!
//! On the X6739 (MT6893) the stock `/dev/oplus_display` ioctl device and the
//! whole `/sys/kernel/oplus_display` tree are absent from the running kernel.
//! Feature access therefore falls back to the vendor `oplus_display` nodes
//! when a kernel exports them, and to the legacy `/data/addon/oplus_display`
//! files otherwise. Absence of the sysfs tree is never fatal to service
//! registration.
//!
//! [`MTK_FALLBACK_NODES`] is the canonical sixteen-node set: the exact nodes
//! chowned by the shipped OS16 donor rc
//! (`oppo_odm/etc/init/vendor.oplus.hardware.displaypanelfeature-service.rc`).
//! [`DONOR_SERVICE_NODE_NAMES`] lists the 27 node names present as literal
//! strings in the donor service binary
//! (`oppo_odm/bin/hw/vendor.oplus.hardware.displaypanelfeature-service`,
//! SHA-256 78a7e9a8f36fab8e4d9b3ad601d0057b8e99967296c8d64e4e45616e8faf539a).

use crate::constants::feature;

/// Root of the Oplus display sysfs nodes on a vendor kernel that exports them.
pub const SYSFS_ROOT: &str = "/sys/kernel/oplus_display";

/// One sysfs fallback node, the AIDL feature ID it serves (if known), and
/// whether the node accepts writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SysfsNode {
    pub feature: Option<i32>,
    pub name: &'static str,
    pub writable: bool,
}

/// The 16 canonical `oplus_display` fallback nodes from the donor init rc.
///
/// This is the vendor contract set. Nine of the sixteen have a direct feature
/// ID in the AIDL dispatch table; the remaining seven are panel-control nodes
/// without a dedicated feature ID and are exposed for completeness.
pub static MTK_FALLBACK_NODES: &[SysfsNode] = &[
    SysfsNode { feature: None,                          name: "dsi_cmd",             writable: true  },
    SysfsNode { feature: Some(feature::DIM_ALPHA),      name: "dim_alpha",           writable: true  },
    SysfsNode { feature: Some(feature::DIM_DC_ALPHA),   name: "dim_dc_alpha",        writable: true  },
    SysfsNode { feature: None,                          name: "ccd_check",           writable: false },
    SysfsNode { feature: None,                          name: "audio_ready",         writable: true  },
    SysfsNode { feature: None,                          name: "dimlayer_set_bl",     writable: true  },
    SysfsNode { feature: None,                          name: "dynamic_osc_clock",   writable: true  },
    SysfsNode { feature: Some(feature::PANEL_BLANK),  name: "notify_panel_blank",  writable: true  },
    SysfsNode { feature: Some(feature::ROUND_CORNER),   name: "roundcorner",         writable: true  },
    SysfsNode { feature: None,                          name: "vsync_switch",        writable: true  },
    SysfsNode { feature: None,                          name: "adfr_debug",          writable: true  },
    SysfsNode { feature: Some(feature::O_BRIGHTNESS),   name: "oplus_brightness",    writable: true  },
    SysfsNode { feature: None,                          name: "oplus_brightness2",   writable: true  },
    SysfsNode { feature: Some(feature::LCD_MAX_BRIGHTNESS), name: "oplus_max_brightness", writable: false },
    SysfsNode { feature: Some(feature::PANEL_ID),       name: "panel_id",            writable: false },
    SysfsNode { feature: Some(feature::PANEL_INFO_MANUFACTURER), name: "panel_serial_number", writable: false },
];

/// Additional donor nodes that are not in the rc-chowned set but are still
/// referenced by the shipped service, with their feature IDs where known.
pub static EXTENDED_NODES: &[SysfsNode] = &[
    SysfsNode { feature: Some(feature::POWER),          name: "panel_pwr",           writable: true  },
    SysfsNode { feature: Some(feature::SEED),           name: "seed",                writable: true  },
    SysfsNode { feature: Some(feature::FFL),            name: "ffl_set",             writable: true  },
    SysfsNode { feature: Some(feature::AOD),            name: "aod_light_mode_set",  writable: true  },
    SysfsNode { feature: Some(feature::MAX_BRIGHTNESS), name: "max_brightness",      writable: false },
    SysfsNode { feature: Some(feature::HBM),            name: "hbm",                 writable: true  },
    SysfsNode { feature: Some(feature::DUMP_INFO),      name: "dump_info",           writable: false },
    SysfsNode { feature: Some(feature::REG),            name: "write_panel_reg",     writable: true  },
    SysfsNode { feature: Some(feature::DIMLAY_HBM),     name: "dimlayer_hbm",        writable: true  },
    SysfsNode { feature: Some(feature::DIMLAYER_BL_EN), name: "dimlayer_bl_en",      writable: true  },
    SysfsNode { feature: Some(feature::FP_PRESS),       name: "notify_fppress",      writable: true  },
    SysfsNode { feature: Some(feature::POWER_STATUS),   name: "power_status",        writable: false },
    SysfsNode { feature: Some(feature::DSC),            name: "panel_dsc",           writable: false },
    SysfsNode { feature: Some(feature::CLOSE_BL_FLAG),  name: "sau_closebl_node",    writable: true  },
    SysfsNode { feature: Some(feature::SPR),            name: "spr",                 writable: true  },
    SysfsNode { feature: Some(feature::LCD_MAX_BRIGHTNESS_ALT), name: "oplus_max_brightness", writable: false },
];

/// Every `oplus_display` node name present as a literal string in the OS16
/// donor service (27 nodes; `/dev/oplus_display` is tracked separately).
pub static DONOR_SERVICE_NODE_NAMES: &[&str] = &[
    "aod_light_mode_set",
    "audio_ready",
    "ccd_check",
    "dim_alpha",
    "dim_dc_alpha",
    "dimlayer_bl_en",
    "dimlayer_hbm",
    "display_regulator_control",
    "dump_info",
    "dynamic_osc_clock",
    "ffl_set",
    "hbm",
    "max_brightness",
    "notify_fppress",
    "notify_panel_blank",
    "oplus_brightness",
    "oplus_max_brightness",
    "panel_dsc",
    "panel_id",
    "panel_pwr",
    "panel_serial_number",
    "power_status",
    "roundcorner",
    "sau_closebl_node",
    "seed",
    "spr",
    "write_panel_reg",
];

/// Resolve an AIDL feature ID to its canonical sysfs node name.
pub fn feature_to_node(feature: i32) -> Option<&'static str> {
    for table in [MTK_FALLBACK_NODES, EXTENDED_NODES] {
        if let Some(node) = table.iter().find(|n| n.feature == Some(feature)) {
            return Some(node.name);
        }
    }
    match feature {
        feature::PANEL_INFO_PRODUCTION
        | feature::PANEL_INFO_DEV_INFO => Some("panel_serial_number"),
        _ => None,
    }
}

/// Whether the sysfs node for a feature accepts writes.
pub fn feature_is_writable(feature: i32) -> bool {
    for table in [MTK_FALLBACK_NODES, EXTENDED_NODES] {
        if let Some(node) = table.iter().find(|n| n.feature == Some(feature)) {
            return node.writable;
        }
    }
    true
}

/// Absolute path of the sysfs node for a feature, if one is mapped.
pub fn feature_path(feature: i32) -> Option<std::path::PathBuf> {
    feature_to_node(feature).map(|name| std::path::Path::new(SYSFS_ROOT).join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_set_has_exactly_16_unique_nodes() {
        assert_eq!(MTK_FALLBACK_NODES.len(), 16);
        let names: std::collections::BTreeSet<&str> =
            MTK_FALLBACK_NODES.iter().map(|n| n.name).collect();
        assert_eq!(names.len(), 16, "duplicate node names in fallback set");
    }

    #[test]
    fn canonical_set_matches_donor_rc_list() {
        let expected = [
            "dsi_cmd", "dim_alpha", "dim_dc_alpha", "ccd_check", "audio_ready",
            "dimlayer_set_bl", "dynamic_osc_clock", "notify_panel_blank",
            "roundcorner", "vsync_switch", "adfr_debug", "oplus_brightness",
            "oplus_brightness2", "oplus_max_brightness", "panel_id",
            "panel_serial_number",
        ];
        for name in expected {
            assert!(
                MTK_FALLBACK_NODES.iter().any(|n| n.name == name),
                "{} missing from canonical set",
                name
            );
        }
    }

    #[test]
    fn donor_service_node_list_matches_extracted_count() {
        assert_eq!(DONOR_SERVICE_NODE_NAMES.len(), 27);
        for node in EXTENDED_NODES {
            match node.name {
                "oplus_max_brightness" => {} // present in both sets
                other => assert!(
                    DONOR_SERVICE_NODE_NAMES.contains(&other),
                    "{} is not a donor service node",
                    other
                ),
            }
        }
    }

    #[test]
    fn brightness_features_map_to_donor_nodes() {
        assert_eq!(feature_to_node(feature::O_BRIGHTNESS), Some("oplus_brightness"));
        assert_eq!(feature_to_node(feature::MAX_BRIGHTNESS), Some("max_brightness"));
        assert_eq!(
            feature_to_node(feature::LCD_MAX_BRIGHTNESS),
            Some("oplus_max_brightness")
        );
        assert_eq!(feature_to_node(feature::HBM), Some("hbm"));
    }

    #[test]
    fn feature_paths_are_under_sysfs_root() {
        let p = feature_path(feature::O_BRIGHTNESS).unwrap();
        assert_eq!(
            p.to_str().unwrap(),
            "/sys/kernel/oplus_display/oplus_brightness"
        );
    }

    #[test]
    fn read_only_features_are_marked() {
        assert!(!feature_is_writable(feature::MAX_BRIGHTNESS));
        assert!(!feature_is_writable(feature::PANEL_ID));
        assert!(feature_is_writable(feature::O_BRIGHTNESS));
    }
}
