{ config, pkgs, lib, ... }:

{
  imports = [
    ../../models/t0-smh11ssli-epyc7k62
  ];

  config = {
    system.stateVersion = "24.11";

    custom.defaults = true;
    custom.profiles.devbox = true;
    custom.tang = {
      enable = true;
      unlock.powerOffAfter = 240;
    };
    custom.sched_ext = {
      enable = true;
      scheduler = "scx_lavd";
    };

    ogygia.nebula = {
      groups = [ "legacy-full-access" ];
      pubKey = ''
        -----BEGIN NEBULA X25519 PUBLIC KEY-----
        lK31m9FE2bPrztfQ/UFdtXulyqMUQ+z0JzPbdwb4xEQ=
        -----END NEBULA X25519 PUBLIC KEY-----
      '';
    };

    ## Impermanence
    custom.impermanence = {
      enable = true;
      userExtraFiles.jake = [
        ".ssh/id_rsa"
        ".ssh/id_ecdsa"
      ];
      userExtraDirs.jake = [
        ".local/share/patatt"
      ];
    };

    custom.services.gitea.actions-vm = {
      enable = true;
      instances = 8;
    };

    ## Put spare cycles to use while electricity is free
    custom.services.foldingathome.enable = true;

    # Allow performing emulated builds in QEMU
    boot.binfmt.emulatedSystems = [
      "aarch64-linux"
      "armv7l-linux"
    ];

    ## Syncthing
    custom.syncthing = {
      enable = true;
      baseDir = "/data/users/jake/sync";
    };

    ## General usability
    ### Make podman available for dev tools such as act
    virtualisation = {
      containers.enable = true;
      podman = {
        enable = true;
        dockerCompat = true;
        dockerSocket.enable = true;
      };
    };
    users.users.jake.extraGroups = [ "podman" ];

    ### Mount tracefs to enable tools like scxtop
    fileSystems."/sys/kernel/tracing" = {
      device = "tracefs";
      fsType = "tracefs";
    };

    networking = {
      useNetworkd = true;
      useDHCP = false;
    };
    custom.networking.host = {
      enable = true;
      interface = "eth0";
    };
    systemd.network.links."10-eth0" = {
      matchConfig.PermanentMACAddress = config.custom.network.self.mac;
      linkConfig.Name = "eth0";
    };
    services.resolved.enable = false;
  };
}
