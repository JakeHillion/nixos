# Builds the app and switches to it, unless switching is on hold. A build that
# doesn't come up healthy is swapped back and not tried again. Called with
# "rollback", it gives up on the running build and returns to the one before.

profile=/nix/var/nix/profiles/christmas-olympics
state=/var/lib/christmas-olympics-update
server=/var/lib/private/christmas-olympics-server

switch() {
  systemctl stop christmas-olympics-server.service
  if [ -d "$server/state" ]; then
    mkdir -p "$state/backups"
    cp -a "$server/state" "$state/backups/$(date +%Y%m%dT%H%M%S.%N)"
  fi
  nix-env --profile "$profile" "$@"
  # Crashes of the last build would otherwise count against this one
  systemctl reset-failed christmas-olympics-server.service 2>/dev/null || true
  systemctl start christmas-olympics-server.service || true

  local build
  build=$(readlink -f "$profile")
  for _ in $(seq 20); do
    if curl -sf -m 2 "http://localhost:$PORT/healthz" | grep -qF "\"$build\""; then
      echo "Running $build"
      return
    fi
    sleep 0.5
  done
  echo "Not healthy: $build"
  return 1
}

current=$(readlink -e "$profile" || true)

if [ "${1:-}" = rollback ]; then
  echo "$current" > "$state/bad"
  switch --rollback
  exit
fi

key="$state/deploy-key"
if [ ! -f "$key" ]; then
  ssh-keygen -q -t ed25519 -N "" -C "christmas-olympics-update@$(hostname)" -f "$key"
  echo "Deploy key: $(cat "$key.pub")"
fi
export GIT_SSH_COMMAND="ssh -i $key -o IdentitiesOnly=yes"

new=$(nix build --refresh --out-link "$state/next" --print-out-paths "$FLAKE")
if [ "$new" = "$current" ] || [ "$new" = "$(cat "$state/bad" 2>/dev/null)" ]; then
  exit
fi
if [ -e "$server/hold" ]; then
  echo "On hold: $new"
  exit
fi

if ! switch --set "$new"; then
  echo "$new" > "$state/bad"
  if [ -e "$current" ]; then
    bad=$(readlink "$profile" | grep -oE '[0-9]+')
    switch --rollback
    nix-env --profile "$profile" --delete-generations "$bad"
  fi
  exit 1
fi
