# How OPlus-Brightness-Adaptor Works

This document details the internal architecture, failure modes on ported MediaTek devices, in-memory ptrace injection, dynamic symbol scoring, and the mathematical calibration of the perceptual curve.

---

## 1. The Stock OPlus Brightness Pipeline

On stock OxygenOS and ColorOS devices running native hardware, screen brightness is routed through a proprietary path rather than standard AOSP channels:

1. **Framework Calculation:** `DisplayPowerController` maps the user slider integer (`222` to `8191`) into a perceptual float between `0.0` and `1.0`, called `s0`.
2. **Forced SurfaceControl Dispatch:** In standard Android, `LocalDisplayDevice` checks if the Hardware Composer supports brightness. If not, it falls back to `LightsService` (`LogicalLight.setBrightness`). On OPlus, `mForceSurfaceControl` is hardcoded to `true` inside `services.jar`. Brightness dispatch routes exclusively via `SurfaceControl.setDisplayBrightness`. The standard Light HAL fallback remains unexecuted.
3. **SurfaceFlinger Forwarding:** SurfaceFlinger forwards the transaction via `ISurfaceComposer::setDisplayBrightness` to the Hardware Composer HAL (`HWC2::Display::setDisplayBrightness`).
4. **Native Vendor HWC Execution:** Stock OPlus HWC (`hwcomposer.mtk_common.so` or `hwcomposer.qcom.so`) contains an internal `LedDevice` linking to `/sys/class/leds/lcd-backlight/brightness` and `PanelChaplin::PanelChaplinWrapper`. When SurfaceFlinger delivers the float, HWC writes directly to the kernel sysfs node.

---

## 2. The Ported Vendor Failure Mode

When porting OxygenOS or ColorOS to non-OPlus MediaTek hardware (such as Transsion Infinix or Tecno devices):

1. **Vendor Composer Lacks Brightness Logic:** The target device uses its own vendor composer (e.g. `hwcomposer.mt6893.so` or `hwcomposer.mt6789.so`). In this binary, `HWCMediator::displayGetBrightnessSupport` explicitly returns false (`*outSupport = false`), and `HWCMediator::displaySetBrightness` returns `0x8` (`HWC2_ERROR_UNSUPPORTED`).
2. **Silent Drop in SurfaceFlinger:** SurfaceFlinger checks composer brightness capability. Because the composer reports unsupported, SurfaceFlinger drops brightness transactions.
3. **Light HAL Never Called:** Because `mForceSurfaceControl` is true in framework smali, the OS never calls `android.hardware.light.ILights`. The screen stays stuck at default boot brightness.

---

## 3. The Interceptor Architecture

`OPlus-Brightness-Adaptor` provides two complementary mechanisms to resolve this: an AIDL service and dynamic in-memory interceptors.

```
┌────────────────────────────────────────────────────────────────────────┐
│ Android Framework: DisplayPowerController                             │
│   Calculates perceptual float s0 ∈ [0.0, 1.0]                          │
└──────────────────┬─────────────────────────────────────────────────────┘
                   │
         [PATH A]  │ IPC / Binder
                   ▼
┌────────────────────────────────────────────────────────────────────────┐
│ system_server: libgui.so (SurfaceComposerClient)                       │
│                                                                        │
│   • gui_hook intercepts:                                               │
│       - getDisplayBrightnessSupport                                    │
│       - setDisplayBrightness                                           │
│   • Replaced with: Branch to injected AArch64 payload                  │
│   • Action: Reads float s0, interpolates LUT, writes /sys/class/leds   │
└──────────────────┬─────────────────────────────────────────────────────┘
                   │
         [PATH B]  │ SurfaceFlinger
                   ▼
┌────────────────────────────────────────────────────────────────────────┐
│ vendor.hwcomposer-*-service: hwcomposer.*.so / libmtkhwc*.so          │
│                                                                        │
│   • hwc_hook intercepts:                                               │
│       - displayGetBrightnessSupport                                    │
│       - displaySetBrightness                                           │
│   • Replaced with: Branch to injected AArch64 payload                  │
│   • Action: In-process direct write under composer SELinux context     │
└──────────────────┬─────────────────────────────────────────────────────┘
                   │
         [PATH C]  │ Native OOS AIDL Path
                   ▼
┌────────────────────────────────────────────────────────────────────────┐
│ vendor.xia.display.adaptor-VX@X.X-service                              │
│   Implements: IDisplayPanelFeature & android.hardware.light            │
│   Directly called by OOS light controller via AIDL                     │
└────────────────────────────────────────────────────────────────────────┘
```

### A. Dynamic In-Memory Hooking (GUI Hook & HWC Hook)

Instead of modifying system binaries on disk, the adaptor uses Linux `ptrace` remote syscalls to patch running target processes:

