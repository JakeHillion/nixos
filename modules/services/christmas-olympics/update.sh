# Builds the app from its canary branch, or from main when there is none, and
# switches to it, unless switching is on hold. A build that doesn't come up
# healthy is swapped back and not tried again. Called with "rollback", it gives
# up on the running build and returns to the one before.

profile=/nix/var/nix/profiles/christmas-olympics
state=/var/lib/christmas-olympics-update
server=/var/lib/private/christmas-olympics-server

log=$(mktemp)
trap 'rm -f "$log"' EXIT

# Tells the app how the last update went: report RESULT COMMIT BUILD [LOG]
report() {
  local file="$server/update-status.json" new
  [ -d "$server" ] || return 0
  new=$(jq -n --arg result "$1" --arg commit "$2" --arg build "$3" --arg ref "$ref" --arg at "$(date --rfc-3339=seconds | tr ' ' T)" --arg log "${4:-}" \
    '{$result, $ref, $commit, $build, $at, $log} | map_values(if . == "" then null else . end)')
  if jq -e --argjson new "$new" '[.result, .ref, .commit, .build] == ($new | [.result, .ref, .commit, .build])' "$file" >/dev/null 2>&1; then
    return
  fi
  # The app can write here too, so never follow a link it may have left
  local temporary
  temporary=$(mktemp -p "$server")
  echo "$new" > "$temporary"
  chmod 644 "$temporary"
  mv -fT "$temporary" "$file"
}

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

ref=$(cat "$state/ref" 2>/dev/null || true)
current=$(readlink -e "$profile" || true)

if [ "${1:-}" = rollback ]; then
  echo "$current" > "$state/bad"
  switch --rollback
  report rolled_back "$(cat "$state/commit" 2>/dev/null)" "$current"
  exit
fi

key="$state/deploy-key"
if [ ! -f "$key" ]; then
  ssh-keygen -q -t ed25519 -N "" -C "christmas-olympics-update@$(hostname)" -f "$key"
  echo "Deploy key: $(cat "$key.pub")"
fi
export GIT_SSH_COMMAND="ssh -i $key -o IdentitiesOnly=yes"

commit=""
if ! canary=$(git ls-remote "${FLAKE#git+}" refs/heads/canary 2>"$log") \
  || ! ref=$([ -n "$canary" ] && echo canary || echo main) \
  || ! metadata=$(nix flake metadata --refresh --json "$FLAKE?ref=$ref" 2>"$log") \
  || ! commit=$(jq -r '.revision // ""' <<< "$metadata") \
  || ! new=$(nix build --out-link "$state/next" --print-build-logs --print-out-paths "$(jq -r .url <<< "$metadata")" 2>"$log"); then
  cat "$log" >&2
  report build_failed "$commit" "" "$(tail -n 50 "$log")"
  exit 1
fi
echo "$commit" > "$state/commit"
echo "$ref" > "$state/ref"

if [ "$new" = "$current" ]; then
  report switched "$commit" "$new"
  exit
fi
if [ "$new" = "$(cat "$state/bad" 2>/dev/null)" ]; then
  report rolled_back "$commit" "$new"
  exit
fi
if [ -e "$server/hold" ]; then
  echo "On hold: $new"
  report held "$commit" "$new"
  exit
fi

started=$(date +%s)
if ! switch --set "$new"; then
  echo "$new" > "$state/bad"
  journalctl -u christmas-olympics-server.service --since "@$started" -o cat -n 50 --no-pager > "$log"
  if [ -e "$current" ]; then
    bad=$(readlink "$profile" | grep -oE '[0-9]+')
    switch --rollback
    nix-env --profile "$profile" --delete-generations "$bad"
  fi
  report rolled_back "$commit" "$new" "$(cat "$log")"
  exit 1
fi
report switched "$commit" "$new"
