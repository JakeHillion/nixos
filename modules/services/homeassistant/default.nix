{ config, pkgs, lib, ... }:

let
  cfg = config.custom.services.homeassistant;

  acmeApiHost =
    let
      authDns = config.custom.locations.locations.services.authoritative_dns;
    in
    if builtins.isList authDns then builtins.head authDns else authDns;

  iotAddress = device: config.custom.network.devices.${device}.net.iot.ipv4;

  # IoT clients permitted to reach the Home Assistant vhost.
  hassAllowedClients = map iotAddress [
    "hallway-wall-tablet"
    "fph-sat1-lr"
    "bedroom-portal"
    "desk-portal"
  ];

  # Kiosks that Home Assistant signs in without a login.
  kiosks = map iotAddress [
    "hallway-wall-tablet"
    "bedroom-portal"
    "desk-portal"
  ];
in
{
  options.custom.services.homeassistant = {
    enable = lib.mkEnableOption "homeassistant";

    backup = lib.mkOption {
      default = true;
      type = lib.types.bool;
    };
  };

  config = lib.mkIf cfg.enable {
    custom.sidecars = {
      faster-whisper.enable = true;
      piper.enable = true;
    };

    # The caddy vhost below solves DNS-01 challenges against the acme-dns-api on
    # ${acmeApiHost}:8553 over Nebula. Grant that path at the point of use so it
    # doesn't depend on the broad legacy-full-access group (see modules/www/nebula.nix).
    ogygia.nebula.groups = [ "acme-dns-client" ];

    services.home-assistant.configDir = lib.mkIf config.custom.impermanence.enable (lib.mkOverride 999 "/data/home-assistant");

    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ "/var/lib/private/matter-server" ];

    # Shell commands reach the Folding@home hosts over SSH, as the fold user
    # with the key in ~hass/.ssh.
    systemd.services.home-assistant.path = [ pkgs.openssh ];

    # matter-server binds /etc/resolv.conf read-only and refuses to start if the
    # file is absent. On an impermanent /etc it is written by resolvconf during
    # boot, which the upstream ordering (network-online.target only) does not
    # guarantee happens first, and the unit has no Restart= to recover from it.
    systemd.services.matter-server = {
      after = [ "resolvconf.service" ];
      wants = [ "resolvconf.service" ];
      serviceConfig = {
        Restart = "on-failure";
        RestartSec = 5;
      };
    };

    age.secrets = {
      "backups/homeassistant/restic/mig29" = lib.mkIf cfg.backup {
        rekeyFile = ../../../secrets/restic/mig29.age;
        owner = "hass";
        group = "hass";
      };
      "backups/homeassistant/restic/b52" = lib.mkIf cfg.backup {
        rekeyFile = ../../../secrets/restic/b52.age;
        owner = "postgres";
        group = "postgres";
      };

      "homeassistant/secrets.yaml" = {
        file = ../../../secrets/homeassistant/secrets.yaml.age;
        path = "${config.services.home-assistant.configDir}/secrets.yaml";
        owner = "hass";
        group = "hass";
      };

      "homeassistant/pdu_password" = {
        file = ./pdu_password.age;
        owner = "hass";
        group = "hass";
      };
    };

    services = {
      postgresqlBackup = lib.mkIf cfg.backup {
        enable = true;
        compression = "none"; # for better diffing
        databases = [ "homeassistant" ];
      };

      restic.backups = lib.mkIf cfg.backup {
        "homeassistant-config" = {
          user = "hass";
          timerConfig = {
            OnCalendar = "03:00";
            RandomizedDelaySec = "60m";
          };
          repository = "rest:https://restic.${config.ogygia.domain}/mig29";
          passwordFile = config.age.secrets."backups/homeassistant/restic/mig29".path;
          paths = [
            config.services.home-assistant.configDir
          ];
        };
        "homeassistant-database" = {
          user = "postgres";
          timerConfig = {
            OnCalendar = "03:00";
            RandomizedDelaySec = "60m";
          };
          repository = "rest:https://restic.${config.ogygia.domain}/b52";
          passwordFile = config.age.secrets."backups/homeassistant/restic/b52".path;
          paths = [
            "${config.services.postgresqlBackup.location}/homeassistant.sql"
          ];
        };
      };

      caddy = {
        enable = true;

        virtualHosts = {
          "homeassistant.iot.home.jakehillion.me" = {
            listenAddresses = [ config.custom.network.self.net.iot.ipv4 ];
            extraConfig = ''
              tls {
                dns jakehillion {
                  api_endpoint http://${acmeApiHost}:8553
                }
              }

              @blocked not remote_ip ${lib.concatStringsSep " " hassAllowedClients}
              respond @blocked "<h1>Access Denied</h1>" 403

              reverse_proxy http://localhost:8123
            '';
          };
        };
      };

      postgresql = {
        enable = true;
        initialScript = pkgs.writeText "homeassistant-init.sql" ''
          CREATE ROLE "hass" WITH LOGIN;
          CREATE DATABASE "homeassistant" WITH OWNER "hass" ENCODING "utf8";
        '';
      };

      matter-server = {
        enable = true;
        # cryptography rejects one of the DCL's PAA certificates, and the
        # resulting error stops the server starting.
        package = pkgs.python-matter-server.overridePythonAttrs (old: {
          patches = (old.patches or [ ]) ++ [ ../../../patches/matter-server/skip-unparsable-paa-certificates.patch ];
        });
        logLevel = "debug";
        extraArgs = {
          # Only the local Home Assistant talks to this.
          listen-address = "127.0.0.1";
          # OTBR publishes Thread devices via avahi on iot; without this,
          # CHIP picks eth0 and never resolves the OMR-prefix AAAAs.
          primary-interface = "iot";
        };
      };

      home-assistant = {
        enable = true;
        package = pkgs.unstable.home-assistant;

        extraPackages = python3Packages: with python3Packages; [
          psycopg2 # postgresql support
        ];
        extraComponents = [
          "bluetooth"
          "default_config"
          "esphome"
          "fully_kiosk"
          "google_assistant"
          "homekit"
          "matter"
          "met"
          "mobile_app"
          "mqtt"
          "otbr"
          "otp"
          "smartthings"
          "sonos"
          "sun"
          "thread"
          "unifi"
          "wake_on_lan"
          "waze_travel_time"
          "wyoming"
        ];
        customComponents = with pkgs.unstable.home-assistant-custom-components; [
          adaptive_lighting
          ecoflow_cloud
          octopus_energy
        ];
        customLovelaceModules = with pkgs.unstable.home-assistant-custom-lovelace-modules; [
          button-card
        ];

        config = lib.mkMerge [
          {
            default_config = { };

            logger = {
              default = "info";
              logs = {
                "homeassistant.components.matter" = "debug";
                "matter_server" = "debug";
                "chip" = "debug";
                # Logs the config entry, including the account password, at info.
                "custom_components.ecoflow_cloud" = "warning";
              };
            };

            homeassistant = {
              internal_url = "https://homeassistant.iot.home.jakehillion.me";

              auth_providers = [
                { type = "homeassistant"; }
                {
                  type = "trusted_networks";
                  trusted_networks = map (address: "${address}/32") kiosks;
                  trusted_users = lib.genAttrs kiosks (_: "fb4979873ecb480d9e3bb336250fa344");
                  allow_bypass_login = true;
                }
              ];
            };

            recorder = {
              db_url = "postgresql://@/homeassistant";
            };

            http = {
              use_x_forwarded_for = true;
              trusted_proxies = with config.custom.dns.authoritative; [
                "::1"
                ipv4.me.jakehillion.neb.gw.cyclone
              ];
            };

            google_assistant = {
              project_id = "homeassistant-8de41";
              service_account = {
                client_email = "!secret google_assistant_service_account_client_email";
                private_key = "!secret google_assistant_service_account_private_key";
              };
              report_state = true;
              expose_by_default = true;
              exposed_domains = [ "light" ];
              entity_config = {
                "input_boolean.sleep_mode" = { };
              };
            };
            homekit = [{
              filter = {
                include_domains = [ "light" ];
              };
            }];

            bluetooth = { };

            adaptive_lighting =
              let
                common = {
                  min_sunset_time = "21:00";
                };
              in
              [
                ({
                  name = "main lights";
                  lights = [
                    "light.bedroom_lamp"
                    "light.bedroom_light"
                    "light.cubby_light"
                    "light.desk_lamp"
                    "light.hallway_light"
                    "light.living_room_lamp"
                    "light.living_room_light"
                    "light.wardrobe_light"
                  ];
                } // common)
                ({
                  # separate to more vigorously disable and allow the fancy settings
                  name = "hue";
                  lights = [
                    "light.living_room_hue_lamp"
                  ];
                  detect_non_ha_changes = true;
                } // common)
              ];

            sensor = [
              {
                # Time/Date (for automations)
                platform = "time_date";
                display_options = [
                  "date"
                  "date_time_iso"
                ];
              }

              {
                # Living Room Temperature
                platform = "statistics";
                name = "Living Room temperature (rolling average)";
                entity_id = "sensor.living_room_environment_sensor_temperature";
                state_characteristic = "average_linear";
                unique_id = "e86198a8-88f4-4822-95cb-3ec7b2662395";
                max_age = {
                  minutes = 5;
                };
              }
            ];

            input_boolean = {
              sleep_mode = {
                name = "Set house to sleep mode";
                icon = "mdi:sleep";
              };
            };


            # UI managed expansions
            automation = "!include automations.yaml";
            script = "!include scripts.yaml";
            scene = "!include scenes.yaml";
          }

          (import ./servers.nix { inherit config pkgs lib; })
        ];
      };
    };
  };
}
