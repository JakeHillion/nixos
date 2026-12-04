{ config, pkgs, lib, ... }:

{
  imports = [
    ./disko.nix
    ./hardware-configuration.nix
  ];

  config = {
    system.stateVersion = "24.05";

    boot.loader.systemd-boot.enable = true;
    boot.loader.efi.canTouchEfiVariables = true;

    custom.defaults = true;
    custom.locations.autoServe = true;
    custom.impermanence.enable = true;

    ogygia.nebula = {
      groups = [ "legacy-full-access" ];
      pubKey = ''
        -----BEGIN NEBULA X25519 PUBLIC KEY-----
        tKsz6tQke2pxIpxnZrqtERvTLNAbAUzC7w1pAKprITg=
        -----END NEBULA X25519 PUBLIC KEY-----
      '';
    };

    custom.tang = {
      enable = true;
      networkingModule = "r8169";
      secretFile = "/data/disk_encryption.jwe";
      devices = [ "disk0-crypt" ];
    };


    hardware = {
      bluetooth.enable = true;
    };

    # Networking
    networking.useNetworkd = true;
    custom.networking.host = {
      enable = true;
      interface = "eth0";
    };
    # The kernel names the NIC enp1s0. Stage 2's .link files are also used in
    # initrd, so it is eth0 from boot.
    systemd.network.links."10-eth0" = {
      matchConfig.PermanentMACAddress = config.custom.network.self.mac;
      linkConfig.Name = "eth0";
    };
    # networkd stops accepting RAs when forwarding is on, which OTBR turns on
    # for the Thread mesh. On iot, OTBR's backbone, networkd also installs the
    # routes other border routers advertise.
    systemd.network.networks = {
      "40-eth0".networkConfig.IPv6AcceptRA = true;
      "40-iot".networkConfig.IPv6AcceptRA = true;
    };

    # Use local dnsmasq as caching resolver
    services.resolved.enable = false;
    networking.nameservers = lib.mkForce [ "127.0.0.1" ];

    # Configure dnsmasq as local caching DNS resolver
    services.dnsmasq = {
      enable = true;
      settings = {
        # Use external DNS servers for upstream resolution
        server = [ "1.1.1.1" "8.8.8.8" ];
        # Cache settings - larger cache for better performance
        cache-size = 10000;
        # Only bind to localhost to prevent external access
        listen-address = [ "127.0.0.1" "::1" ];
        bind-interfaces = true;
        # Don't read /etc/resolv.conf
        no-resolv = true;
        # Log queries for debugging (remove if not needed)
        log-queries = true;
      };
    };

    networking.firewall = {
      allowedTCPPorts = lib.mkForce [
        22 # SSH
      ];
      allowedUDPPorts = lib.mkForce [ ];
      interfaces = {
        eth0 = {
          allowedTCPPorts = lib.mkForce [
            80 # HTTP 1-2
            443 # HTTPS 1-2
            1400 # HA Sonos
            5000 # snapcast AirPlay 2 RTSP/control (shairport-sync)
            5354 # snapcast Spotify Connect (go-librespot zeroconf)
            7654 # Tang
            21063 # HomeKit
          ];
          allowedUDPPorts = lib.mkForce [
            319 # snapcast AirPlay 2 PTP (nqptp)
            320 # snapcast AirPlay 2 PTP (nqptp)
            443 # HTTP 3
            5353 # HomeKit / mDNS
            49191 # OTBR MeshCoP BorderAgent
          ];
          # AirPlay 2 binds dynamically-assigned ephemeral ports for its event,
          # audio, control and timing channels. udp_port_base/range only pin
          # AirPlay 1, so AP2's ports can't be constrained; open the kernel
          # ephemeral range on the trusted LAN so the sender can reach whatever
          # shairport-sync picks per session.
          allowedTCPPortRanges = [
            { from = 32768; to = 60999; } # snapcast AirPlay 2 dynamic ports
          ];
          allowedUDPPortRanges = [
            { from = 32768; to = 60999; } # snapcast AirPlay 2 dynamic ports
          ];
        };
        iot = {
          allowedTCPPorts = lib.mkForce [
            80 # HTTP 1-2
            443 # HTTPS 1-2
            1704 # snapcast client stream
            1705 # snapcast control port
          ];
          allowedUDPPorts = lib.mkForce [
            443 # HTTP 3
            5353 # mDNS (OTBR / Thread SRP)
          ];
        };
      };
    };
  };
}
