{ config, lib, ... }:

let
  cfg = config.custom.networking.wifi;
in
{
  imports = [ ./identity.nix ];

  options.custom.networking.wifi.enable = lib.mkEnableOption "wifi with iwd";

  config = lib.mkIf cfg.enable {
    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ "/var/lib/iwd" ];

    networking.wireless.iwd.enable = true;
  };
}
