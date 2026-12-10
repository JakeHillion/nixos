{ config, lib, pkgs, utils, ... }:
let
  cfg = config.custom.services.merge_bot;
  name = "merge-bot";
  secret = "merge-bot/token";
  tokenFile = if cfg.tokenFile == null then config.age.secrets.${secret}.path else cfg.tokenFile;
  args = [
    "--gitea-url"
    cfg.giteaUrl
    "--poll-interval"
    (toString cfg.pollInterval)
  ] ++ lib.concatMap (repo: [ "--repo" repo ]) cfg.repos;
in
{
  options.custom.services.merge_bot = {
    enable = lib.mkEnableOption "speculative merge queue for Gitea";
    package = lib.mkPackageOption pkgs "merge-bot" { };
    giteaUrl = lib.mkOption {
      type = lib.types.str;
      default = "https://gitea.hillion.co.uk";
      description = "Base URL of the Gitea instance.";
    };
    repos = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Repositories (owner/name), or empty to discover opted-in repositories.";
    };
    pollInterval = lib.mkOption {
      type = lib.types.ints.positive;
      default = 30;
      description = "Seconds between polls.";
    };
    tokenFile = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = null;
      description = "File containing the Gitea token; null uses the master-tier agenix secret.";
    };
  };

  config = lib.mkIf cfg.enable {
    age.secrets = lib.mkIf (cfg.tokenFile == null) {
      ${secret}.rekeyFile = ./token.age;
    };

    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ "/var/lib/private/${name}" ];
    custom.impermanence.cache.extraDirs = lib.mkIf (config.custom.impermanence.enable && config.custom.impermanence.cache.enable) [ "/var/cache/private/${name}" ];

    systemd.services.${name} = {
      description = "Gitea merge queue";
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      environment.RUST_LOG = "merge_bot=info";
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/merge-bot ${utils.escapeSystemdExecArgs args} --state-dir %S/${name} --cache-dir %C/${name} --token-file %d/gitea-token";
        LoadCredential = "gitea-token:${tokenFile}";
        DynamicUser = true;
        StateDirectory = name;
        StateDirectoryMode = "0700";
        CacheDirectory = name;
        CacheDirectoryMode = "0700";
        UMask = "0077";
        Restart = "on-failure";
        RestartSec = "10s";
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        CapabilityBoundingSet = "";
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
        SystemCallFilter = [ "@system-service" ];
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectControlGroups = true;
        RestrictSUIDSGID = true;
        LimitCORE = 0;
      };
    };
  };
}
