{ pkgs, lib, config, ... }:
let
  cfg = config.custom.home.claude;
  user = config.custom.user;

  claudeSkills = pkgs.symlinkJoin {
    name = "claude-code-skills";
    paths = [ ../../../skills/generic ../../../skills/claude ];
  };

  # Claude Code makes its tool cgroup beside its own, so each session runs in a
  # sub-cgroup of its own delegated scope for its tools to land in that scope.
  # Killing Claude Code's cgroup leaves its tools running, so a supervisor in a
  # third sub-cgroup kills them once Claude Code exits, however it exits.
  claudeInScope = pkgs.writeShellScriptBin "claude" ''
    exec ${config.systemd.package}/bin/systemd-run --user --scope --quiet --collect \
      --description="Claude Code" -p Delegate=yes \
      ${pkgs.writeShellScript "claude-session" ''
        cgroup=/sys/fs/cgroup$(${pkgs.coreutils}/bin/cut -d: -f3 /proc/self/cgroup)
        ${pkgs.coreutils}/bin/mkdir "$cgroup/main" "$cgroup/supervisor"
        echo $$ > "$cgroup/supervisor/cgroup.procs"
        echo +memory > "$cgroup/cgroup.subtree_control"

        # Outlive the signals that end Claude Code, to clean up after it. A
        # handler rather than ignoring them, so Claude Code gets the defaults.
        trap : INT HUP TERM QUIT
        (
          echo $BASHPID > "$cgroup/main/cgroup.procs"
          exec ${lib.getExe pkgs.unstable.claude-code} "$@"
        )
        status=$?

        for leftover in "$cgroup/main" "$cgroup/claude-code-bash"; do
          if [ -e "$leftover/cgroup.kill" ]; then echo 1 > "$leftover/cgroup.kill"; fi
        done
        exit $status
      ''} "$@"
  '';

  claudeSettings = {
    remoteControlAtStartup = false;
    agentPushNotifEnabled = false;
    inputNeededNotifEnabled = false;
    # The automatic TTL drops to 5 minutes in usage overage, and idle
    # compaction only arms with a 1-hour cache.
    promptCacheTtl = "1h";
    idleCompaction = true;
    permissions = {
      defaultMode = "auto";
      allow = [ "Bash(nix build *)" ];
    };
    attribution = {
      commit = "";
      pr = "";
      sessionUrl = false;
    };
    env = {
      CLAUDE_CODE_RETRY_WATCHDOG = "1";
      CLAUDE_CODE_MAX_RETRIES = "1000";
      # Under memory pressure Claude Code kills idle background shells, which
      # frees almost nothing. Reclaiming memory is the OOM killer's job.
      CLAUDE_CODE_DISABLE_BG_SHELL_PRESSURE_REAP = "1";
      # Puts tool commands in a cgroup of their own. The limit is only there
      # because Claude Code needs one, so it is far above any machine.
      CLAUDE_CODE_TOOL_MEMORY_LIMIT = "9999g";
    };
    enabledPlugins = {
      "rust-analyzer-lsp@claude-plugins-official" = true;
    };
    hooks = {
      PreToolUse = [
        {
          matcher = "Bash";
          hooks = [
            {
              type = "command";
              command = "${lib.getExe pkgs.agent-policy} claude-hook";
            }
          ];
        }
      ];
    };
  };
in
{
  options.custom.home.claude = {
    enable = lib.mkEnableOption "Claude Code setup with skills and hooks";
  };

  config = lib.mkIf cfg.enable {
    custom.impermanence = lib.mkIf config.custom.impermanence.enable {
      userExtraDirs.${user} = [ ".claude" ];
    };

    # Lets agents read, write and rekey agent-tier secrets (*.agent.age) with
    # agent-secret. See the "Secret management" section of README.md.
    age.secrets."claude/agent-identity" = {
      rekeyFile = ./agent-identity.agent.age;
      owner = user;
      mode = "0400";
    };

    # Managed settings and skills take precedence over the user's own, which
    # leaves ~/.claude/settings.json for Claude Code to save its choices in.
    environment.etc = {
      "claude-code/managed-settings.json".text = builtins.toJSON claudeSettings;
      "claude-code/.claude/skills".source = claudeSkills;
    };

    home-manager.users.${user} = { lib, ... }: {
      home.packages = [ claudeInScope ];

      home.file.".claude/CLAUDE.md".source = ./global-instructions.md;

      # Claude Code saves ~/.claude.json by renaming a new file over the target
      # of a symlink it follows only once, so the link must point straight at
      # persistent storage.
      home.activation.claude-json = lib.mkIf config.custom.impermanence.enable (lib.hm.dag.entryAfter [ "linkGeneration" ] ''
        run ${pkgs.coreutils}/bin/ln -sfn ${config.custom.impermanence.base}/users/${user}/.claude.json "$HOME/.claude.json"
      '');

      # Disable zoxide cd hook inside Claude Code subshells to avoid cd breakage.
      # Claude Code sets CLAUDECODE=1 in all subprocesses it spawns (Bash tool,
      # hooks, MCP, etc.), so we check for that and strip the cd function back out
      # after zoxide loads unconditionally (mkAfter ensures this runs after zoxide init).
      programs.zsh.initContent = lib.mkAfter ''
        if [[ -n "$CLAUDECODE" ]]; then
          unfunction cd 2>/dev/null || true
        fi
      '';
    };
  };
}
