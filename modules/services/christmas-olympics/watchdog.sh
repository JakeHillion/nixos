# Restarts the browser when the main page stops reporting in, which the page
# does every few seconds. One restart per spell of working, so that a page
# that never works doesn't make the screen flash.

worked=
while sleep 5; do
  age=$(curl -sf -m 2 "http://localhost:$PORT/healthz" | jq '.main_heartbeat_age_seconds' || true)
  [ -n "$age" ] || continue
  if [ "$age" != null ] && [ "$age" -le 15 ]; then
    worked=1
    continue
  fi
  # A new server hasn't heard from the page yet
  started=$(systemctl show -P ActiveEnterTimestampMonotonic christmas-olympics-server.service)
  if [ "$age" = null ] && [ "$(($(cut -d. -f1 /proc/uptime) - started / 1000000))" -le 30 ]; then
    continue
  fi
  if [ -n "$worked" ] && grep -qx connected /sys/class/drm/card*-*/status; then
    echo "The main page has stopped reporting, restarting the browser"
    systemctl restart cage-tty1.service
    worked=
  fi
done
