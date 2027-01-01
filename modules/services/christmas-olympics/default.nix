{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.christmas-olympics;

  domain = "olympics.home.jakehillion.me";
  address = "10.73.136.8";
  acmeApiHost = lib.head config.custom.locations.locations.services.authoritative_dns;

  user = "christmas-olympics";
  origin = "http://localhost:${toString cfg.appPort}";

  fixedFrameRate = pkgs.runCommandCC "fixed-frame-rate.so" { } "$CC -shared -fPIC -O2 -Wall -o $out ${./fixed-frame-rate.c}";

  kiosk = pkgs.writeShellScript "christmas-olympics-kiosk" ''
    # Chromium spins without opening the page if it starts with no screen
    until ${lib.getExe pkgs.gnugrep} -qx connected /sys/class/drm/card*-*/status; do
      ${lib.getExe' pkgs.coreutils "sleep"} 1
    done
    # It would stay on its error page
    until ${lib.getExe pkgs.curl} -sf -o /dev/null ${origin}/healthz; do
      ${lib.getExe' pkgs.coreutils "sleep"} 1
    done
    LD_PRELOAD=${fixedFrameRate} exec ${lib.getExe pkgs.chromium} \
      --kiosk --no-first-run --ozone-platform=wayland \
      --user-data-dir="$HOME/chromium" \
      --autoplay-policy=no-user-gesture-required \
      --remote-debugging-port=9222 \
      --enable-logging=stderr \
      ${origin}/main
  '';

  update = pkgs.writeShellApplication {
    name = "christmas-olympics-update";
    runtimeInputs = [ config.nix.package pkgs.curl pkgs.git pkgs.hostname pkgs.jq pkgs.openssh ];
    runtimeEnv = {
      FLAKE = cfg.flake;
      PORT = cfg.appPort;
    };
    text = builtins.readFile ./update.sh;
  };

  watchdog = pkgs.writeShellApplication {
    name = "christmas-olympics-watchdog";
    runtimeInputs = [ pkgs.curl pkgs.jq ];
    runtimeEnv.PORT = cfg.appPort;
    text = builtins.readFile ./watchdog.sh;
  };

  # A PAL picture decoded as SECAM is black and white
  prepare = "${lib.getExe' pkgs.v4l-utils "v4l2-ctl"} --set-standard=pal --set-ctrl=mute=0 -d";
in
{
  options.custom.services.christmas-olympics = {
    enable = lib.mkEnableOption "christmas-olympics";

    appPort = lib.mkOption {
      type = lib.types.port;
      default = 8098;
      description = "Local port of the app";
    };

    interface = lib.mkOption {
      type = lib.types.str;
      default = "enp1s0";
      description = "Interface the app is served to the local network on";
    };

    flake = lib.mkOption {
      type = lib.types.str;
      default = "git+ssh://git@ssh.gitea.hillion.co.uk/JakeHillion/christmas-olympics.git";
      description = "Flake reference the app is built from";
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

    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [
      "/var/lib/christmas-olympics-update"
      "/var/lib/private/christmas-olympics-server"
    ];

    # The app is closed source, so it can't be an input of this flake. It is
    # built on this host with a deploy key that the first run generates.
    environment.systemPackages = [ update ];
    systemd.services.christmas-olympics-update = {
      after = [ "network-online.target" ];
      wants = [ "network-online.target" ];
      restartIfChanged = false;
      serviceConfig = {
        Type = "oneshot";
        StateDirectory = "christmas-olympics-update";
        StateDirectoryMode = "0700";
        ExecStart = lib.getExe update;
      };
    };
    systemd.timers.christmas-olympics-update = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnActiveSec = "10s";
        OnUnitInactiveSec = "1m";
        AccuracySec = "1s";
      };
    };

    systemd.services.christmas-olympics-server = {
      wantedBy = [ "multi-user.target" ];
      unitConfig.ConditionPathExists = "/nix/var/nix/profiles/christmas-olympics";
      serviceConfig = {
        DynamicUser = true;
        StateDirectory = [ "christmas-olympics-server" "christmas-olympics-server/state" ];
        EnvironmentFile = config.age.secrets."christmas-olympics/admin.env".path;
        ExecStart = "/nix/var/nix/profiles/christmas-olympics/bin/christmas-olympics --listen 127.0.0.1:${toString cfg.appPort} --state-dir %S/christmas-olympics-server/state --hold-file %S/christmas-olympics-server/hold";
        Restart = "always";
        RestartSec = "1s";
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateDevices = true;
      };
    };

    age.secrets."christmas-olympics/admin.env".rekeyFile = ./admin.env.agent.age;

    networking.firewall.interfaces.${cfg.interface} = {
      allowedTCPPorts = [ 80 443 ];
      # Chromecasts announce themselves over mDNS
      allowedUDPPorts = [ 5353 ];
    };
    services.caddy = {
      enable = true;
      globalConfig = ''
        email acme@hillion.co.uk
      '';
      virtualHosts.${domain} = {
        listenAddresses = [ address ];
        extraConfig = ''
          tls {
            dns jakehillion {
              api_endpoint http://${acmeApiHost}:8553
            }
          }

          @local path /main /main/* /healthz
          handle @local {
            respond 404
          }

          handle {
            reverse_proxy http://127.0.0.1:${toString cfg.appPort}
          }
        '';
      };
    };
    systemd.services.caddy = {
      after = [ "nebula-online@ogygia.service" ];
      wants = [ "nebula-online@ogygia.service" ];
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
    # Every switch starts it again, which stops cage
    systemd.services."getty@tty1".enable = false;
    systemd.services."autovt@tty1".enable = false;
    systemd.services.cage-tty1 = {
      # A live switch doesn't start graphical.target
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        # For a device that was there before the udev rule was
        ExecStartPre = "-${prepare} /dev/video0";
        Restart = "always";
        RestartSec = "2s";
      };
    };

    systemd.services.christmas-olympics-watchdog = {
      wantedBy = [ "multi-user.target" ];
      serviceConfig = {
        ExecStart = lib.getExe watchdog;
        Restart = "always";
      };
    };

    systemd.services.christmas-olympics-cast = {
      wantedBy = [ "multi-user.target" ];
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];
      startLimitIntervalSec = 0;
      serviceConfig = {
        DynamicUser = true;
        ExecStart = "${lib.getExe (pkgs.python3.withPackages (p: [ p.pychromecast ]))} ${./cast.py} Chromecast https://${domain}/second ${address}";
        Restart = "always";
        RestartSec = "5s";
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
      # The default buffer runs dry every few minutes, and the TV goes quiet
      # while the stream restarts
      wireplumber.extraConfig."50-christmas-olympics"."monitor.alsa.rules" = [{
        matches = [{ "node.name" = "~alsa_output.*hdmi.*"; }];
        actions.update-props."api.alsa.headroom" = 1024;
      }];
    };

    # The driver starts the capture device muted each time it appears
    services.udev.extraRules = ''
      ACTION=="add", SUBSYSTEM=="video4linux", ATTRS{idVendor}=="1f4d", ATTRS{idProduct}=="1abe", KERNEL=="video*", RUN+="${prepare} $devnode"
    '';
  };
}
