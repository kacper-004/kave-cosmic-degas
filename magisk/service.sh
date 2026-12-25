#!/system/bin/sh
MODDIR=${0%/*}
PKG=com.kave.cosmic.kave_cosmic
[ "$(getprop ro.product.device)" = "degas" ] || exit 0
chmod 755 "$MODDIR/bin/kave-cosmic-hal"
"$MODDIR/bin/kave-cosmic-hal" >/data/local/tmp/kave-cosmic-hal.log 2>&1 &

# Zwykla instalacja APK: nie wymaga metamodulu w KernelSU.
until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 2; done
sleep 10
APK="$MODDIR/apk/KaveCosmic.apk"
SUM=$(sha256sum "$APK" | cut -d' ' -f1)
if [ "$SUM" != "$(cat "$MODDIR/.apk_sum" 2>/dev/null)" ] || ! pm path $PKG >/dev/null 2>&1; then
  TMP=/data/local/tmp/KaveCosmic.apk
  cp "$APK" $TMP
  chmod 644 $TMP
  # Inny podpis (nowy build z CI): odinstaluj stara kopie i sprobuj ponownie.
  if pm install -r $TMP || { pm uninstall $PKG; pm install $TMP; }; then
    echo "$SUM" > "$MODDIR/.apk_sum"
    pm grant $PKG android.permission.WRITE_SECURE_SETTINGS
  fi
  rm -f $TMP
fi

# Ladowanie: nie uruchamiaj, jesli dziala KPCore (dwa sterowniki by sie gryzly).
KP=/data/adb/modules/chargectl
if [ -d $KP ] && [ ! -f $KP/disable ]; then
  echo "kave-charge: KPCore wlaczony, wylacz go w KernelSU" >> /data/local/tmp/kave-cosmic-hal.log
else
  sh "$MODDIR/charge.sh" >/dev/null 2>&1 &
fi
