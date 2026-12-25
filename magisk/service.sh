#!/system/bin/sh
MODDIR=${0%/*}
[ "$(getprop ro.product.device)" = "degas" ] || exit 0
chmod 755 "$MODDIR/bin/kave-cosmic-hal"
"$MODDIR/bin/kave-cosmic-hal" >/data/local/tmp/kave-cosmic-hal.log 2>&1 &
