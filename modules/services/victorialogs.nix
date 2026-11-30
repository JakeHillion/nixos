{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.victorialogs;

  port = 9428;
in
{
  options.custom.services.victorialogs = {
    enable = lib.mkEnableOption "victorialogs";

    dataPath = lib.mkOption {
      type = lib.types.str;
      description = "Directory VictoriaLogs stores its data in.";
    };

    maxDiskSpaceUsage = lib.mkOption {
      type = lib.types.str;
      default = "500GiB";
      description = "Disk space at which the oldest days of logs are dropped.";
    };
  };

  config = lib.mkIf cfg.enable {
    users.users.victorialogs = {
      uid = config.ids.uids.victorialogs;
      isSystemUser = true;
      group = "victorialogs";
    };
    users.groups.victorialogs.gid = config.ids.gids.victorialogs;

    services.victorialogs = {
      enable = true;
      listenAddress = "127.0.0.1:${toString port}";
      extraOptions = [
        # Comes after the module's /var/lib path, so takes precedence.
        "-storageDataPath=${cfg.dataPath}"
        # Logs are only dropped for disk space.
        "-retentionPeriod=100y"
        "-retention.maxDiskSpaceUsageBytes=${cfg.maxDiskSpaceUsage}"
      ];
    };

    systemd.services.victorialogs.serviceConfig = {
      DynamicUser = lib.mkForce false;
      User = "victorialogs";
      Group = "victorialogs";
      StateDirectory = lib.mkForce [ ];
      ExecStartPre = "+${pkgs.coreutils}/bin/install -d -m 0700 -o victorialogs -g victorialogs ${cfg.dataPath}";
    };

    ogygia.nebula.firewall.inbound = [
      { groups = [ "journal-client" ]; port = 443; proto = "tcp"; }
    ];

    custom.www.nebula = {
      enable = true;
      # systemd-journal-upload aborts large uploads over HTTP/2: curl hands its
      # read callback buffers too small for an entry's header lines.
      virtualHosts."victorialogs.${config.ogygia.domain}".extraConfig = ''
        tls {
          alpn http/1.1
        }
        reverse_proxy http://127.0.0.1:${toString port}
      '';
    };
  };
}