1. **Target Discovery:** Finds `system_server` or the composer daemon via `/proc/[pid]/cmdline` and `/proc/[pid]/maps`.
2. **Dynamic In-Memory Symbol Scoring:** The ELF parser (`src/elf.rs`) parses `.dynsym` and `.dynstr` directly from memory to locate target functions regardless of compiler mangling variations across Android versions (supports struct ABI, direct float ABI, and dual float ABI).
3. **Remote Page Allocation:** Maps a code page (`PROT_READ|PROT_EXEC`) and a shared state page (`PROT_READ|PROT_WRITE`) inside the target process.
4. **Direct Kernel Syscall Stub:** Injects a position-independent AArch64 payload. When the framework attempts to set brightness, execution branches to the payload. The payload performs an in-process Linux kernel syscall (`svc #0` with `__NR_write`), executing under the target process's existing SELinux label.
5. **Hot-Reloading:** The installer detects previous hook installations and updates the code page instructions and lookup tables in place without restarting target daemons.

### B. AIDL `IDisplayPanelFeature` Service

The background service implements `vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default`:

- **Panel Compatibility:** Handles OPlus display panel feature codes invoked by framework services.
- **Fingerprint Delegation:** Codes related to optical fingerprint (`0xd3` / `FP_TYPE`, `0x1c` / `FP_PRESS`, `0x16` / `DIMLAY_HBM`, `0x17` / `DIMLAYER_BL_EN`, and `179`) return `StatusCode::UnknownTransaction`. This intentionally triggers the framework's native MediaTek SurfaceFlinger fallback (`transact 20004` / `NOTIFY_DISP_FINGER_LAYER`), preventing lockscreen flickering or display corruption.

---

## 4. The Dynamic Perceptual Curve

Different display panels vary widely in their hardware dynamic range:
- Standard 8-bit / 9-bit panels (typically AMOLED / OLED, driven by display IC PWM or low-step registers): `hw_max = 511`
- 10-bit panels: `hw_max = 1023`
- 11-bit panels: `hw_max = 2047`
- 12-bit hardware-backlight panels (typically IPS LCD with high-resolution LED driver chips): `hw_max = 4096`

The Redmi Note 12 Pro 5G (`ruby`, `m16_42_0d_0a` AMOLED) is a special case: the
LED node is 12-bit (`max_brightness = 4095`), but the panel's factory maximum is
`2047` and every level above it enables HBM. The adaptor detects the `ruby`
device family and caps the normal mapping at `2047` unless
`obright_max` is explicitly set. This keeps the top of the normal slider at
500 nits instead of entering HBM at every maximum-slider position.

### The Double-Compounding Problem

`DisplayPowerController` already turns the linear slider into a non-linear float called `s0`:

- At 50% slider, `s0` is about `0.1004`.
- At manual maximum, `s0` is about `0.4999`. The range `0.50` to `1.00` is kept for Sunlight HBM.

If an external HAL applies another gamma of `1.8` on top of that float on a 511-count panel:

```text
0.1004 ^ 1.8 = 0.0157
0.0157 * 511 = about 8 counts
```

The curve is applied twice, so indoor brightness becomes too dim.

Pure linear scaling on a 4096-count panel ramps too fast:

```text
0.2508 * 4095 = about 1027 counts
```

At 35% slider that is above 500 nits indoors.

### The Auto-Gamma Formula

The adaptor reads `max_brightness` to get the panel bit depth, then picks the gamma:

```text
bits = log2(hw_max)

if hw_max <= 511:  gamma = 1.00
if hw_max > 511:   gamma = clamp(1.0 + (bits - 9.0) * 0.17, 1.0, 1.8)
```

- `hw_max = 511`: gamma `1.00`. The framework curve is preserved.
- `hw_max = 1023`: gamma `1.17`.
- `hw_max = 2047`: gamma `1.34`.
- `hw_max = 4096`: gamma `1.51`. This softens the wide range and avoids a mid-range jump.

### 256-Entry Float Lookup Table (LUT)

Floating-point library functions (`powf`, `log2`) cannot be linked inside the raw in-process assembly stub. During initialization, the adaptor precalculates a 256-entry float lookup table in the shared state page:

```text
lut[i] = (i / 255.0) ^ gamma
```

The AArch64 stub uses piecewise-linear interpolation between adjacent table entries in twelve machine instructions:

```armasm
ldr   s2, [x4, #0x014]       // 255.0f
fmul  s2, s0, s2             // s0 * 255.0
fcvtzs w13, s2               // index i = floor(s2)
// load lut[i] and lut[i+1]
// calculate fractional part and interpolate via fmadd
```

This keeps the curve calculation branchless and avoids external library calls.

### Dynamic Minimum Luminescence Floor

Display drivers need a minimum conduction threshold before the backlight or emitter emits visible light. On standard 511-step AMOLED panels, hardware level 5, about `0.98%`, is the baseline visible floor. On 12-bit 4096-step IPS hardware backlights, writing 10 or below drops below the LED driver's conduction threshold and shuts off the backlight.

The adaptor predicts the visible hardware floor from the baseline:

```text
effective_min = max(hw_min, round(hw_max * 5.0 / 511.0))
```

