{ config, lib, pkgs, ... }:

let
  cfg = config.custom.home.pi;
  user = config.custom.user;
  piPackage = pkgs.unstable.pi-coding-agent;
  piWebAccess = pkgs.piPackages.pi-web-access;
  # Started by an agent's tool, Pi joins that agent's scope, whose supervisor
  # cleans up after it, rather than starting its own outside the agent's tree.
  piInScope = pkgs.writeShellScriptBin "pi" ''
    cgroup=/sys/fs/cgroup$(${pkgs.coreutils}/bin/cut -d: -f3 /proc/self/cgroup)
    scope=''${cgroup%/*}
    if [ "$cgroup" != "$scope/main" ] && [ -d "$scope/main" ] && [ -d "$scope/supervisor" ]; then
      ${pkgs.coreutils}/bin/mkdir -p "$scope/tools"
      echo $$ > "$scope/main/cgroup.procs"
      exec ${lib.getExe piPackage} "$@"
    fi
    exec ${lib.getExe pkgs.agent-scope} Pi ${lib.getExe piPackage} "$@"
  '';
  piExtensions = pkgs.linkFarm "pi-extensions" [
    {
      name = "bash";
      path = pkgs.piPackages.bash;
    }
    {
      name = "cgroup";
      path = pkgs.piPackages.cgroup;
    }
    {
      name = "subagent";
      path = pkgs.piPackages.background-subagents;
    }
    {
      name = "loop";
      path = pkgs.piPackages.loop;
    }
    {
      name = "permissions";
      path = pkgs.piPackages.permissions;
    }
    {
      name = "pi-web-access";
      path = "${piWebAccess}/lib/node_modules/pi-web-access";
    }
  ];
  # ~/.pi/web-search.json for the pi-web-access extension. The Kagi API key is
  # not stored here nor injected into any shell: pi-web-access resolves it lazily
  # from the decrypted agenix secret via its "!command" credential source (an
  # absolute-path `cat` of the agenix secret), so the key exists only inside the
  # agenix-encrypted secret.
  piWebSearch = {
    provider = "kagi";
    kagiApiKey = "!${pkgs.coreutils}/bin/cat ${config.age.secrets."pi/kagi-api-key".path}";
    fetchRouting = {
      providers = [ "kagi" ];
      allowRemoteHostedProviders = true;
    };
    webSearch.enabled = true;
    tools = {
      webSearch = { enabled = true; };
      fetchContent = { enabled = true; };
      sourceCheck = { enabled = false; };
      getSearchContent = { enabled = false; };
    };
    commands = {
      websearch = { enabled = false; };
      curator = { enabled = false; };
      search = { enabled = false; };
      "google-account" = { enabled = false; };
    };
    # Features outside our Kagi search + HTML/kagi fetch scope.
    githubClone = { enabled = false; };
    githubPrIssue = { enabled = false; };
    youtube = { enabled = false; };
    video = { enabled = false; };
    pdf = { enabled = false; };
  };
  piSettingsFile = pkgs.writeText "pi-settings.json" (builtins.toJSON piSettings);
  piSettings = {
    lastChangelogVersion = piPackage.version;
    defaultProvider = "openai";
    defaultModel = "gpt-6.2-sol";
    defaultThinkingLevel = "high";
    enableInstallTelemetry = false;
    # Restrict the default (/model picker) scoped list to just these models;
    # Tab in the picker still reveals the full "all" list.
    enabledModels = [
      "gpt-6.2-astra"
      "gpt-6.2-sol"
      "gpt-6.1-terra"
      "gpt-6-luna"
      "deepseek/deepseek-v4-flash-0731"
      "qwen/qwen4-35b-a3b"
      "z-ai/glm-5.3"
      "z-ai/glm-5.3-flash"
    ];
  };
  piModels.providers.llm-proxy = {
    baseUrl = "http://127.0.0.1:9100/v1/batch/30000";
    api = "openai-completions";
    apiKey = "unused";
    models = [
      {
        id = "deepseek/deepseek-v4-flash-0731";
        contextWindow = 262144;
        reasoning = true;
        compat = { thinkingFormat = "deepseek"; };
        # DeepSeek V4-Flash-0731 supports reasoning_effort in {off, low, high, max}
        # (per the upstream HF/Fireworks model cards). "medium"/"minimal" are not
        # valid, so null them out to hide the unsupported thinking levels.
        thinkingLevelMap = {
          minimal = null;
          low = "low";
          medium = null;
          high = "high";
          max = "max";
        };
      }
      {
        id = "qwen/qwen4-35b-a3b";
        contextWindow = 1048576;
        reasoning = true;
        input = [ "text" "image" ];
        compat = { thinkingFormat = "qwen-chat-template"; };
      }
      {
        id = "z-ai/glm-5.3";
        contextWindow = 1048576;
        maxTokens = 131072;
        reasoning = true;
        input = [ "text" ];
        compat = { thinkingFormat = "openai"; };
        # Fireworks rejects disabling thinking on GLM 5.3 ("thinking-only").
        thinkingLevelMap = {
          off = null;
          minimal = null;
          low = "low";
          medium = "medium";
          high = "high";
          xhigh = "xhigh";
          max = "max";
        };
      }
      {
        id = "z-ai/glm-5.3-flash";
        contextWindow = 1048576;
        maxTokens = 131072;
        reasoning = true;
        input = [ "text" "image" ];
        compat = { thinkingFormat = "openai"; };
        # Fireworks rejects disabling thinking on GLM 5.3 ("thinking-only").
        thinkingLevelMap = {
          off = null;
          minimal = null;
          low = "low";
          medium = "medium";
          high = "high";
          xhigh = "xhigh";
          max = "max";
        };
      }
    ];
  };
in
{
  options.custom.home.pi.enable = lib.mkEnableOption "Pi coding agent setup";

  config = lib.mkIf cfg.enable {
    custom.services.llm_proxy.enable = true;

    custom.impermanence = lib.mkIf config.custom.impermanence.enable {
      userExtraFiles.${user} = [
        ".pi/agent/auth.json"
        ".pi/agent/settings.json"
        ".pi/agent/trust.json"
      ];
      userExtraDirs.${user} = [ ".pi/agent/sessions" ];
    };

    # Kagi API key for pi-web-access. Master-encrypted source under
    # secrets/pi/; rekey to each host that enables this module (`agenix rekey
    # -f`), then rebuild.
    age.secrets."pi/kagi-api-key" = {
      rekeyFile = ../../../secrets/pi/kagi-api-key.age;
      owner = user;
      mode = "0400";
    };

    home-manager.users.${user} = { lib, ... }: {
      home = {
        packages = [ piInScope ];
        sessionVariables = {
          PI_SKIP_VERSION_CHECK = "1";
          PI_TELEMETRY = "0";
        };
      };

      home.file = {
        ".pi/agent/AGENTS.md".source = ./AGENTS.md;
        ".pi/agent/skills" = {
          source = ../../../skills/generic;
          recursive = true;
        };
        ".pi/agent/models.json" = {
          text = builtins.toJSON piModels;
          force = true;
        };
        ".pi/agent/agents" = {
          source = ./agents;
          force = true;
        };
        ".pi/agent/extensions" = {
          source = piExtensions;
          force = true;
        };
        ".pi/web-search.json" = {
          text = builtins.toJSON piWebSearch;
          force = true;
        };
      };

      # Pi saves its own fields, such as deviceId, into settings.json
      home.activation.pi-settings = lib.hm.dag.entryAfter [ "linkGeneration" ] ''
        run ${lib.getExe pkgs.piPackages.merge-settings} ${piSettingsFile} "$(${pkgs.coreutils}/bin/readlink -f "$HOME/.pi/agent/settings.json")"
      '';
    };
  };
}
