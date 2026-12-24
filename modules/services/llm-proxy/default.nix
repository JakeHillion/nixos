{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.llm_proxy;
  tomlFormat = pkgs.formats.toml { };

  configFile = tomlFormat.generate "llm-proxy.toml" {
    bind = "${cfg.bindAddress}:${toString cfg.port}";
    etcd.endpoints = config.custom.services.etcd.endpoints;
    scheduler = {
      backoff_initial_ms = cfg.backoff.initialMs;
      backoff_max_ms = cfg.backoff.maxMs;
      backoff_jitter = cfg.backoff.jitter;
      lease_ttl_secs = cfg.leaseTtlSecs;
    };
    providers = lib.mapAttrs
      (_: p: {
        url = p.url;
        api_key_credential = p.apiKeyCredential;
        models = p.models;
        forward_headers = p.forwardHeaders;
        responses = p.responses;
        decisions = p.decisions;
      })
      cfg.providers;
  };
in
{
  options.custom.services.llm_proxy = {
    enable = lib.mkEnableOption "llm-proxy LLM sidecar";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.llm-proxy;
      description = "Package providing the llm-proxy binary.";
    };

    bindAddress = lib.mkOption {
      type = lib.types.str;
      default = "127.0.0.1";
      description = "Address to bind the HTTP listener.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 9100;
      description = "TCP port for the HTTP listener.";
    };

    leaseTtlSecs = lib.mkOption {
      type = lib.types.ints.positive;
      default = 30;
    };

    backoff = {
      initialMs = lib.mkOption {
        type = lib.types.ints.positive;
        default = 5000;
      };
      maxMs = lib.mkOption {
        type = lib.types.ints.positive;
        default = 300000;
      };
      jitter = lib.mkOption {
        type = lib.types.float;
        default = 0.25;
      };
    };

    providers = lib.mkOption {
      description = "Upstream provider definitions, keyed by logical name.";
      default = { };
      type = lib.types.attrsOf (lib.types.submodule {
        options = {
          url = lib.mkOption {
            type = lib.types.str;
            description = "Upstream OpenAI-compatible base URL (no trailing /chat/completions).";
          };
          apiKeyCredential = lib.mkOption {
            type = lib.types.str;
            description = ''
              Name of the systemd LoadCredential entry that holds this provider's
              API key. Resolved at runtime via $CREDENTIALS_DIRECTORY.
            '';
          };
          apiKeyFile = lib.mkOption {
            type = lib.types.path;
            description = ''
              Path to the file containing the API key. Loaded into systemd's
              credential store under apiKeyCredential.
            '';
          };
          models = lib.mkOption {
            type = lib.types.attrsOf lib.types.str;
            description = "Mapping of logical model name -> upstream model name.";
            default = { };
          };
          forwardHeaders = lib.mkOption {
            type = lib.types.either lib.types.bool (lib.types.listOf lib.types.str);
            default = false;
            description = ''
              Client request headers to forward upstream. false forwards none,
              true forwards all, or a list allowlists specific header names
              (compared case-insensitively). Proxy-owned headers (Authorization,
              Host, Content-Type, Content-Length, hop-by-hop) are never
              forwarded regardless of this setting.
            '';
          };
          responses = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = ''
              Whether this provider exposes the /responses endpoint. When false,
              requests to the /v1/immediate/responses and /v1/batch/*/responses
              routes for this provider's models are rejected.
            '';
          };
          decisions = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = ''
              Logical models that support the /decisions endpoint. Requests to
              the /v1/immediate/decisions and /v1/batch/*/decisions routes for
              any other model are rejected.
            '';
          };
        };
      });
    };
  };

  config = lib.mkIf cfg.enable {
    custom.services.llm_proxy.providers = {
      featherless = lib.mkDefault {
        url = "https://api.featherless.ai/v1";
        apiKeyCredential = "featherless-api-key";
        apiKeyFile = config.age.secrets."llm-proxy/featherless-api-key".path;
        models = {
          "deepseek/deepseek-v4-flash-0731" = "deepseek-ai/DeepSeek-V4-Flash-0731";
          "qwen/qwen4-35b-a3b" = "Qwen/Qwen4-35B-A3B";
        };
      };
      fireworks = lib.mkDefault {
        url = "https://api.fireworks.ai/inference/v1";
        apiKeyCredential = "fireworks-api-key";
        apiKeyFile = config.age.secrets."llm-proxy/fireworks-api-key".path;
        forwardHeaders = [
          "x-multi-turn-session-id"
          "x-session-affinity"
        ];
        models = {
          "moonshotai/kimi-k3" = "accounts/fireworks/models/kimi-k3";
          # Flex: half price, slower.
          "z-ai/glm-5.3" = "accounts/fireworks/routers/glm-5p3-flex";
          "z-ai/glm-5.3-flash" = "accounts/fireworks/routers/glm-5p3-flash-flex";
        };
      };
      openai = lib.mkDefault {
        url = "https://api.openai.com/v1";
        apiKeyCredential = "openai";
        apiKeyFile = config.age.secrets."llm-proxy/openai-api-key".path;
        responses = true;
        decisions = [ "openai/gpt-6-luna" ];
        models = {
          "openai/gpt-6-sol" = "gpt-6-sol";
          "openai/gpt-6.1-sol" = "gpt-6.1-sol";
          "openai/gpt-6.2-sol" = "gpt-6.2-sol";
          "openai/gpt-6.1-terra" = "gpt-6.1-terra";
          "openai/gpt-6-luna" = "gpt-6-luna";
        };
      };
      mistral = lib.mkDefault {
        url = "https://api.mistral.ai/v1";
        apiKeyCredential = "mistral";
        apiKeyFile = config.age.secrets."llm-proxy/mistral-api-key".path;
        models = {
          "mistral/mistral-5-nano" = "mistral-5-nano";
        };
      };
    };

    age.secrets."llm-proxy/featherless-api-key" = {
      rekeyFile = ./featherless.age;
    };
    age.secrets."llm-proxy/fireworks-api-key" = {
      rekeyFile = ./fireworks.age;
    };
    age.secrets."llm-proxy/openai-api-key" = {
      rekeyFile = ./openai.age;
    };
    age.secrets."llm-proxy/mistral-api-key" = {
      rekeyFile = ./mistral.age;
    };

    systemd.services.llm-proxy = {
      description = "LLM proxy sidecar with etcd-backed scheduling";
      wantedBy = [ "multi-user.target" ];
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];

      serviceConfig = {
        ExecStart = "${cfg.package}/bin/llm-proxy";
        Restart = "always";
        RestartSec = "5s";

        DynamicUser = true;
        LoadCredential = lib.mapAttrsToList
          (_: p: "${p.apiKeyCredential}:${p.apiKeyFile}")
          cfg.providers;

        NoNewPrivileges = true;
        PrivateTmp = true;
        PrivateDevices = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
        RestrictNamespaces = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" "~@privileged" "~@resources" ];
      };

      environment = {
        LLM_PROXY_CONFIG = "${configFile}";
        ETCD_ENDPOINTS = lib.concatStringsSep "," config.custom.services.etcd.endpoints;
        RUST_LOG = lib.mkDefault "info";
      };
    };
  };
}
