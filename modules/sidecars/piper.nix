{ config, lib, ... }:

let
  cfg = config.custom.sidecars.piper;
in
{
  options.custom.sidecars.piper = {
    enable = lib.mkEnableOption "the Piper Wyoming text-to-speech server";

    port = lib.mkOption {
      type = lib.types.port;
      default = 10200;
    };

    endpoint = lib.mkOption {
      readOnly = true;
      description = "Where to reach the server, set only on hosts that run it.";
      type = lib.types.submodule {
        options = {
          host = lib.mkOption { type = lib.types.str; };
          port = lib.mkOption { type = lib.types.port; };
        };
      };
    };
  };

  config = lib.mkIf cfg.enable {
    custom.sidecars.piper.endpoint = {
      host = "127.0.0.1";
      inherit (cfg) port;
    };

    services.wyoming.piper.servers.default = {
      enable = true;
      uri = "tcp://${cfg.endpoint.host}:${toString cfg.endpoint.port}";

      voice = "en_GB-southern_english_female-low";
    };
  };
}
