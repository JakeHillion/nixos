{ config, lib, pkgs, ... }:

{
  options.custom.services.poker = {
    enable = lib.mkEnableOption "poker night site";
  };

  config = lib.mkIf config.custom.services.poker.enable {
    # Reached over Nebula by the public vhost in modules/www/global.nix.
    systemd.services.poker = {
      description = "Poker night site";
      wantedBy = [ "multi-user.target" ];
      after = [ "nebula-online@ogygia.service" ];
      requires = [ "nebula-online@ogygia.service" ];
      serviceConfig = {
        ExecStart = "${pkgs.python3}/bin/python3 ${./server.py} --root ${./site} --host ${config.custom.dns.nebula.ipv4} --port 8090";
        DynamicUser = true;
        Restart = "always";
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
      };
    };
  };
}