- `hw_max = 511` AMOLED: `effective_min = 5`
- `hw_max = 1023` 10-bit: `effective_min = 10`
- `hw_max = 2047` 11-bit: `effective_min = 20`
- `hw_max = 4096` IPS backlight: `effective_min = 40`

This keeps 4096-step displays from going fully dark at the lowest slider position. On 511-step panels it preserves the calibrated low-end response.

Screen wake state changes use a second intermediate level:

```text
state_change_level = max(2, round(hw_max * 10.0 / 511.0))
```

That gives `10` on 511-step panels and `80` on 4096-step panels.

## Configuration reference

The README keeps this short. This section holds the exact behavior for people who need it.

### File context

For repackers that read `config/vendor_file_contexts`, add:

```text
/vendor/bin/hw/vendor\.xia\.display\.adaptor-V7@1\.2-service    u:object_r:mtk_hal_light_exec:s0
```

The binary needs `0755`. The init rc and VINTF manifest need `0644`.

### Brightness overrides

`obright_min` and `obright_max` override the values read from `min_brightness` and `max_hw_brightness` or `max_brightness`. They are read at service start, so restart `xia.display.adaptor` after changing them.

`obright_min` also sets the low end of the injected lookup table as `obright_min / obright_max`. Without this, the vendor OOS brightness table can keep the panel around 160 to 280 even when `obright_min=10`.

`doze_brightness` is a raw backlight level used while the panel is in DOZE or AOD. Unset means the panel minimum, except on ruby where it defaults to `120/2047` because the m16 panel has no MI doze operation and `hw_min` would leave the AOD almost black. A watchdog reapplies it every 100 ms, so DisplayPowerController writes do not override it.

### AOD switches

SystemUI reads feature 217 from this HAL at startup. The HAL builds that value from the AOD properties:

| Property | Bit | Effect |
|---|---|---|
| `aod_support` | all | `0` returns `0x00` and the AOD getter returns 0 |
| `aod_doze_only` | 1 | `1` sets `gotoDozeWithOff=false`, DOZE only |
| smooth transition | 2 | always set when `aod_support` is `1` |
| `aod_panoramic_support` | 4 | `0` clears bit 4 and bit 8 |
| `aod_all_day_support` | 8 | `0` clears bit 8. Requires bit 4. |

With no properties set, the reply is `0x0f`. SystemUI will not clear a secure key already set to `1`, so reboot or delete `oplus_keyguard_panoramic_aod_support` and `oplus_keyguard_panoramic_aod_all_day_support` after a change.

Check the reply with:

```bash
adb shell 'service call vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default 1 i32 217 i32 1 i32 0'
```

### Debug gate

`persist.vendor.rianixia.debug` is checked first, then `persist.sys.rianixia.debug`. Value `1` or `true` enables debug logs and the `--selftest`, `--gui-hook`, and `--hook-only` arguments. Everything else leaves them off.

### Colour mode bridge

Settings writes AOSP `display_color_mode` values: `301` Standard, `303` Natural, and `307` Vivid. The OPlus colour path watches `oplus_customize_color_mode` instead. The HAL mirrors the value every two seconds so `OplusFeatureColorMode` calls `PictureQuality.oplusSetMode()` and the MTK PQ HAL.

The vendor tree must declare `oplus.software.display.colormode_support` and `oplus.software.display.mtkcolormode_support` in `oplus.product.display_features.xml`. Without the MTK flag, `OplusFeatureColorMode` uses its non-MTK path and crashes on the colour-management modes.

This ROM's Screen colour mode screen writes `oplus_customize_color_mode` directly with `10` Standard, `11` Natural, and `12` Vivid. The HAL leaves those values untouched so the radio button stays selected. It applies a SurfaceFlinger saturation matrix instead: Standard clears the transform, Natural uses `colormode_sf_natural` (default `1.05`), and Vivid uses `colormode_sf_vivid` (default `1.20`). Both stay above neutral, so they add a small amount of colour without looking muted. The matrix is the luminance-preserving saturation matrix in column-major order, so hue is unchanged.

The old version put the luminance weights in the wrong columns, which rotated hue and made Vivid look purple. The bridge polls the setting every `200 ms` **only when enabled**. It is off by default: set `persist.vendor.rianixia.colormode_bridge=1` (or the `persist.sys.rianixia.colormode_bridge` fallback) to turn it on. While off, it performs no setting reads and no SurfaceFlinger writes; turning it off clears any transform it had applied. The vendor build.prop also sets `ro.oplus.multiple.colormode=1` and `ro.oplus.four.colormode=1`. PQ JNI checks both before calling the HAL. `vendor/etc/cust_color.xml` entries `Index_15`, `Index_16`, and `Index_17` hold the Standard, Natural, and Vivid tuning tables. This port uses stronger saturation values in those three entries so the modes are visibly different.

The HAL runs as root, matching `vendor-rianixia-aio-controller`. That is required for both secure-setting writes and the SurfaceFlinger colour-transaction path. A direct SurfaceFlinger saturation matrix was also attempted, but HWC reports `identity=1` for the submitted matrix on this port, so it does not change the visible output.
