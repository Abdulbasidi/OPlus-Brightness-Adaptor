use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::constants::feature_to_filename;
#[cfg(not(test))]
use crate::constants::{ADDON_DIR, VENDOR_ADDON_DIR};
use crate::logging::log_e;
use crate::sysfs_nodes::{feature_is_writable, feature_to_node, SYSFS_ROOT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i32),
    Ints(Vec<i32>),
    Strings(Vec<String>),
}

impl Value {
    pub fn as_int(&self) -> Option<i32> {
        match self {
            Value::Int(v) => Some(*v),
            Value::Ints(v) => v.first().copied(),
            Value::Strings(_) => None,
        }
    }

    pub fn as_ints(&self) -> Vec<i32> {
        match self {
            Value::Int(v) => vec![*v],
            Value::Ints(v) => v.clone(),
            Value::Strings(_) => Vec::new(),
        }
    }

    fn serialize(&self) -> String {
        match self {
            Value::Int(v) => v.to_string(),
            Value::Ints(v) => v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(" "),
            Value::Strings(v) => v.join("\n"),
        }
    }
}

fn parse_value(contents: &str) -> Value {
    let trimmed = contents.trim();
    match trimmed.parse::<i32>() {
        Ok(num) => Value::Int(num),
        Err(_) => Value::Strings(vec![trimmed.to_string()]),
    }
}

/// Feature value backend.
///
/// Reads and writes go to the MTK `oplus_display` sysfs nodes first. When a
/// node is absent (the X6739 kernel does not export `/sys/kernel/oplus_display`
/// today) the legacy `/data/addon/oplus_display` files are used as the
/// fallback, preserving the original adaptor behaviour.
pub struct FeatureStore {
    sysfs_root: PathBuf,
    addon_root: PathBuf,
    cache: RwLock<HashMap<(i32, i32), Value>>,
}

impl FeatureStore {
    pub fn new<P: AsRef<Path>>(root: P) -> Self {
        Self {
            sysfs_root: PathBuf::new(),
            addon_root: root.as_ref().to_path_buf(),
            cache: RwLock::new(HashMap::new()),
        }
    }

    pub fn with_sysfs<P: AsRef<Path>, Q: AsRef<Path>>(sysfs_root: P, addon_root: Q) -> Self {
        Self {
            sysfs_root: sysfs_root.as_ref().to_path_buf(),
            addon_root: addon_root.as_ref().to_path_buf(),
            cache: RwLock::new(HashMap::new()),
        }
    }

    fn sysfs_file(&self, feature: i32) -> Option<PathBuf> {
        if self.sysfs_root.as_os_str().is_empty() {
            return None;
        }
        feature_to_node(feature).map(|name| self.sysfs_root.join(name))
    }

    fn addon_file(&self, feature: i32) -> Option<PathBuf> {
        if self.addon_root.as_os_str().is_empty() || !self.addon_root.is_dir() {
            return None;
        }
        feature_to_filename(feature).map(|name| self.addon_root.join(name))
    }

    /// Read a node/file, preferring sysfs over the addon fallback.
    fn read_backends(&self, feature: i32) -> Option<String> {
        if let Some(path) = self.sysfs_file(feature) {
            if let Ok(contents) = fs::read_to_string(&path) {
                return Some(contents);
            }
        }
        if let Some(path) = self.addon_file(feature) {
            if let Ok(contents) = fs::read_to_string(&path) {
                return Some(contents);
            }
        }
        None
    }

    pub fn get(&self, display: i32, feature: i32) -> Option<Value> {
        if let Ok(c) = self.cache.read() {
            if let Some(val) = c.get(&(display, feature)) {
                return Some(val.clone());
            }
        }

        let val = self.read_backends(feature).map(|s| parse_value(&s))?;

        if let Ok(mut c) = self.cache.write() {
            c.insert((display, feature), val.clone());
        }
        Some(val)
    }

