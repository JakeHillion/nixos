{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.christmas-olympics;

  user = "christmas-olympics";
  origin = "http://localhost:${toString cfg.port}";

  kiosk = pkgs.writeShellScript "christmas-olympics-kiosk" ''
    exec ${lib.getExe pkgs.chromium} \
      --kiosk --no-first-run --ozone-platform=wayland \
      --user-data-dir="$HOME/chromium" \
      --autoplay-policy=no-user-gesture-required \
      --remote-debugging-port=9222 \
      --enable-logging=stderr \
      ${origin}
  '';

  unmute = "${lib.getExe' pkgs.v4l-utils "v4l2-ctl"} --set-ctrl=mute=0 -d";
in
{
  options.custom.services.christmas-olympics = {
    enable = lib.mkEnableOption "christmas-olympics";

    port = lib.mkOption {
      type = lib.types.port;
      default = 8099;
    };
  };

  config = lib.mkIf cfg.enable {
    users.users.${user} = {
      uid = config.ids.uids.christmas-olympics;
      isSystemUser = true;
      group = user;
      home = "/var/lib/${user}";
      createHome = true;
      extraGroups = [ "audio" "video" ];
    };
    users.groups.${user}.gid = config.ids.gids.christmas-olympics;

    services.static-web-server = {
      enable = true;
      listen = "127.0.0.1:${toString cfg.port}";
      root = ./test;
    };

    services.cage = {
      enable = true;
      inherit user;
      program = kiosk;
      restartIfChanged = true;
      environment = {
        # It has to start with no keyboard or mouse plugged in
        WLR_LIBINPUT_NO_DEVICES = "1";
        # A system user's session doesn't start PipeWire otherwise
        XDG_SESSION_CLASS = "user";
      };
    };
    systemd.services.cage-tty1 = {
      # A live switch doesn't start graphical.target
      wantedBy = [ "multi-user.target" ];
      wants = [ "static-web-server.socket" ];
      after = [ "static-web-server.socket" ];
      serviceConfig = {
        # For a device that was there before the udev rule was
        ExecStartPre = "-${unmute} /dev/video0";
        Restart = "always";
        RestartSec = "2s";
      };
    };

    programs.chromium = {
      enable = true;
      extraOpts = {
        AudioCaptureAllowedUrls = [ origin ];
        VideoCaptureAllowedUrls = [ origin ];
      };
    };

    security.rtkit.enable = true;
    services.pipewire = {
      enable = true;
      alsa.enable = true;
      pulse.enable = true;
    };

    # The driver mutes the capture device each time it appears
    services.udev.extraRules = ''
      ACTION=="add", SUBSYSTEM=="video4linux", ATTRS{idVendor}=="1f4d", ATTRS{idProduct}=="1abe", KERNEL=="video*", RUN+="${unmute} $devnode"
    '';
  };
}
