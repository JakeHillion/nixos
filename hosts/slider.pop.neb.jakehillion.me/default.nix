{ config, pkgs, lib, ... }:

{
  imports = [
    ../../models/t0-oci
  ];

  config = {
    system.stateVersion = "25.05";

    custom.defaults = true;
    ogygia.updated.settings.activate.allow_reboot = true;
    custom.locations.autoServe = true;

    ogygia.nebula = {
      groups = [ "legacy-full-access" ];
      pubKey = ''
        -----BEGIN NEBULA X25519 PUBLIC KEY-----
        KTR7RgldyK19cKMSgmAgnrn+YZZ9+x8SLV+Dvn2NR2Q=
        -----END NEBULA X25519 PUBLIC KEY-----
      '';
    };

    custom.tang = {
      enable = true;
      unlock.powerOffAfter = null;
    };

    # Accept remote builds
    custom.services.nix-remote-builder = {
      enable = true;
      authorizedHosts = [
        "iceman.cx.neb.jakehillion.me"
        "maverick.cx.neb.jakehillion.me"
        "rooster.cx.neb.jakehillion.me"
        "bob.lt.neb.jakehillion.me"
        "merlin.rig.neb.jakehillion.me"
      ];
    };

    # Knot DNS - public listen address
    services.knot.settings.server.listen = [
      "10.0.0.24@53"
    ];

    services.resolved.enable = false;

    # Networking
    networking = {
      useNetworkd = true;
      usePredictableInterfaceNames = false;
      interfaces.eth0 = {
        ipv4.addresses = [{
          address = "10.0.0.24";
          prefixLength = 24;
        }];
      };
      defaultGateway = {
        address = "10.0.0.1";
        interface = "eth0";
      };

      firewall = {
        allowedTCPPorts = lib.mkForce [
          22 # SSH
          53 # DNS
        ];
        allowedUDPPorts = lib.mkForce [
          53 # DNS
        ];
      };
    };
  };
}
