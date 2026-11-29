#!/bin/bash
# Set SurfaceFlinger saturation directly as root. No HAL, no properties, no
# mode changes -- the colour changes on screen immediately.
#
#   ./saturate.sh 1.20                 apply saturation 1.20
#   ./saturate.sh compare 1.20 1.25 3  A/B flip, 3s each
#   ./saturate.sh reset                clear the transform (standard)
#   ./saturate.sh status               show the current matrix
set -euo pipefail

ADB=(adb)
[[ -n "${DEVICE:-}" ]] && ADB+=(-s "$DEVICE")

usage() {
    cat <<EOF
Usage: $(basename "$0") VALUE
       $(basename "$0") compare [NAT] [VIV] [SECONDS]
       $(basename "$0") [reset|status]

VALUE: 1.0 = neutral, above 1.0 adds colour. DEVICE=<serial> picks a phone.
Screencap will not show it; the transform happens at HWC/panel stage.
EOF
}

matrix() {
    "${ADB[@]}" shell dumpsys SurfaceFlinger 2>/dev/null | tr -d '\r' \
        | grep -m1 -oE 'colorTransformMatrix=\[\[[^]]*' || true
}

# Luminance-preserving saturation matrix, same as the HAL uses.
matrix_values() {
    awk -v s="$1" 'BEGIN {
        rw=0.2126; gw=0.7152; bw=0.0722; inv=1-s;
        printf "%.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f %.4f\n",
          s+inv*rw, inv*rw, inv*rw, 0,
          inv*gw, s+inv*gw, inv*gw, 0,
          inv*bw, inv*bw, s+inv*bw, 0,
          0, 0, 0, 1
    }'
}

apply() {
    local s=$1 cmd val
    if awk -v v="$s" 'BEGIN { exit !(v > 0.999 && v < 1.001) }'; then
        cmd="service call SurfaceFlinger 1015 i32 0"
    else
        cmd="service call SurfaceFlinger 1015 i32 1"
        for val in $(matrix_values "$s"); do cmd="$cmd f $val"; done
    fi
    "${ADB[@]}" shell "$cmd" >/dev/null
}

show() {
    apply "$1"
    if (( ${2:-0} > 0 )); then sleep "$2"; fi
    printf 's=%-6s %s\n' "$1" "$(matrix)"
}

is_float() {
    [[ "$1" =~ ^[0-9]+([.][0-9]+)?$ ]] && awk -v v="$1" 'BEGIN { exit !(v > 0) }'
}

"${ADB[@]}" get-state >/dev/null

case "${1:-}" in
    ""|-h|--help)
        printf 'SF: %s\n' "$(matrix)"
        usage
        ;;
    status)
        printf 'SF: %s\n' "$(matrix)"
        ;;
    reset)
        apply 1.0
        echo "transform cleared"
        ;;
    compare)
        n=${2:-1.20}
        v=${3:-1.25}
        d=${4:-3}
        if ! is_float "$n" || ! is_float "$v"; then
            echo "usage: compare [NAT] [VIV] [SECONDS]" >&2
            exit 2
        fi
        if ! [[ "$d" =~ ^[0-9]+$ ]] || (( d < 1 )); then
            echo "SECONDS must be a positive integer" >&2
            exit 2
        fi
        cycles=${CYCLES:-4}
        echo "A/B: $n <-> $v, ${d}s each, $cycles pairs"
        for ((i = 1; i <= cycles; i++)); do
            show "$n" "$d"
            show "$v" "$d"
        done
        ;;
    *)
        if ! is_float "$1"; then
            echo "invalid value: $1" >&2
            usage >&2
            exit 2
        fi
        show "$1"
        ;;
esac
