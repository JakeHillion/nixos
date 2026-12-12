{ config, lib, ... }:

{
  options.custom.services.poker = {
    enable = lib.mkEnableOption "poker night site";
  };

  config = lib.mkIf config.custom.services.poker.enable {
    # Reached over Nebula by the public vhost in modules/www/global.nix.
    services.static-web-server = {
      enable = true;
      listen = "${config.custom.dns.nebula.ipv4}:8090";
      root = ./site;
    };

    # The Nebula address may not exist yet when the socket starts.
    systemd.sockets.static-web-server.socketConfig.FreeBind = true;
  };
}
