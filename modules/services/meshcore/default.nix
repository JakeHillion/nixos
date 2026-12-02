{ config, pkgs, lib, ... }:

let
  cfg = config.custom.services.meshcore;

  script = pkgs.writers.writePython3 "meshcore-journal"
    {
      libraries = with pkgs.python3Packages; [ meshcore systemd-python ];
    }
    (builtins.readFile ./meshcore_journal.py);
in
{
  options.custom.services.meshcore = {
    enable = lib.mkEnableOption "MeshCore companion node logging";
  };

  config = lib.mkIf cfg.enable {
    age.secrets."meshcore/telemetry-target".rekeyFile = ./telemetry-target.agent.age;

    # The Heltec V4 uses the ESP32-S3's built-in USB serial, whose IDs every
    # ESP32-S3 shares, so match this board by the MAC it reports as its serial.
    services.udev.extraRules = ''
      SUBSYSTEM=="tty", ATTRS{idVendor}=="303a", ATTRS{idProduct}=="1001", ATTRS{serial}=="D4:05:92:55:19:D8", SYMLINK+="meshcore"
    '';

    systemd.services.meshcore = {
      description = "Log MeshCore traffic to the journal";
      wantedBy = [ "dev-meshcore.device" ];
      bindsTo = [ "dev-meshcore.device" ];
      after = [ "dev-meshcore.device" ];
      serviceConfig = {
        ExecStart = "${script} --port /dev/meshcore --telemetry-target-file %d/telemetry-target --telemetry-interval 300";
        DynamicUser = true;
        SupplementaryGroups = [ "dialout" ];
        LoadCredential = "telemetry-target:${config.age.secrets."meshcore/telemetry-target".path}";
        Restart = "always";
        RestartSec = 10;
      };
    };
  };
}
