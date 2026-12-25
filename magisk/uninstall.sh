#!/system/bin/sh
(until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 2; done; sleep 10; pm uninstall com.kave.cosmic.kave_cosmic) &
