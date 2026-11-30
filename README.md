# OPlus-Brightness-Adaptor

This fixes the brightness slider and AOD brightness on OxygenOS and ColorOS ports for MediaTek devices.

Technical details are in [HOW_IT_WORKS.md](HOW_IT_WORKS.md).

## Install

Download the package from the [Latest Release](https://github.com/ryanistr/OPlus-Brightness-Adaptor/releases/latest).

Copy these files into your vendor tree:

```text
vendor/bin/hw/vendor.xia.display.adaptor-V7@1.2-service
vendor/etc/init/init.xia.display.adaptor.rc
vendor/etc/vintf/manifest/manifest_rianixia_displaypanelfeature_aidl.xml
```

Set the binary to `0755` and the two config files to `0644`. Keep the stock MediaTek Light HAL. Reboot after flashing.

If your repacker needs a file context entry, see [HOW_IT_WORKS.md](HOW_IT_WORKS.md).

## Redmi Note 12 Pro 5G (`ruby`) on ColorOS 17

The adaptor auto-detects `ruby` and maps the ColorOS `222..8191` slider range
onto the panel's factory range `1..2047`. The kernel backlight node is 12-bit
(`max_brightness=4095`) but levels above `2047` are HBM, so they are reserved
unless you explicitly set `persist.sys.rianixia.obright_max=4095`.

AOD is driven through `lcd-backlight`; the ColorOS 17 `m16_42_0d_0a` panel does
not implement the MI `set_doze_brightness` operation, so the `mi_display` doze
node is not a raw brightness control. The ruby default doze level is `120/2047`
(`persist.sys.rianixia.doze_brightness` overrides it). Install, verification and
tuning steps are in [RUBY_COLOROS17.md](RUBY_COLOROS17.md).

## Settings

Each property takes `1` to turn it on and `0` to turn it off unless noted.

| Property | What it does |
|---|---|
| `persist.sys.rianixia.obright_min` | Sets the lowest brightness. Use a raw backlight number. |
| `persist.sys.rianixia.obright_max` | Sets the highest brightness. Use a raw backlight number. |
| `persist.sys.rianixia.doze_brightness` | Sets the AOD brightness while the screen is dimmed. |
| `persist.sys.rianixia.aod_support` | Turns AOD on or off. |
| `persist.sys.rianixia.aod_panoramic_support` | Turns Full-Screen/Panoramic AOD on or off. |
| `persist.sys.rianixia.aod_all_day_support` | Turns all-day AOD on or off. |
| `persist.sys.rianixia.aod_doze_only` | Keeps AOD in the DOZE state. |
| `persist.sys.rianixia.debug` | Turns debug logs on or off. |
| `persist.sys.rianixia.colormode_bridge` | Turns the colour mode bridge on or off. Off by default; set `1` to enable. |
| `persist.sys.rianixia.colormode_standard` | OPlus mode used for Standard. Default `15`. |
| `persist.sys.rianixia.colormode_natural` | OPlus mode used for Natural. Default `16`. |
| `persist.sys.rianixia.colormode_vivid` | OPlus mode used for Vivid. Default `17`. |

Every property also works with a `persist.vendor.rianixia.*` name. If both are set, the vendor name wins.

Restart the service after changing `obright_min` or `obright_max`:

```bash
adb shell stop xia.display.adaptor && adb shell start xia.display.adaptor
```

## Debug logs

```bash
adb shell setprop persist.sys.rianixia.debug 1
adb logcat -s Xia-DisplayAdaptor
```

## If the slider does nothing

Check for permission denials with `adb shell dmesg | grep -i "avc: denied"`. The service needs access to the backlight node.
