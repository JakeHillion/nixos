{ config, pkgs, lib, utils, ... }:

let
  cfg = config.custom.tang;

  replyPassword = "${config.boot.initrd.systemd.package}/lib/systemd/systemd-reply-password";

  fqdn = config.networking.fqdn;
  domain = config.ogygia.domain;
  network = config.custom.network;

  group = lib.lists.findSingle
    (g: lib.lists.elem fqdn g.clients)
    (throw "${fqdn} enables tang but is not a client of any group in custom.tang.fleet.groups")
    (throw "${fqdn} is a client of multiple groups in custom.tang.fleet.groups")
    (lib.attrsets.attrValues cfg.fleet.groups);
in
{
  options.custom.tang = {
    enable = lib.mkEnableOption "tang";

    networkingModule = lib.mkOption {
      type = lib.types.str;
    };

    secretFile = lib.mkOption {
      type = with lib.types; nullOr str;
      default = null;
    };

    devices = lib.mkOption {
      type = with lib.types; listOf str;
      default = [ ];
    };

    unlock = {
      retryInterval = lib.mkOption {
        type = lib.types.ints.positive;
        default = 10;
        description = "Seconds between attempts to fetch the disk passphrase from Tang in initrd.";
      };

      powerOffAfter = lib.mkOption {
        type = with lib.types; nullOr ints.positive;
        default = 1800;
        description = ''
          Seconds of retrying after which a host whose disks are still locked
          powers off. `null` retries Tang forever, for hosts that are remote or
          that other machines depend on. The passphrase prompt stays usable
          either way.
        '';
      };
    };

    fleet = {
      servers = lib.mkOption {
        description = ''
          Tang servers by FQDN: the thumbprint of each server's signing key
          (from `tang-show-keys 7654`) and the URLs it is reachable at, keyed
          by how it is reached.
        '';
        readOnly = true;
      };

      groups = lib.mkOption {
        description = ''
          Groups of clients that bind to the same servers. `pins` maps a
          server FQDN to which of its URLs the clients use, `sources` are the
          addresses those servers see the clients connect from.
        '';
        readOnly = true;
      };
    };
  };

  config = lib.mkMerge [
    {
      custom.tang.fleet = {
        servers = {
          "cyclone.gw.${domain}" = {
            thp = "L-njyA01teJse7gxbkBJMc6DuLKrwlvqfrbvKj528m4";
            lan = "http://${network.networks.lan.gateway}:7654";
            wan = "http://51.241.193.85:7654";
          };
          "warlock.cx.${domain}" = {
            thp = "m4sWMYoNuEv1Z5PuWeZ3tUkfFSJCyaeL4WxYWQY6piU";
            lan = "http://${network.devices."warlock.cx".net.lan.ipv4}:7654";
          };
          "stinger.pop.${domain}" = {
            thp = "mk6z2KAxuW1zee0S7D7qOFchgyiyei9XvJaF9pJkqK0";
            lan = "http://${network.devices."stinger.pop".net.lan.ipv4}:7654";
          };
          "phoenix.st.${domain}" = {
            thp = "d35Oie9rV4o26XOenz-ZThhw8nfT3cgVCaXSSAMnQlY";
            lan = "http://${network.devices."phoenix.st".net.lan.ipv4}:7654";
          };
          "boron.cx.${domain}" = {
            thp = "UzoraC1HFiCmhtz6f43N-6sqY77YDHXNi7Eow9RA9D0";
            wan = "http://138.201.252.214:7654";
          };
          "iceman.cx.${domain}" = {
            thp = "nSYmMx9CiJHTLUq4fbduhHQUKLXo7_FeZ6XIR5aiiDM";
            wan = "http://37.27.136.99:7654";
          };
          "goose.pop.${domain}" = {
            thp = "I_6vrL1jjZvNrpxQ1gmTBmiPwxzJYh6gdclTpc1_d60";
            wan = "http://80.229.251.26:7654";
          };
        };

        groups = {
          # Hosts behind cyclone. They only unlock while they can reach the
          # home servers over the LAN, never from the Internet.
          home = {
            pins = {
              "cyclone.gw.${domain}" = "lan";
              "warlock.cx.${domain}" = "lan";
              "stinger.pop.${domain}" = "lan";
              "phoenix.st.${domain}" = "lan";
            };
            clients = [
              "maverick.cx.${domain}"
              "merlin.rig.${domain}"
              "phoenix.st.${domain}"
              "rooster.cx.${domain}"
              "stinger.pop.${domain}"
              "sundown.st.${domain}"
              "warlock.cx.${domain}"
              "wolfman.io.${domain}"
            ];
            sources = [ network.networks.lan.ipv4 ];
          };

          internet = {
            pins = {
              "cyclone.gw.${domain}" = "wan";
              "boron.cx.${domain}" = "wan";
              "iceman.cx.${domain}" = "wan";
              "goose.pop.${domain}" = "wan";
            };
            clients = [
              "boron.cx.${domain}"
              "cyclone.gw.${domain}"
              "goose.pop.${domain}"
              "iceman.cx.${domain}"
              "slider.pop.${domain}"
              "viper.pop.${domain}"
            ];
            sources = [
              "37.27.136.99/32" # iceman
              "138.201.252.214/32" # boron
              "140.238.103.110/32" # slider
              "185.240.111.53/32" # cyclone
              "80.229.251.26/32" # goose
            ];
          };
        };
      };
    }

    (lib.mkIf cfg.enable {
      # networkd's default DUID is derived from the machine ID, which differs
      # between initrd and stage 2 and isn't persisted, so each stage would
      # present a different DHCP client ID. Derive it from the MAC instead.
      systemd.network.config.dhcpV4Config.DUIDType =
        lib.mkIf config.networking.useNetworkd "link-layer";

      boot.initrd = {
        availableKernelModules = [ cfg.networkingModule ];

        # Hosts on networkd in stage 2 run the same networkd configuration in
        # initrd, translated from networking.* by boot.initrd.network.enable,
        # so stage 2 takes over the links exactly as initrd configured them.
        network.enable = config.networking.useNetworkd;

        systemd.network = lib.mkMerge [
          (lib.mkIf config.networking.useNetworkd {
            config.dhcpV4Config.DUIDType = "link-layer";
          })

          # Hosts on scripted networking get networkd configured directly. The
          # translation doesn't tolerate scripted-only route schemas (e.g. a
          # string metric in a route's options).
          (lib.mkIf (!config.networking.useNetworkd) {
            enable = true;
            # Fallback DHCP on the tang interface. Hosts that set a static
            # `ip=...` kernel parameter get a higher-priority 91-*.network from
            # systemd-network-generator that wins over this 99-*.
            networks."99-tang-dhcp" = {
              matchConfig.Driver = cfg.networkingModule;
              networkConfig.DHCP = "yes";
            };
          })
        ];

        # Only for the clevis tooling. Devices handed to boot.initrd.clevis get
        # a single attempt that leaves systemd-cryptsetup an empty key file
        # when Tang is unreachable.
        clevis = {
          enable = true;
          useTang = true;
        };

        secrets."/etc/clevis/tang.jwe" = cfg.secretFile;

        systemd.storePaths = [ replyPassword ];

        # An ask-password agent beside the console one: systemd-cryptsetup
        # prompts for the passphrase straight away, and whichever of Tang and
        # the console answers first unlocks the disk.
        systemd.services.tang-unlock = {
          description = "Unlock Disks with a Passphrase from Tang";
          wantedBy = builtins.map
            (dev: "systemd-cryptsetup@${utils.escapeSystemdPath dev}.service")
            cfg.devices;
          wants = [ "network-online.target" ];
          after = [ "network-online.target" ];
          before = [ "initrd-switch-root.target" "shutdown.target" ];
          conflicts = [ "initrd-switch-root.target" "shutdown.target" ];
          unitConfig = {
            DefaultDependencies = false;
            FailureAction = lib.mkIf (cfg.unlock.powerOffAfter != null) "poweroff";
          };
          serviceConfig.RuntimeMaxSec = lib.mkIf (cfg.unlock.powerOffAfter != null) cfg.unlock.powerOffAfter;
          environment = {
            DEVICES = lib.strings.concatStringsSep " " cfg.devices;
            RETRY_INTERVAL = toString cfg.unlock.retryInterval;
            REPLY_PASSWORD = replyPassword;
          };
          script = builtins.readFile ./unlock.sh;
        };
      };

      ogygia.clevis = {
        enable = true;
        secretFile = cfg.secretFile;
        spec = {
          t = 1;
          pins.tang = lib.attrsets.mapAttrsToList
            (server: via: {
              url = cfg.fleet.servers.${server}.${via};
              inherit (cfg.fleet.servers.${server}) thp;
            })
            (lib.attrsets.removeAttrs group.pins [ fqdn ]);
        };
      };
    })
  ];
}
