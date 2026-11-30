# Redmi Note 12 Pro 5G (`ruby`) on ColorOS 17

This port is a good fit for the adaptor. The panel path, the OPlus raw
brightness range and the AIDL service all match what the HAL already expects;
the device-specific parts are the panel's HBM boundary and its AOD level.

## Hardware facts used here

| Item | Value |
|---|---|
| SoC / panel | MT6877 / `m16_42_0d_0a` AMOLED, 1080x2400, 120 Hz |
| Backlight node | `/sys/class/leds/lcd-backlight/brightness` |
| Kernel `max_brightness` | `4095` (12-bit LED, `led-bits = <12>`) |
| Kernel factory maximum | `2047` (`factory-max-brightness = <2047>`) |
| HBM region | `2048..4095`; the panel driver enables HBM when the level crosses `2047` |
| ColorOS raw slider range | `222..8191` (same as OOS 15/16; HBM/sunlight can reach `10239`) |
| AOD node | `/sys/class/mi_display/disp-DSI-0/doze_brightness` is a state (`0/1/2`), not a raw level |

The ColorOS 17 framework still talks to
`vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default`
(AIDL V1), so the existing binary and VINTF manifest are the right interface.

## What the adaptor does on ruby

- It detects the `ruby` device family from `ro.product.device` /
  `ro.product.vendor.device`; a ColorOS port that keeps donor product
  properties is still recognised by the `m16_42_0d_0a` name in
  `/sys/class/mi_display/disp-DSI-0/panel_info`.
- It reads `max_brightness = 4095`, but caps the normal slider mapping at the
  factory maximum `2047`. Without this cap every maximum-slider position would
  enter HBM (about 900 nits), which is not what the stock panel curve does.
- It maps `222..8191` onto `1..2047` with the 11-bit gamma curve. The result is
  a normal 500-nit ceiling, with `obright_max=4095` available as an opt-in for
  HBM at the top of the slider.
- AOD/doze is driven through `lcd-backlight`. The `m16_42_0d_0a` panel in the
  ColorOS 17 kernel does not implement the MI `set_doze_brightness` operation,
  so `/sys/class/mi_display/.../doze_brightness` is a no-op and the HAL must
  not use it as a brightness value. On ruby the default doze level is
  `120/2047` instead of the panel minimum `1`, which would leave the AOD almost
  black; `persist.sys.rianixia.doze_brightness` overrides it.
- The GUI/HWC hook still performs the last-mile write, because ColorOS forces
  the SurfaceControl path and the ported composer may not apply the float
  itself.

## Install

Copy these into the vendor tree (or flash the release package):

```text
/vendor/bin/hw/vendor.xia.display.adaptor-V7@1.2-service   0755
/vendor/etc/init/init.xia.display.adaptor.rc               0644
/vendor/etc/vintf/manifest/manifest_rianixia_displaypanelfeature_aidl.xml  0644
```

Add the file context used by the vendor light HAL:

```text
/vendor/bin/hw/vendor\.xia\.display\.adaptor-V7@1\.2-service    u:object_r:mtk_hal_light_exec:s0
```

Keep the stock Xiaomi/MediaTek Light HAL. If the ColorOS port also ships an
OPlus `displaypanelfeature` service or another manifest for the same
`IDisplayPanelFeature/default` instance, remove or disable the donor one so
only this HAL registers the instance.

Reboot after flashing, then check that the service is registered:

```bash
adb shell service list | grep -i displaypanelfeature
adb shell getprop ro.product.device          # ruby / rubyx / rubyplus
adb shell cat /sys/class/leds/lcd-backlight/max_brightness   # 4095
adb shell cat /sys/class/leds/lcd-backlight/brightness
```

## Tune it on the device

All properties also accept the `persist.vendor.rianixia.*` spelling, which wins
when both are set.

```bash
# lowest visible level (raise if the bottom of the slider flickers or is black)
adb shell setprop persist.sys.rianixia.obright_min 8

# lower the normal maximum (for example 1600 for a dimmer panel)
adb shell setprop persist.sys.rianixia.obright_max 1600

# opt in to the full 12-bit node: maximum slider can enter HBM
# warning: higher power draw and heat; use only if you need the extra nits
adb shell setprop persist.sys.rianixia.obright_max 4095

# AOD level, raw 1..2047. Default on ruby is 120 (about 6% of the normal max);
# raise it if the AOD is too dark, lower it if it is too bright.
adb shell setprop persist.sys.rianixia.doze_brightness 120

adb shell stop xia.display.adaptor && adb shell start xia.display.adaptor
```

Debug output:

```bash
adb shell setprop persist.sys.rianixia.debug 1
adb logcat -s Xia-DisplayAdaptor
```

Look for `Detected hardware brightness limits: min=..., max=2047` on ruby. If
it reports `4095`, an `obright_max` override is set or the device property was
not visible to the HAL.

## If the slider still does nothing

1. Check that the framework is actually calling the HAL:
   `adb logcat -s Xia-DisplayAdaptor` should show `O_BRIGHTNESS` sets when the
   slider moves.
2. Check whether the hook installed and which limits it found:
   `adb logcat -d -s Xia-DisplayAdaptor | grep -E "Detected|Hook|apply_brightness"`.
   A working ruby install reports `max=2047`, then `Hook installed` for
   `system_server`. `Hook install failed: PermissionDenied` means the vendor
   sepolicy does not let the HAL ptrace `system_server`; check step 3.
3. Check SELinux denials:
   `adb shell dmesg | grep -i "avc: denied"`.
   The service needs write access to `lcd-backlight`, read access to
   `mi_display/.../panel_info`, and ptrace access to `system_server`/the
   composer. If the port ships an enforcing vendor policy, add those rules or
   test with the vendor domain permissive first.
4. Check the composer's own brightness support:
   `adb shell dumpsys SurfaceFlinger | grep -i brightness`.
   If the port's composer reports support and writes the node itself, the GUI
   hook is not needed and may double-scale. In that case remove the adaptor, or
   use the HWC hook instead of the GUI hook.
5. Verify that no donor OPlus display-feature service is registered for the
   same interface: `adb shell service list | grep -i displaypanelfeature`.
6. Try writing the node directly as root to separate a kernel problem from a
   framework problem:
   `adb shell su -c 'echo 1200 > /sys/class/leds/lcd-backlight/brightness'`.
   The panel should visibly change; if it does not, the kernel side or the
   panel driver is the problem, not the HAL.

## Known limits

- HBM is opt-in via `obright_max=4095`; it is not tied to a separate sunlight
  mode yet. The stock ColorOS sunlight path may still request `10239`, which
  the HAL clamps to the configured maximum.
- The 2047 factory ceiling is derived from the ruby DTS. A kernel that changes
  `factory-max-brightness` should be matched with an `obright_max` override.
- The colour-mode bridge and AOD capability switches are inherited from the
  upstream adaptor. They are independent of the brightness path.
