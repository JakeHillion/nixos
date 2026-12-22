{ config, pkgs, lib, ... }:

let
  cfg = config.custom.services.hearthd;

  # Secrets managed via agenix-rekey. Each entry registers an
  # age.secrets."hearthd/<name>".rekeyFile pointing at <name>.age, and its
  # decrypted path is appended to services.hearthd.secretConfigs below.
  #
  # aliases.toml holds the [aliases] for nodes whose integration key is a
  # device address (Zigbee IEEE addresses and the like). hearthd merges it with
  # the public aliases in services.hearthd.config below.
  rekeySecrets = [ "ecoflow.toml" "aliases.toml" "apc.toml.agent" "anker_solix.toml" ];

  acmeApiHost =
    let
      authDns = config.custom.locations.locations.services.authoritative_dns;
    in
    if builtins.isList authDns then builtins.head authDns else authDns;

  # One kiosk per template in ./portals, named after its file: bedroom.json is
  # the kiosk that polls /extra/portals/bedroom/state. Dropping a template in is
  # the whole act of adding a kiosk. Every kiosk is served the same state;
  # `template` is the only thing that distinguishes them.
  kiosks =
    let
      dir = ./portals;
    in
    lib.mapAttrs'
      (file: _: lib.nameValuePair (lib.removeSuffix ".json" file) {
        template = dir + "/${file}";
      })
      (lib.filterAttrs (file: type: type == "regular" && lib.hasSuffix ".json" file)
        (builtins.readDir dir));

  # Portal dashboard server: serves /state and /template/<hash> for Portals,
  # pulling live light state from the colocated hearthd. Exposed on the IoT
  # vhost under /extra/portals/ (see caddy below).
  portalsPort = 8566;

  kioskTemplateArgs = lib.concatStringsSep " "
    (lib.mapAttrsToList (name: k: "--template ${name}=${k.template}") kiosks);

  # The screen shapes the kiosks come in. Every wallpaper is rendered once per
  # class, and each class's set is served under its own prefix, so a kiosk only
  # ever fetches frames already cropped to its own screen. A template picks its
  # class by the prefix in its `photos` URLs.
  screenClasses = {
    landscape = { width = 1280; height = 800; };
    portrait = { width = 800; height = 1280; };
  };

  # Portal screensavers are pre-rendered from Apple dynamic-desktop HEICs held on
  # the NAS (wallpapers.${domain}). Each HEIC packs every time-of-day frame into
  # one >100 MiB container; the Portals are tiny, so we render each frame to a
  # class-sized JPEG and emit per-frame sun-elevation metadata, served read-only
  # under /static/screensavers/<class>/<slug>/ (see caddy below) so the Portal
  # never touches the HEICs. To add or drop a wallpaper, edit this set;
  # `nix store prefetch-file <url>` gives the hash.
  wallpaperBaseUrl = "https://wallpapers.${config.ogygia.domain}/JetsonCreative/24_Hour_Naturescapes";
  wallpapers = {
    "canyonlands" = { file = "24hr-Canyonlands-2.heic"; sha256 = "1d07b3df6702a2ac87709096658a05a29805c8e9c142fec74d97a1b1faddd755"; };
    "catalina-little-harbor" = { file = "24hr-CatalinaLittleHarbor.heic"; sha256 = "472b7defddd3435cca5f28927dd90b95131a0ffcecd29ddc52c9015e674baa4c"; };
    "glacier" = { file = "24hr-Glacier.heic"; sha256 = "ab2e8fa11cc6f94f25738842419baf7e48c182bbd74fd35d66c4284fe129a65a"; };
    "yosemite-lukens" = { file = "24hr-YosemiteLukens.heic"; sha256 = "5f5890445b61448ebc5eb025cc34af9aa58e365f3545ee9f08be1912ae901687"; };
    "oxenhope" = { file = "24hr-Oxenhope.heic"; sha256 = "fcbdeb306b64cff674b0d9cb61b7cc0bf1d12518294d50b04a99d53930b4fd13"; };
    "joshua-tree" = { file = "24hr-JoshuaTree.heic"; sha256 = "df8a33d880022f6c5220a225d1cc3113f6b45d8f4ab801a5f7a4fddd3170205a"; };
  };

  renderWallpaper = class: c: name: w: ''
    python3 ${./screensavers/build.py} --width ${toString c.width} --height ${toString c.height} ${pkgs.fetchurl {
      url = "${wallpaperBaseUrl}/${w.file}";
      inherit (w) sha256;
    }} "$out/${class}/${name}"
  '';

  renderClass = class: c:
    lib.concatStringsSep "\n"
      (lib.mapAttrsToList (renderWallpaper class c) wallpapers);

  screensavers = pkgs.runCommand "hearthd-screensavers"
    {
      nativeBuildInputs = [ pkgs.imagemagick pkgs.exiftool pkgs.python3 ];
    } ''
    mkdir -p "$out"
    ${lib.concatStringsSep "\n" (lib.mapAttrsToList renderClass screenClasses)}
  '';
