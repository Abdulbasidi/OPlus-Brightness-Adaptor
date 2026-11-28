# OPlus-Brightness-Adaptor

A brightness fix for OxygenOS and ColorOS ports on MediaTek devices.

The package contains a Rust AIDL service named `vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default` and a brightness hook in `system_server`. [HOW_IT_WORKS.md](HOW_IT_WORKS.md) explains the hook and why stock OPlus ports fail on MediaTek.

## Compatibility

- ARM64 (`aarch64-linux-android`).
- Android 14, 15, and 16 ports of OxygenOS and ColorOS.
- Tested on Infinix GT 10 Pro (`X6739`, Dimensity 8050 / MT6893, AMOLED).
- Tested on Helio G99 (`MT6789`) Infinix devices with IPS LCD panels (`hw_max = 511` or `2047`).
- Works with MediaTek vendor trees that have no native OPlus `LedDevice` HWC.

## Install

Download the package from the [Latest Release](https://github.com/ryanistr/OPlus-Brightness-Adaptor/releases/latest).

### 1. Copy the files

Stage these files in your unpacked vendor tree:

```text
vendor/
├── bin/hw/
│   └── vendor.xia.display.adaptor-V7@1.0-service      (0755)
└── etc/
    ├── init/
    │   └── init.xia.display.adaptor.rc                (0644)
    └── vintf/manifest/
        └── manifest_rianixia_displaypanelfeature_aidl.xml (0644)
```

### 2. Set the file context and permissions

ROM unpackers such as RomTools read file metadata from a `config/` directory. Edit that directory, not `vendor/etc/selinux/`, because repacking rebuilds contexts from `config/`.

In `config/vendor_file_contexts`, give the binary the MediaTek Light HAL context:

```text
/vendor/bin/hw/vendor\.xia\.display\.adaptor-V7@1\.0-service    u:object_r:mtk_hal_light_exec:s0
```

In `config/vendor_fs_config`, set the same modes:

```text
vendor/bin/hw/vendor.xia.display.adaptor-V7@1.0-service 0 2000 0755
vendor/etc/init/init.xia.display.adaptor.rc 0 0 0644
vendor/etc/vintf/manifest/manifest_rianixia_displaypanelfeature_aidl.xml 0 0 0644
```

> [!IMPORTANT]
> Keep the stock `android.hardware.lights-service.mediatek` binary. The OPlus framework uses `IDisplayPanelFeature` and `SurfaceControl.setDisplayBrightness` for the display. The stock Light HAL still handles notification LEDs and other LEDs.

### 3. Check for denials

If the brightness slider does nothing on first boot, read logcat and dmesg:

```bash
adb logcat -s "Xia-DisplayAdaptor"
adb shell dmesg | grep -i "avc: denied"
```

The service needs write access to `/sys/class/leds/lcd-backlight/brightness` and read access to `max_brightness`.

## Brightness curve

The adaptor reads `max_hw_brightness` (or `max_brightness`) and `min_brightness` from sysfs, then picks the curve for the panel.

- Panels with `hw_max <= 511` use a straight curve. The screen stays visible indoors.
- Panels with `hw_max = 4096` use a softer curve. This avoids a jump around 30% to 40% on the slider.

By default the lowest brightness comes from the panel `min_brightness` node, or `1` if the node is missing. You can override it with `obright_min`.

## Configuration

The old `custom.devmin`, `custom.devmax`, and multibrightness override properties are no longer used.

| Property | Default | Values | Description |
|---|---|---|---|
| `persist.sys.rianixia.debug` | off | `1`, `true`, `0`, `false` | Turns on debug logs and diagnostic commands. Read them with `logcat -s Xia-DisplayAdaptor`. The `--selftest`, `--gui-hook`, and `--hook-only` arguments need this on. |
| `persist.sys.rianixia.obright_min` | unset | positive integer | Sets the lowest panel brightness. Use it when the panel has no `min_brightness` node or reports the wrong value. It also sets the low end of the brightness curve, so the panel can reach that level. |
| `persist.sys.rianixia.obright_max` | unset | positive integer | Sets the highest panel brightness. Use it when the panel reports the wrong `max_hw_brightness` or `max_brightness`. |
| `persist.sys.rianixia.doze_brightness` | panel minimum | raw backlight value | Sets the AOD brightness. The HAL holds this level while the screen is dimmed. |
| `persist.sys.rianixia.aod_support` | `1` | `1`/`true`, `0`/`false` | Turns AOD on or off. `0` disables the AOD capability. |
| `persist.sys.rianixia.aod_doze_only` | `1` | `1`/`true`, `0`/`false` | Keeps AOD in the DOZE state. `0` allows the display to suspend. |
| `persist.sys.rianixia.aod_panoramic_support` | `1` | `1`/`true`, `0`/`false` | Enables Full-Screen/Panoramic AOD. `0` also turns off panoramic all-day AOD. |
| `persist.sys.rianixia.aod_all_day_support` | `1` | `1`/`true`, `0`/`false` | Enables all-day AOD. `0` turns it off. |
| `persist.sys.rianixia.aod_panoramic_all_day_support` | `1` | `1`/`true`, `0`/`false` | Second switch for all-day Full-Screen AOD. `0` turns it off. |

Each property also accepts a `persist.vendor.rianixia.*` name. If both are set, the vendor name wins. Use the vendor name if SELinux blocks the system name.

### Brightness overrides

Use `obright_min` and `obright_max` when the panel reports the wrong range. Restart the service after changing them:

```bash
adb shell setprop persist.sys.rianixia.obright_min 1
adb shell setprop persist.sys.rianixia.obright_max 2047
adb shell stop xia.display.adaptor && adb shell start xia.display.adaptor
```

`obright_min` is a raw backlight value, not a percent. The same applies to `obright_max`.

### AOD switches

With no AOD properties set, the HAL reports `0x0f`, the same value as before.

```bash
# Turn off Full-Screen/Panoramic AOD and show the classic AOD entry again
adb shell setprop persist.sys.rianixia.aod_panoramic_support 0

# Keep panoramic AOD but turn off all-day mode
adb shell setprop persist.sys.rianixia.aod_all_day_support 0

# Turn off AOD completely
adb shell setprop persist.sys.rianixia.aod_support 0
```

SystemUI reads these switches when it starts. It will not clear values already set to `1`. After changing a switch, reboot or clear the two secure settings first:

```bash
adb shell settings delete secure oplus_keyguard_panoramic_aod_support
adb shell settings delete secure oplus_keyguard_panoramic_aod_all_day_support
adb shell reboot
```

Check the HAL reply with:

```bash
adb shell 'service call vendor.oplus.hardware.displaypanelfeature.IDisplayPanelFeature/default 1 i32 217 i32 1 i32 0'
```

### AOD brightness

```bash
# panel minimum, the default
adb shell setprop persist.vendor.rianixia.doze_brightness 1

# a low AOD level on a 511-step panel
adb shell setprop persist.vendor.rianixia.doze_brightness 40
```

The value is a raw backlight level, not a percent. Read the current level with:

```bash
adb shell cat /sys/class/leds/lcd-backlight/brightness
```

### Debug logs

Debug logs are off by default. Turn them on with:

```bash
adb shell setprop persist.sys.rianixia.debug 1
```

If SELinux blocks the system property, use the vendor name:

```bash
adb shell setprop persist.vendor.rianixia.debug 1
```

The `--selftest`, `--gui-hook`, and `--hook-only` arguments do nothing unless debug logging is on.
