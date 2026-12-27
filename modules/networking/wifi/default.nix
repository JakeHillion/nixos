{ config, lib, pkgs, ... }:

let
  cfg = config.custom.networking.wifi;
  inherit (cfg) identity;

  ssid = "pale-impoverished-dinosaur";
  router = config.custom.network.networks.lan.router;

  homeProfile = pkgs.writeText "home.8021x" ''
    [Security]
    EAP-Method=TLS
    EAP-Identity=${config.networking.fqdn}
    EAP-TLS-CACert=${cfg.certificates + "/${router}.crt"}
    EAP-TLS-ClientCert=${identity.certificate}
    EAP-TLS-ClientKey=${identity.key}

    [Settings]
    AutoConnect=true
  '';
in
{
  imports = [ ./identity.nix ];

  options.custom.networking.wifi = {
    enable = lib.mkEnableOption "wifi with iwd";

    certificates = lib.mkOption {
      type = lib.types.path;
      default = ../../../network/wifi;
      description = "Certificates of the hosts on the home wifi and of its RADIUS server, by registry name";
    };
  };

  config = lib.mkIf cfg.enable {
    custom.networking.wifi.identity.enable = true;
    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ "/var/lib/iwd" ];

    networking.wireless.iwd.enable = true;

    # iwd loads its key through the kernel, which doesn't load the parser itself
    boot.kernelModules = [ "pkcs8_key_parser" ];

    systemd.services.iwd = {
      wants = [ "wifi-identity.service" ];
      after = [ "wifi-identity.service" ];
      # A copy, as iwd keeps when a network was last used in its file's mtime
      preStart = ''
        profile="/var/lib/iwd/${ssid}.8021x"
        ${pkgs.diffutils}/bin/cmp -s ${homeProfile} "$profile" || install -m 0600 ${homeProfile} "$profile"
      '';
    };
  };
}
