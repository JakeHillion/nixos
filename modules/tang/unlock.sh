read -ra devices <<<"$DEVICES"
declare -A answered=()
key=
next=0

while true; do
  locked=()
  for dev in "${devices[@]}"; do
    if [ ! -e "/dev/mapper/$dev" ]; then
      locked+=("$dev")
    fi
  done
  if [ "${#locked[@]}" -eq 0 ]; then
    exit 0
  fi

  if [ -z "$key" ] && [ "$SECONDS" -ge "$next" ]; then
    next=$((SECONDS + RETRY_INTERVAL))
    if ! key=$(clevis decrypt </etc/clevis/tang.jwe); then
      key=
    fi
  fi

  if [ -n "$key" ]; then
    for ask in /run/systemd/ask-password/ask.*; do
      pid=
      socket=
      while IFS== read -r k v; do
        case "$k" in
        PID) pid=$v ;;
        Socket) socket=$v ;;
        esac
      done 2>/dev/null <"$ask" || continue

      # Answer each disk once, so a wrong key can't use up the tries left
      # for the console.
      for dev in "${locked[@]}"; do
        unit="systemd-cryptsetup@$(systemd-escape "$dev").service"
        if [ -z "${answered[$dev]:-}" ] && [ "$pid" = "$(systemctl show --value -p MainPID "$unit")" ]; then
          if printf '%s' "$key" | "$REPLY_PASSWORD" 1 "$socket"; then
            answered[$dev]=1
          fi
        fi
      done
    done
  fi

  sleep 1
done