    pub fn set(&self, display: i32, feature: i32, value: &Value) -> bool {
        if let Ok(mut c) = self.cache.write() {
            c.insert((display, feature), value.clone());
        }

        let data = value.serialize();
        let mut wrote = false;

        if feature_is_writable(feature) {
            if let Some(path) = self.sysfs_file(feature) {
                if path.exists() {
                    if let Err(e) = fs::write(&path, data.as_bytes()) {
                        log_e(&format!(
                            "[FeatureStore] write {} failed: {}",
                            path.display(),
                            e
                        ));
                    } else {
                        wrote = true;
                    }
                }
            }
        }

        if !wrote {
            if let Some(path) = self.addon_file(feature) {
                if let Err(e) = fs::write(&path, data.as_bytes()) {
                    log_e(&format!(
                        "[FeatureStore] write {} failed: {}",
                        path.display(),
                        e
                    ));
                } else {
                    wrote = true;
                }
            }
        }
        wrote
    }

    pub fn info(&self, _display: i32, feature: i32) -> Option<Vec<String>> {
        self.read_backends(feature)
            .map(|s| s.lines().map(|line| line.trim().to_string()).collect())
    }
}

impl Default for FeatureStore {
    fn default() -> Self {
        Self::with_sysfs(SYSFS_ROOT, resolve_addon_dir().unwrap_or_default())
    }
}

/// Prefer `/data/vendor/oplus_display` to avoid `system_data_file` denials from vendor context.
pub fn resolve_addon_dir() -> Option<PathBuf> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        let vendor_dir = Path::new(VENDOR_ADDON_DIR);
        if vendor_dir.is_dir() || fs::create_dir_all(vendor_dir).is_ok() {
            return Some(vendor_dir.to_path_buf());
        }
        let legacy_dir = Path::new(ADDON_DIR);
        if legacy_dir.is_dir() {
            return Some(legacy_dir.to_path_buf());
        }
        None
    }
}

pub fn ensure_addon_dir() {
    let _ = resolve_addon_dir();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scratch lives under CARGO_TARGET_DIR (port_audit/scratch), never /tmp.
    fn scratch_base(test: &str) -> PathBuf {
        let root = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let p = root.join("featurestore-tests").join(test);
        let _ = fs::create_dir_all(&p);
        p
    }

    #[test]
    fn sysfs_node_takes_precedence_over_addon_file() {
        let base = scratch_base("precedence");
        let sysfs = base.join("sysfs");
        let addon = base.join("addon");
        let _ = fs::create_dir_all(&sysfs);
        let _ = fs::create_dir_all(&addon);

        let _ = fs::write(sysfs.join("oplus_brightness"), "1234\n");
        let _ = fs::write(addon.join("oplus_brightness"), "999\n");

        let store = FeatureStore::with_sysfs(&sysfs, &addon);
        assert_eq!(
            store.get(0, crate::constants::feature::O_BRIGHTNESS),
            Some(Value::Int(1234))
        );
        assert_eq!(
            store.info(0, crate::constants::feature::O_BRIGHTNESS),
            Some(vec!["1234".to_string()])
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn addon_file_is_used_when_sysfs_node_is_absent() {
        let base = scratch_base("fallback");
        let sysfs = base.join("sysfs");
        let addon = base.join("addon");
        let _ = fs::create_dir_all(&addon);

        let _ = fs::write(addon.join("oplus_brightness"), "777\n");
        let store = FeatureStore::with_sysfs(&sysfs, &addon);
        assert_eq!(
            store.get(0, crate::constants::feature::O_BRIGHTNESS),
            Some(Value::Int(777))
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn write_uses_sysfs_when_node_exists() {
        let base = scratch_base("write_sysfs");
        let sysfs = base.join("sysfs");
        let addon = base.join("addon");
        let _ = fs::create_dir_all(&sysfs);
        let _ = fs::create_dir_all(&addon);
        let _ = fs::write(sysfs.join("hbm"), "0\n");

        let store = FeatureStore::with_sysfs(&sysfs, &addon);
        assert!(store.set(0, crate::constants::feature::HBM, &Value::Int(1)));
        assert_eq!(
            fs::read_to_string(sysfs.join("hbm")).unwrap().trim(),
            "1"
        );
        assert!(!addon.join("hbm").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn write_falls_back_to_addon_when_node_is_absent() {
        let base = scratch_base("write_fallback");
        let sysfs = base.join("sysfs");
        let addon = base.join("addon");
        let _ = fs::create_dir_all(&addon);

        let store = FeatureStore::with_sysfs(&sysfs, &addon);
        assert!(store.set(0, crate::constants::feature::SEED, &Value::Int(42)));
        assert_eq!(
            fs::read_to_string(addon.join("seed")).unwrap().trim(),
            "42"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
