{ config, pkgs, lib, ... }:

{
  imports = [
    ./hardware-configuration.nix
  ];

  config = {
    system.stateVersion = "23.11";

    boot.loader.systemd-boot.enable = true;
    boot.loader.efi.canTouchEfiVariables = true;

    custom.defaults = true;
    custom.profiles.laptop = true;

    environment.etc."merge-queue-test".source = pkgs.runCommand "merge-queue-test" { } "exit 1";

    ogygia.nebula = {
      groups = [ "legacy-full-access" ];
      pubKey = ''
        -----BEGIN NEBULA X25519 PUBLIC KEY-----
        FbRoBSI8ETeA40d3mjxo1pQW2soFOtRmpWPekLUy/Q0=
        -----END NEBULA X25519 PUBLIC KEY-----
      '';
    };

    ## Impermanence
    custom.impermanence = {
      enable = true;

      userExtraFiles.jake = [
        ".ssh/id_ecdsa_sk_keys"
      ];
    };

    ## WiFi
    age.secrets."wifi/be.lt.${config.ogygia.domain}" = {
      file = ../../secrets/wifi/be.lt.${config.ogygia.domain}.age;
      owner = "wpa_supplicant";
      group = "wpa_supplicant";
    };
    networking.wireless = {
      enable = true;
      secretsFile = config.age.secrets."wifi/be.lt.${config.ogygia.domain}".path;

      networks = {
        "Hillion WPA3 Network".pskRaw = "ext:HILLION_WPA3_NETWORK_PSK";
      };
    };

    ## Desktop
    custom.users.jake.password = true;
    custom.desktop.sway.enable = true;

    security.sudo.wheelNeedsPassword = lib.mkForce true;

    ## Enable btrfs compression
    fileSystems."/data".options = [ "compress=zstd" ];
    fileSystems."/nix".options = [ "compress=zstd" ];

    ## Syncthing
    custom.syncthing = {
      enable = true;
      baseDir = "/data/users/jake/sync";
    };

    ## Networking
    networking.firewall = {
      allowedTCPPorts = lib.mkForce [
        22 # SSH
      ];
      allowedUDPPorts = lib.mkForce [ ];
      interfaces = {
        eth0 = {
          allowedTCPPorts = lib.mkForce [
          ];
          allowedUDPPorts = lib.mkForce [
          ];
        };
        iot = {
          allowedTCPPorts = lib.mkForce [
          ];
          allowedUDPPorts = lib.mkForce [
          ];
        };
      };
    };
  };
}