in
{
  options.custom.services.hearthd = {
    enable = lib.mkEnableOption "hearthd";
  };

  config = lib.mkIf cfg.enable {
    custom.sidecars.faster-whisper.enable = true;

    age.secrets = lib.mkMerge [
      (builtins.listToAttrs (map
        (name: {
          name = "hearthd/${name}";
          value.rekeyFile = ./. + "/${name}.age";
        })
        rekeySecrets))
      {
        "hearthd/locations.toml".file = ./locations.toml.age;
        "hearthd/mqtt.toml".file = ./mqtt.toml.age;
      }
    ];

    # The caddy vhost below solves DNS-01 challenges against the acme-dns-api on
    # ${acmeApiHost}:8553 over Nebula. Grant that path at the point of use so it
    # doesn't depend on the broad legacy-full-access group (see modules/www/nebula.nix).
    ogygia.nebula.groups = [ "acme-dns-client" ];

    custom.www.nebula = {
      enable = true;
      virtualHosts."hearthd.${config.ogygia.domain}".extraConfig = ''
        reverse_proxy http://127.0.0.1:8565
      '';
    };

    services.caddy = {
      enable = true;

      virtualHosts."hearthd.iot.home.jakehillion.me" = {
        listenAddresses = [ config.custom.network.self.net.iot.ipv4 ];
        extraConfig = ''
          tls {
            dns jakehillion {
              api_endpoint http://${acmeApiHost}:8553
            }
          }

          handle_path /extra/portals/* {
            reverse_proxy http://127.0.0.1:${toString portalsPort}
          }

          handle_path /static/screensavers/* {
            root * ${screensavers}
            file_server
          }

          handle {
            # The Portal app commands nodes at /v1/entities/<name>/command;
            # hearthd serves the same command at /v1/nodes/<name>/command.
            uri path_regexp ^/v1/entities/ /v1/nodes/
            reverse_proxy http://127.0.0.1:8565
          }
        '';
      };
    };

    systemd.services.hearthd-portals = {
      description = "hearthd portal dashboard server";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" "hearthd.service" ];
      serviceConfig = {
        ExecStart = "${pkgs.python3}/bin/python3 ${./portals/serve.py} ${kioskTemplateArgs} --host 127.0.0.1 --port ${toString portalsPort} --hearthd http://127.0.0.1:8565";
        DynamicUser = true;
        Restart = "on-failure";
        RestartSec = 5;

        # Hardening: the server reads only its Nix-store template and talks to
        # the local hearthd over loopback, so lock everything else down.
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" ];
      };
    };

    systemd.services.hearthd-s2000-schedule = {
      description = "Set the S2000's mode for the time of day";
      after = [ "hearthd.service" ];
      # hearthd only has the node while its Bluetooth link is up, so keep
      # trying until it takes.
      startLimitIntervalSec = 0;
      serviceConfig = {
        Type = "oneshot";
        # Standard mode passes the grid through and charges the battery;
        # self-consumption carries the load from the battery, down to its reserve.
        ExecStart = lib.getExe (pkgs.writeShellApplication {
          name = "hearthd-s2000-schedule";
          runtimeInputs = with pkgs; [ coreutils curl ];
          text = ''
            case "$(TZ=Europe/London date +%-H)" in
              4 | 5 | 6 | 13 | 14 | 15 | 22 | 23)
                echo "charging: standard mode"
                mode=0
                ;;
              *)
                echo "discharging: self-consumption mode"
                mode=2
                ;;
            esac

            curl -sSf --max-time 60 -H 'Content-Type: application/json' -d '{"endpoint":7,"command":{"cluster":"ModeSelect","command":{"ChangeToMode":{"new_mode":'"$mode"'}}}}' http://127.0.0.1:8565/v1/nodes/s2000/command
          '';
        });
        Restart = "on-failure";
        RestartSec = 30;
        DynamicUser = true;
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        NoNewPrivileges = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" ];
      };
    };

    # Discharging starts on the hour, and the mode is set again at boot.
    systemd.timers.hearthd-s2000-schedule = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnBootSec = "1m";
        OnCalendar = [ "07:00 Europe/London" "16:00 Europe/London" "00:00 Europe/London" ];
        AccuracySec = "1s";
      };
    };

    # Charging starts 5 to 15 minutes into each window, to spread the load on
    # the grid.
    systemd.timers.hearthd-s2000-charge = {
      wantedBy = [ "timers.target" ];
      timerConfig = {
        OnCalendar = [ "04:05 Europe/London" "13:05 Europe/London" "22:05 Europe/London" ];
        RandomizedDelaySec = "10m";
        Unit = "hearthd-s2000-schedule.service";
      };
    };

    environment.systemPackages = [ config.services.hearthd.package ];

    services.hearthd = {
      enable = true;

      secretConfigs =
        (map (name: config.age.secrets."hearthd/${name}".path) rekeySecrets)
        ++ (with config.age; [
          secrets."hearthd/locations.toml".path
          secrets."hearthd/mqtt.toml".path
        ]);
      config = {
        logging = {
          level = "info";
          overrides = {
            "hearthd" = "debug";
          };
        };

        locations.default = "home";

        # Aliases whose keys are safe to publish. Those keyed by device
        # address live in the aliases.toml secret.
        aliases = {
          weather_home = { integration = "metno"; key = "home"; };

          phoenix_power = { integration = "apc"; key = "rack/1"; };
          rooster_power = { integration = "apc"; key = "rack/2"; };
          stinger_power = { integration = "apc"; key = "rack/3"; };
          warlock_power = { integration = "apc"; key = "rack/4"; };
          darkstar_power = { integration = "apc"; key = "rack/6"; };
          maverick_power = { integration = "apc"; key = "rack/7"; };
        };

        http = {
          listen = "127.0.0.1";
          port = 8565;
        };

        kiosks = lib.genAttrs [ "bedroom" "desk" "hallway" ] (name: {
          template = "${./kiosks + "/${name}.json"}";
        });

        voice.transcriber = config.custom.sidecars.faster-whisper.endpoint;

        integrations.mqtt = {
          broker = "mqtt.home.${config.ogygia.domain}";
          port = 1883;
          client_id = "hearthd";
          discovery_prefix = "homeassistant";
          username = "hearthd";
        };

        integrations.metno = {
          locations = [ "home" ];
        };

        integrations.sun = {
          locations = [ "home" ];
        };

        integrations.anker_solix.devices.s2000 = {
          model = "s2000";
          adapter = "hci0";
        };

        integrations.snapcast = {
          host = "::1";
          port = 1705;
        };

        integrations.apc.pdus.rack = {
          model = "apc_ap7921";
          host = config.custom.network.devices.apc-ap7921.net.lan.ipv4;
          outlets."3".switchable = false;
          outlets."5".enabled = false;
          outlets."8".enabled = false;
        };
      };
    };
  };
}
