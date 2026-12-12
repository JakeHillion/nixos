{ writeShellScript, writeShellScriptBin, coreutils, systemd }:

# Usage: agent-scope DESCRIPTION PROGRAM [ARG]...
#
# Runs an agent in a sub-cgroup, main, of its own delegated scope, so that the
# cgroups it makes for its tools beside its own (claude-code-bash for Claude
# Code, tools for Pi) land in that scope. Killing the agent's cgroup leaves its
# tools running, so a supervisor in a third sub-cgroup kills them once the
# agent exits, however it exits.
let
  session = writeShellScript "agent-session" ''
    cgroup=/sys/fs/cgroup$(${coreutils}/bin/cut -d: -f3 /proc/self/cgroup)
    ${coreutils}/bin/mkdir "$cgroup/main" "$cgroup/supervisor" "$cgroup/tools"
    echo $$ > "$cgroup/supervisor/cgroup.procs"
    echo +memory > "$cgroup/cgroup.subtree_control"

    # Outlive the signals that end the agent, to clean up after it. A handler
    # rather than ignoring them, so the agent gets the defaults.
    trap : INT HUP TERM QUIT
    (
      echo $BASHPID > "$cgroup/main/cgroup.procs"
      exec "$@"
    )
    status=$?

    for leftover in "$cgroup/main" "$cgroup/claude-code-bash" "$cgroup/tools"; do
      if [ -e "$leftover/cgroup.kill" ]; then echo 1 > "$leftover/cgroup.kill"; fi
    done
    exit $status
  '';
in
writeShellScriptBin "agent-scope" ''
  description=$1
  shift
  exec ${systemd}/bin/systemd-run --user --scope --quiet --collect \
    --description="$description" -p Delegate=yes ${session} "$@"
''
