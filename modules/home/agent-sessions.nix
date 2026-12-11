{ config, lib, pkgs, ... }:

let
  cfg = config.custom.home.agent_sessions;
  user = config.custom.user;
  home = "${config.custom.impermanence.base}/users/${user}";
  dest = "${user}@phoenix.st.${config.ogygia.domain}:/data/users/${user}/agent-sessions";
in
{
  options.custom.home.agent_sessions = {
    enable = lib.mkEnableOption "copying Claude Code and Pi sessions to phoenix";
  };

  config = lib.mkIf cfg.enable {
    systemd.services.agent-sessions-sync = {
      description = "Copy Claude Code and Pi sessions to phoenix";
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      path = [ pkgs.rsync pkgs.openssh ];
      serviceConfig = {
        Type = "oneshot";
        User = user;
      };
      # No --delete: sessions should outlive Claude Code's cleanup and deleted
      # scratch directories. Memory is per host and would collide in one tree.
      script = ''
        rsync -rt --mkpath --ignore-missing-args -e "ssh -o BatchMode=yes" \
          --exclude='/*/memory/' ${home}/.claude/projects/ ${dest}/claude/projects/
        rsync -rt --mkpath --ignore-missing-args -e "ssh -o BatchMode=yes" \
          ${home}/.pi/agent/sessions/ ${dest}/pi/sessions/
      '';
    };

    systemd.timers.agent-sessions-sync = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = "hourly";
        RandomizedDelaySec = "10m";
        Persistent = true;
      };
    };
  };
}
