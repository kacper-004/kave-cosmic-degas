#!/system/bin/sh
# Ladowanie dla Kave Cosmic (na podstawie KPCore). HAL zapisuje tryb do $CFG/mode:
# auto | w18 | w33 | max. Status do podgladu: cat $CFG/status
: ${CFG:=/data/adb/kave_charge}
: ${P:=/sys/class/power_supply}
: ${TICK:=3}
CC=$P/battery/constant_charge_current
CCL=$P/battery/charge_control_limit
TR=$P/usb/thermal_remove
GUARD=440      # 0.1 C: od tej temperatury wraca ladowanie systemowe
T18=18000; T33=33000; MAX=22000000
L=""; orig=""; hot=0

rd() { cat "$1" 2>/dev/null; }
wr() { [ -e "$2" ] && { echo "$1" > "$2"; } 2>/dev/null; }

# Oddaje sterowanie systemowi. Limit sprzed trybu recznego trzymamy tylko w pamieci,
# zeby po restarcie nie przywracac starej, zdlawionej wartosci.
stock() {
  [ -n "$orig" ] || return 0
  wr "$orig" $CC
  wr 0 $TR
  orig=""; L=""
}

manual() { # $1 = limit uA
  [ -n "$orig" ] || orig=$(rd $CC)
  wr 1 $TR
  wr 0 $CCL
  wr "$1" $CC
}

regulate() { # $1 = moc docelowa w mW
  v=$(rd $P/battery/voltage_now); i=$(rd $P/battery/current_now)
  vm=$((${v:-4000000} / 1000)); [ "$vm" -lt 3000 ] && vm=4000
  i=${i:-0}; [ "$i" -lt 0 ] && i=$((-i))
  p=$((i / 1000 * vm / 1000))
  if [ -z "$L" ]; then
    L=$(($1 * 1000 / vm))
  elif [ "$(rd $P/battery/status)" = Charging ] && [ "$p" -gt 500 ]; then
    n=$((L * $1 / p))
    [ "$n" -lt $((L * 70 / 100)) ] && n=$((L * 70 / 100))
    [ "$n" -gt $((L * 130 / 100)) ] && n=$((L * 130 / 100))
    L=$n
  fi
  [ "$L" -gt $(($1 * 6 / 7)) ] && [ "$1" -gt 0 ] && L=$(($1 * 6 / 7))
  [ "$L" -gt $((MAX / 1000)) ] && L=$((MAX / 1000))
  [ "$L" -lt 1000 ] && L=1000
  manual $((L * 1000))
}

step() {
  mode=$(rd $CFG/mode); mode=${mode:-auto}
  t=$(rd $P/battery/temp)
  # Brak odczytu temperatury traktujemy jak przegrzanie.
  if [ -z "$t" ] || [ "$t" -ge $GUARD ]; then hot=1
  elif [ "$t" -le $((GUARD - 30)) ]; then hot=0; fi
  eff=$mode; [ $hot = 1 ] && eff=auto
  [ "$mode" != "$last" ] && L=""
  last=$mode
  case "$eff" in
    w18) regulate $T18 ;;
    w33) regulate $T33 ;;
    max) manual $MAX ;;
    *) stock ;;
  esac
  echo "mode=$mode effective=$eff temp=$t cc=$(rd $CC) ccl=$(rd $CCL) in_uv=$(rd $P/usb/voltage_now) bat_ua=$(rd $P/battery/current_now) bat_uv=$(rd $P/battery/voltage_now)" > $CFG/status
}

mkdir -p $CFG
trap 'stock; exit 0' INT TERM HUP
while :; do
  step
  [ -n "$ONCE" ] && break
  if [ "$eff" = auto ] && [ $hot = 0 ]; then sleep $((TICK * 3)); else sleep $TICK; fi
done
