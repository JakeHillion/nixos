{ config, pkgs, lib, ... }:

{
  imports = [
    ../../models/t0-gpd-pocket-4
  ];

  config = {
    system.stateVersion = "25.05";

    custom.defaults = true;
    custom.profiles.devbox = true;

    ogygia.nebula = {
      groups = [ "legacy-full-access" ];
      pubKey = ''
        -----BEGIN NEBULA X25519 PUBLIC KEY-----
        P2Gg44sdLtmFj+GnmBkkwg+BlDswRQFixBY3TfE9d3Y=
        -----END NEBULA X25519 PUBLIC KEY-----
      '';
    };
    custom.home.neomutt.backup = false;
    custom.sched_ext = {
      enable = true;
      scheduler = "scx_lavd";
    };

    ## Run latest kernel for sched_ext
    boot.kernelPackages = pkgs.linuxPackages_latest;

    # Extra packages
    environment.systemPackages = with pkgs; [
      vlc # for using the inbuilt KVM
      obsidian
    ];

    ## Impermanence
    custom.impermanence = {
      enable = true;

      userExtraFiles.jake = [
        ".ssh/id_ecdsa"
        ".ssh/id_rsa"
      ];
    };

    ## Bluetoooth
    hardware.bluetooth.enable = true;
    services.blueman.enable = true;

    ## Desktop
    custom.users.jake.password = true;
    custom.desktop.sway.enable = true;
    custom.desktop.automount.enable = true;
    custom.games.steam.enable = true;

    security.sudo.wheelNeedsPassword = lib.mkForce true;

    ## Syncthing
    custom.syncthing = {
      enable = true;
      baseDir = "/data/users/jake/sync";
    };

    ## Networking
    networking.useNetworkd = true;

    networking.firewall = {
      allowedTCPPorts = lib.mkForce [
        22 # SSH
      ];
      allowedUDPPorts = lib.mkForce [ ];
    };

    services.resolved.enable = false;
  };
}
