#!/bin/bash
# Quick live saturation tester for xia_display_adaptor.
#
#   ./saturate.sh 1.20            set Natural to 1.20 and show it
#   ./saturate.sh 1.25 vivid      set Vivid to 1.25 and show it
#   ./saturate.sh 1.25 both       set both to 1.25, show each
#   ./saturate.sh status          print current values / SF matrix
#   ./saturate.sh reset           clear overrides, back to Standard
#
# No rebuild or flash: the HAL reads these props when the colour mode changes.
set -euo pipefail

NAT_KEY=persist.vendor.rianixia.colormode_sf_natural
NAT_FB=persist.sys.rianixia.colormode_sf_natural
VIV_KEY=persist.vendor.rianixia.colormode_sf_vivid
VIV_FB=persist.sys.rianixia.colormode_sf_vivid
MODE_KEY=oplus_customize_color_mode

ADB=(adb)
[[ -n "${DEVICE:-}" ]] && ADB+=(-s "$DEVICE")

usage() {
    cat <<EOF
Usage: $(basename "$0") VALUE [natural|vivid|both]
       $(basename "$0") [status|reset]

VALUE is a positive saturation number (1.0 = neutral, above 1.0 adds colour).
Default mode is natural. DEVICE=<serial> selects a specific phone.
EOF
}

adbsh()  { "${ADB[@]}" shell "$@"; }
getprop() { adbsh getprop "$1" | tr -d '\r'; }
setprop() { adbsh setprop "$1" "$2"; }
getmode() { adbsh settings get secure "$MODE_KEY" | tr -d '\r'; }
setmode() { adbsh settings put secure "$MODE_KEY" "$1"; }
matrix() {
    adbsh dumpsys SurfaceFlinger 2>/dev/null | tr -d '\r' \
        | grep -m1 -oE 'colorTransformMatrix=\[\[[^]]*' || true
}

status() {
    echo "natural: $(getprop "$NAT_KEY")  (fallback $(getprop "$NAT_FB"))"
    echo "vivid:   $(getprop "$VIV_KEY")  (fallback $(getprop "$VIV_FB"))"
    echo "mode:    $(getmode)  (10=Standard 11=Natural 12=Vivid)"
    echo "SF:      $(matrix)"
}

# The HAL re-applies only when oplus_customize_color_mode changes, so bounce
# through Standard before showing the mode under test.
show() {
    local target=$1 label=$2
    setmode 10
    sleep 1
    setmode "$target"
    sleep 2
    printf '%-8s mode=%s  %s\n' "$label" "$(getmode)" "$(matrix)"
}

"${ADB[@]}" get-state >/dev/null

case "${1:-}" in
    ""|-h|--help)
        status
        usage
        ;;
    status)
        status
        ;;
    reset)
        setprop "$NAT_KEY" ""
        setprop "$NAT_FB" ""
        setprop "$VIV_KEY" ""
        setprop "$VIV_FB" ""
        setmode 10
        sleep 1
        echo "overrides cleared; compiled defaults restored"
        status
        ;;
    *)
        value=$1
        if ! [[ "$value" =~ ^[0-9]+([.][0-9]+)?$ ]] || ! awk -v v="$value" 'BEGIN { exit !(v > 0) }'; then
            echo "invalid saturation value: $value" >&2
            usage >&2
            exit 2
        fi
        case "${2:-natural}" in
            11|natural)
                setprop "$NAT_KEY" "$value"
                setprop "$NAT_FB" "$value"
                show 11 Natural
                ;;
            12|vivid)
                setprop "$VIV_KEY" "$value"
                setprop "$VIV_FB" "$value"
                show 12 Vivid
                ;;
            both)
                setprop "$NAT_KEY" "$value"
                setprop "$NAT_FB" "$value"
                setprop "$VIV_KEY" "$value"
                setprop "$VIV_FB" "$value"
                show 11 Natural
                show 12 Vivid
                ;;
            *)
                echo "unknown mode: $2" >&2
                usage >&2
                exit 2
                ;;
        esac
        ;;
esac
