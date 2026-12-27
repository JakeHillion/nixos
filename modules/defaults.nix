{ pkgs, nixpkgs-unstable, lib, config, agenix-rekey, ... }:

{
  options.custom.defaults = lib.mkEnableOption "defaults";

  config = lib.mkIf config.custom.defaults {
    boot.initrd.systemd.enable = lib.mkDefault true;

    hardware.enableAllFirmware = true;
    nix = {
      settings = {
        auto-optimise-store = true;
        experimental-features = [ "nix-command" "flakes" ];
        trusted-users = [ config.custom.user ];
      };
      gc = {
        automatic = true;
        dates = "weekly";
        options = "--delete-older-than 90d";
      };
    };
    nixpkgs.config.allowUnfree = true;

    time.timeZone = lib.mkDefault "Europe/London";
    i18n.defaultLocale = "en_GB.UTF-8";

    users = {
      mutableUsers = false;
      users.${config.custom.user} = {
        isNormalUser = true;
        extraGroups = [ "wheel" ]; # enable sudo
        uid = config.ids.uids.${config.custom.user};
      };
    };

    security.sudo.wheelNeedsPassword = false;

    environment = {
      systemPackages = with pkgs; [
        agenix-rekey.packages.${stdenv.hostPlatform.system}.default
        btop
        fd
        gh
        ghostty.terminfo
        git
        htop
        nix
        nix-output-monitor
        ripgrep
        tree
        vim

        (writeShellScriptBin "pastry" ''
          ${pkgs.pbcli}/bin/pbcli --host https://privatebin.${config.ogygia.domain} "$@" | ${pkgs.gnused}/bin/sed 's/privatebin.${config.ogygia.domain}/pastes.hillion.co.uk/g'
        '')
      ];
      variables.EDITOR = "vim";
      shellAliases = {
        ls = "ls -p --color=auto";
      };
    };

    networking = rec {
      nameservers = [ "1.1.1.1" "8.8.8.8" ];
      networkmanager.dns = "none";
    };
    networking.firewall.enable = true;

    nix.registry.nixpkgs-unstable.to = {
      type = "path";
      path = nixpkgs-unstable;
    };

    services.geoclue2.geoProviderUrl = lib.mkOverride 999 "https://api.beacondb.net/v1/geolocate";

    # Caddy package with DNS plugins (cloudflare + jakehillion)
    services.caddy.package = pkgs.caddy-with-dns;

    # Pair Apple Magic devices over USB wherever there is a Bluetooth stack to
    # pair them into. The module asserts on hardware.bluetooth.enable, so this
    # tracks it rather than being unconditional.
    services.magicbluetoothd.enable = lib.mkDefault config.hardware.bluetooth.enable;

    # Delegation
    # Journal upload to central log server
    services.journald.upload = {
      enable = true;
      settings.Upload = {
        # Without a port the uploader appends one after the path.
        URL = "https://victorialogs.${config.ogygia.domain}:443/insert/journald";
        # An https URL otherwise makes the uploader present a client certificate.
        ServerKeyFile = "-";
        ServerCertificateFile = "-";
        TrustedCertificateFile = "/etc/ssl/certs/ca-certificates.crt";
      };
    };
    systemd.services.systemd-journal-upload = {
      after = [ "nebula-online@ogygia.service" ];
      requires = [ "nebula-online@ogygia.service" ];
    };
    # Uploads what the uploader hadn't sent when it stopped, as the host shuts
    # down. Ordered so it stops after the uploader and before Nebula.
    systemd.services.journal-upload-on-stop = lib.mkIf config.services.journald.upload.enable {
      description = "Upload the remaining journal before shutdown";
      wantedBy = [ "multi-user.target" ];
      after = [ "nebula-online@ogygia.service" ];
      requires = [ "nebula-online@ogygia.service" ];
      before = [ "systemd-journal-upload.service" ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        # The uploader's user and state directory, so the state it saves is
        # the uploader's to read.
        DynamicUser = true;
        User = "systemd-journal-upload";
        StateDirectory = "systemd/journal-upload";
        SupplementaryGroups = [ "systemd-journal" ];
        ExecStart = "${pkgs.coreutils}/bin/true";
        ExecStop = "${config.systemd.package}/lib/systemd/systemd-journal-upload --save-state --follow=no";
        TimeoutStopSec = "30s";
      };
    };
    ogygia.nebula.groups = lib.mkIf config.services.journald.upload.enable [ "journal-client" ];

    # Fedora's systemd-oomd defaults: kill under sustained memory pressure in
    # system services and every user slice, and kill the user app using the
    # most swap once memory and swap are nearly full.
    systemd.oomd.enableSystemSlice = true;
    systemd.user.units = {
      "slice" = {
        overrideStrategy = "asDropin";
        text = ''
          [Slice]
          ManagedOOMMemoryPressure=kill
          ManagedOOMMemoryPressureLimit=80%
        '';
      };
      # Both drop-ins are named overrides.conf, so this one replaces the one for
      # every slice and has to repeat its settings.
      "app.slice" = {
        overrideStrategy = "asDropin";
        text = ''
          [Slice]
          ManagedOOMMemoryPressure=kill
          ManagedOOMMemoryPressureLimit=80%
          ManagedOOMSwap=kill
        '';
      };
    };

    custom.compressed_ram.enable = true;
    custom.dns.enable = true;
    custom.home.defaults = true;
    custom.locations.autoServe = true;
    custom.ogygia.enable = true;
    custom.prometheus.client.enable = true;
    custom.shell.enable = true;
    custom.ssh.enable = true;
  };
}
