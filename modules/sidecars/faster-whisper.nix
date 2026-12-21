{ config, lib, ... }:

let
  cfg = config.custom.sidecars.faster-whisper;
in
{
  options.custom.sidecars.faster-whisper = {
    enable = lib.mkEnableOption "the faster-whisper Wyoming speech-to-text server";

    port = lib.mkOption {
      type = lib.types.port;
      default = 10300;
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
    custom.sidecars.faster-whisper.endpoint = {
      host = "127.0.0.1";
      inherit (cfg) port;
    };

    services.wyoming.faster-whisper.servers.default = {
      enable = true;
      uri = "tcp://${cfg.endpoint.host}:${toString cfg.endpoint.port}";

      language = "en";
    };
  };
}
