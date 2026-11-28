# OPlus-Brightness-Adaptor

A Quick Fix and simple for OPlus Ports on MTK Devices.

Native Rust AIDL service (`vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default`) and dynamic in-process interceptor for OxygenOS and ColorOS ports on MediaTek and Transsion hardware.

For an exhaustive architectural breakdown of why stock OPlus ports fail on MediaTek and how the in-memory injection works, see [HOW_IT_WORKS.md](HOW_IT_WORKS.md).

---

## Compatibility

- **Target Architecture:** ARM64 (`aarch64-linux-android`).
- **Target OS:** Android 14, 15, and 16 ports of OxygenOS and ColorOS.
- **Tested Hardware:**
  - Infinix GT 10 Pro (`X6739`, MediaTek Dimensity 8050 / MT6893, AMOLED panel).
  - Multiple Helio G99 (`MT6789`) Transsion Infinix devices with IPS LCD panels (`hw_max = 511` / `2047`).
  - Broadly compatible with generic MediaTek vendor trees lacking native OPlus `LedDevice` HWC implementations.

---

## Adding the Prebuilt Binary to Your Vendor

Download the package from the [Latest Release](https://github.com/ryanistr/OPlus-Brightness-Adaptor/releases/latest).

### 1. Copy Files to Vendor Tree

Stage the files into your unpacked vendor partition tree:

```text
vendor/
├── bin/hw/
│   └── vendor.xia.display.adaptor-V7@1.0-service      (mode: 0755)
└── etc/
    ├── init/
    │   └── init.xia.display.adaptor.rc                (mode: 0644)
    └── vintf/manifest/
        └── manifest_rianixia_displaypanelfeature_aidl.xml (mode: 0644)
```

### 2. Set SELinux File Contexts & Permissions

ROM unpackers (such as RomTools) unpack partition images alongside a `config/` directory containing filesystem metadata tables.

Do not edit files inside `vendor/etc/selinux/` directly because partition repacking scripts reconstruct contexts from the `config/` metadata directory.

1. **SELinux File Contexts:** In `config/vendor_file_contexts`, add an entry assigning the MediaTek Light HAL execution context (`mtk_hal_light_exec`) so the service transitions properly:
   ```text
   /vendor/bin/hw/vendor\.xia\.display\.adaptor-VX@X\.X-service    u:object_r:mtk_hal_light_exec:s0
   ```
2. **Filesystem Capabilities & Permissions:** In `config/vendor_fs_config`, ensure the binary is registered with executable permissions (`0755`):
   ```text
   vendor/bin/hw/vendor.xia.display.adaptor-V7@1.0-service 0 2000 0755
   vendor/etc/init/init.xia.display.adaptor.rc 0 0 0644
   vendor/etc/vintf/manifest/manifest_rianixia_displaypanelfeature_aidl.xml 0 0 0644
   ```

> [!IMPORTANT]
> **DO NOT delete the stock MediaTek Light HAL.**
> Keep the stock `android.hardware.lights-service.mediatek` binary intact. The OPlus framework uses `IDisplayPanelFeature` and `SurfaceControl.setDisplayBrightness` for primary display illumination, while notifications, buttons, and auxiliary LEDs remain handled by the stock MediaTek Light HAL. Both services coexist.

### 3. Verification & Denials

If the display slider does not respond on first boot, check logcat and dmesg for denials:

```bash
adb logcat -s "DisplayAdaptor" "xia_display_adaptor"
adb shell dmesg | grep -i "avc: denied"
```

Verify that the service process has read and write access to `/sys/class/leds/lcd-backlight/brightness` and read access to `max_brightness`.

---

## Dynamic Perceptual Curve

The adaptor automatically reads the panel hardware bounds from sysfs — `max_hw_brightness` (falling back to `max_brightness`) and `min_brightness` — and computes the exact gamma exponent for your hardware:

- **Standard Panels (`hw_max <= 511`, 8-bit / 9-bit, typically AMOLED):** $\gamma = 1.00$ (linear passthrough). Prevents double-gamma compounding with Android framework's built-in perceptual curve so the screen does not appear dim indoors.
- **High-Bit Backlight Panels (`hw_max = 4096`, 12-bit, typically IPS LCD):** $\gamma = 1.51$. Softens mid-range brightness expansion to prevent the 30% to 40% slider blowout.

The minimum hardware brightness is taken directly from the panel's `min_brightness` node (falling back to `1` when the node does not exist), with no hardcoded floor. No property configuration or manual curve tuning is required.

---

## Configuration & Debugging

All obsolete multibrightness, tracing, and `custom.devmin`/`custom.devmax` properties are dropped. The supported properties are:

| Property | Default | Values | Description |
|---|---|---|---|
| `persist.sys.rianixia.debug` | `false` | `1`, `true`, `0`, `false` | Shared debug gate: enables verbose debug logging in Android logcat (`logcat -s Xia-DisplayAdaptor`) and the `--selftest`, `--gui-hook`, `--hook-only` diagnostic arguments. Disabled when unset or `0`/`false`. `persist.vendor.rianixia.debug` is checked first and wins when set. |
| `persist.sys.rianixia.obright_min` | *(unset)* | positive integer | Overrides the hardware minimum brightness read from `/sys/class/leds/lcd-backlight/min_brightness`. Read once at service start; when set (> 0) the sysfs node is never queried, in both the AIDL service and the HWC injection payload. It also sets the injected LUT floor (`obright_min / obright_max`), so the panel can actually reach that minimum instead of being pinned by the vendor OOS brightness table. |
| `persist.sys.rianixia.obright_max` | *(unset)* | positive integer | Overrides the hardware maximum brightness read from `max_hw_brightness` / `max_brightness`. Read once at service start; when set (> 0) the sysfs nodes are never queried, in both the AIDL service and the HWC injection payload. |
| `persist.sys.rianixia.doze_brightness` | *(unset = panel minimum)* | raw backlight `1..max_hw_brightness` | Backlight level held while the panel is in DOZE/AOD. Unset uses `hw_min`. Re-applied every 100 ms so DisplayPowerController writes cannot override it. |
| `persist.sys.rianixia.aod_support` | `1` | `1`/`true`, `0`/`false` | Master AOD switch. `0` returns capability `0x00` for feature 217 and makes the AOD getter return 0. |
| `persist.sys.rianixia.aod_doze_only` | `1` | `1`/`true`, `0`/`false` | Keeps bit 1 of feature 217 (`gotoDozeWithOff=false`, DOZE only). `0` clears it. |
| `persist.sys.rianixia.aod_panoramic_support` | `1` | `1`/`true`, `0`/`false` | Controls bit 4 (`oplus_keyguard_panoramic_aod_support`). `0` also clears bit 8. |
| `persist.sys.rianixia.aod_all_day_support` | `1` | `1`/`true`, `0`/`false` | Controls bit 8 (`oplus_keyguard_panoramic_aod_all_day_support`). |
| `persist.sys.rianixia.aod_panoramic_all_day_support` | `1` | `1`/`true`, `0`/`false` | Independent second gate for bit 8; `0` clears panoramic all-day support. |

Every `persist.sys.rianixia.*` property above also accepts a `persist.vendor.rianixia.*` variant, which is checked first and wins. This lets the HAL stay configurable under enforcing vendor SELinux.

Use the obright overrides when a panel reports a range that does not match reality (for example a kernel node lying about `min_brightness`). The service must be restarted after setting them, since they are fetched only during initialization:

```bash
adb shell setprop persist.sys.rianixia.obright_min 1
adb shell setprop persist.sys.rianixia.obright_max 2047
adb shell stop xia.display.adaptor && adb shell start xia.display.adaptor
```

To enable debug logs on a running device:

```bash
adb shell setprop persist.sys.rianixia.debug 1
```

The vendor alias takes precedence; use it when the HAL runs under enforcing vendor SELinux:

```bash
adb shell setprop persist.vendor.rianixia.debug 1
```

Diagnostic arguments (`--selftest`, `--gui-hook`, `--hook-only`) are ignored unless this gate is enabled.

### AOD capability switches

Feature 217 returned by the HAL is computed from the switches above. With everything unset the reply is `0x0f` (bits 1|2|4|8), which is the original behavior.

```bash
# Keep AOD but disable panoramic/full-screen AOD (classic AOD entry reappears)
adb shell setprop persist.sys.rianixia.aod_panoramic_support 0

# Keep panoramic AOD but turn off all-day mode
adb shell setprop persist.sys.rianixia.aod_all_day_support 0

# Disable AOD capability completely
adb shell setprop persist.sys.rianixia.aod_support 0
```

SystemUI reads feature 217 at startup, and `setPanoramicStatusForApplication()` refuses to overwrite an already-set `1`. After changing any AOD switch, either reboot or clear the secure keys first:

```bash
adb shell settings delete secure oplus_keyguard_panoramic_aod_support
adb shell settings delete secure oplus_keyguard_panoramic_aod_all_day_support
adb shell reboot
```

Verify with:

```bash
adb shell 'service call vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default 1 i32 217 i32 1 i32 0'
```

### Doze / AOD brightness

```bash
# panel minimum (default)
adb shell setprop persist.vendor.rianixia.doze_brightness 1

# ~8% of a 511-step panel
adb shell setprop persist.vendor.rianixia.doze_brightness 40
```

The value is a raw backlight level, not a percentage. Read it back from the device with:

```bash
adb shell cat /sys/class/leds/lcd-backlight/brightness
```
