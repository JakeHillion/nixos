{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.radius;
  inherit (config.custom.networking.wifi) identity certificates;
  inherit (config.custom.network) networks;

  # Read from the credentials systemd passes the service
  credentials = "/run/credentials/freeradius.service";

  directory = "/var/lib/radius";
  environment = "${directory}/environment";

  # The network that takes a password per device
  keySsid = "retro-pompous-woodcarver";
  keyDirectory = "/var/lib/wifi-keys";
  keyFile = "${keyDirectory}/${keySsid}.csv";
  keyReports = "${keyDirectory}/reports";

  # Captures the access point's address, which the handshake is computed over
  isKeyNetwork = "&Called-Station-Id =~ /^${lib.strings.concatStringsSep "-" (lib.lists.replicate 6 "([0-9a-f]{2})")}:${lib.strings.escapeRegex keySsid}$/i";

  wifi-keyd = pkgs.writers.writePython3 "wifi-keyd"
    { flakeIgnore = [ "E203" "W503" ]; }
    (builtins.readFile ./wifi_keyd.py);

  wifi-key = pkgs.writers.writePython3Bin "wifi-key"
    { flakeIgnore = [ "E203" "W503" ]; }
    (builtins.readFile ./wifi_key.py);

  networkVlans = (pkgs.formats.json { }).generate "wifi-networks.json"
    (lib.attrsets.mapAttrs (_: network: network.vlan) networks);

  # Every host with a certificate, other than this one
  hosts = lib.lists.remove cfg.name
    (map (lib.strings.removeSuffix ".crt") (lib.attrsets.attrNames (builtins.readDir certificates)));

  hostCertificates = pkgs.writeText "wifi-hosts.pem"
    (lib.strings.concatMapStrings (host: builtins.readFile (certificates + "/${host}.crt")) hosts);

  # Identities that belong to a certificate, and may only log in with it
  isHost = "&User-Name =~ /^(${lib.strings.concatMapStringsSep "|" (host: lib.strings.escapeRegex "${host}.${config.ogygia.domain}") hosts})$/i";

  radiusd = pkgs.writeText "radiusd.conf" ''
    name = radiusd
    prefix = ${config.services.freeradius.package}
    libdir = ${config.services.freeradius.package}/lib
    raddbdir = /etc/raddb
    logdir = /var/log/radius
    run_dir = /run/radiusd

    log {
      destination = stdout
      auth = yes
    }

    security {
      reject_delay = 1
      status_server = no
      require_message_authenticator = yes
    }

    thread pool {
    }

    # The access points, which take their address from DHCP
    client lan {
      ipaddr = ${networks.lan.ipv4}
      secret = $ENV{RADIUS_SECRET}
    }

    modules {
      # Finds the key a device used, from its half of the WPA2 handshake
      dpsk {
        filename = ${keyFile}
        # A cached key would outlive its removal from the file
        cache_size = 0
      }
      linelog log_key {
        filename = syslog
        format = "Key %{reply:PSK-Identity} used by %{Calling-Station-Id}"
      }
      linelog log_accounting {
        filename = syslog
        format = "Accounting %{Acct-Status-Type} for %{User-Name} on %{Calling-Station-Id}"
      }
      # Read by wifi-keyd, to tell when each key was last used and which
      # devices are connected with it
      linelog report_key {
        filename = ${keyReports}
        format = "%l %{Acct-Status-Type} %{Packet-Src-IP-Address} %{Calling-Station-Id} %{Acct-Session-Id} %{hex:NAS-Identifier} %{User-Name}"
      }
      files users {
        filename = ${credentials}/users
        key = "%{User-Name}"
      }
      pap {
      }
      mschap {
      }
      always ok {
        rcode = ok
      }
      always reject {
        rcode = reject
      }
      eap {
        default_eap_type = tls
        max_sessions = 1024

        tls-config wifi {
          private_key_file = ${credentials}/key.pem
          certificate_file = ${credentials}/cert.pem
          auto_chain = no
          ca_file = ${hostCertificates}
          cache {
            enable = no
          }
        }

        tls {
          tls = wifi
          virtual_server = certificate
        }
        ttls {
          tls = wifi
          default_eap_type = mschapv2
          virtual_server = password
        }
        peap {
          tls = wifi
          default_eap_type = mschapv2
          virtual_server = password
        }
        mschapv2 {
        }
      }
    }

    server wifi {
      listen {
        type = auth
        ipaddr = *
        port = 1812
      }
      listen {
        type = acct
        ipaddr = *
        port = 1813
      }

      authorize {
        if (&EAP-Message) {
          if (${isHost}) {
            update control {
              &EAP-Type := TLS
            }
          }
          eap
        }
        elsif (${isKeyNetwork}) {
          update request {
            &Called-Station-MAC := "0x%{1}%{2}%{3}%{4}%{5}%{6}"
            &Called-Station-SSID := "${keySsid}"
          }
          if (&FreeRADIUS-802.1X-Anonce) {
            update control {
              &Auth-Type := dpsk
            }
          }
          # Asked before the handshake, about the device's address alone
          else {
            update control {
              &Auth-Type := Accept
            }
          }
        }
        else {
          reject
        }
      }
      authenticate {
        eap
        Auth-Type dpsk {
          dpsk
          if (updated) {
            ok
          }
        }
      }
      post-auth {
        update {
          &reply: += &session-state:
        }
        if (&EAP-Message || &FreeRADIUS-802.1X-Anonce) {
          if (!&reply:Tunnel-Private-Group-Id) {
            reject
          }
          update reply {
            &Tunnel-Type := VLAN
            &Tunnel-Medium-Type := IEEE-802
          }
        }
        # A key that expires is named NAME@TIME in the file. The access point
        # isn't told how long is left, because with a Session-Timeout it turns
        # the device away the first time it joins.
        if (&reply:PSK-Identity =~ /^([^@]+)@([0-9]+)$/) {
          if (<integer>"%l" >= "%{2}") {
            reject
          }
          update reply {
            &PSK-Identity := "%{1}"
          }
        }
        if (&reply:PSK-Identity) {
          # The access point repeats the name when it accounts for the device
          update reply {
            &Tunnel-Password := &reply:Pre-Shared-Key
            &User-Name := &reply:PSK-Identity
          }
          log_key
        }
        Post-Auth-Type REJECT {
          eap
        }
      }

      accounting {
        log_accounting
        if (${isKeyNetwork}) {
          report_key {
            fail = 1
          }
          # The access point needs its reply even if the report can't be written
          ok
        }
      }
    }

    # Runs once a client has proved that it holds a listed certificate's key
    server certificate {
      authorize {
        if (&User-Name != &TLS-Client-Cert-Common-Name) {
          reject
        }
        update control {
          &Auth-Type := Accept
        }
        update reply {
          &Tunnel-Private-Group-Id := "${toString networks.lan.vlan}"
        }
      }
    }

    # Runs inside the PEAP and TTLS tunnels
    server password {
      authorize {
        if (${isHost}) {
          reject
        }
        users
        if (notfound || noop) {
          reject
        }
        mschap
        eap {
          ok = return
        }
        pap
      }
      authenticate {
        Auth-Type PAP {
          pap
        }
        Auth-Type MS-CHAP {
          mschap
        }
        eap
      }
      post-auth {
        update outer.session-state {
          &Tunnel-Private-Group-Id := &reply:Tunnel-Private-Group-Id
        }
      }
    }
  '';

  configDir = pkgs.runCommand "raddb" { } ''
    mkdir $out
    ln -s ${radiusd} $out/radiusd.conf
    ln -s ${config.services.freeradius.package}/share/freeradius/dictionary $out/dictionary
  '';
in
{
  options.custom.services.radius = {
    enable = lib.mkEnableOption "the RADIUS server for the home wifi";

    name = lib.mkOption {
      type = lib.types.str;
      default = lib.strings.removeSuffix ".${config.ogygia.domain}" config.networking.fqdn;
      readOnly = true;
      description = "Registry name of this host";
    };
  };

  config = lib.mkIf cfg.enable {
    custom.networking.wifi.identity.enable = true;

    age.secrets."radius/users".rekeyFile = ./users.age;

    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ directory keyDirectory ];

    environment.systemPackages = [ wifi-key ];

    # Shared with the access points, through the RADIUS profile in UniFi
    systemd.services.radius-secret = {
      description = "Generate the secret shared with the access points";
      unitConfig.ConditionPathExists = "!${environment}";
      serviceConfig = {
        Type = "oneshot";
        StateDirectory = "radius";
        StateDirectoryMode = "0700";
        UMask = "0077";
      };
      script = ''
        secret=$(head -c 24 /dev/urandom | od -An -v -tx1 | tr -d ' \n')
        echo "RADIUS_SECRET=$secret" > ${environment}.new
        sync
        mv ${environment}.new ${environment}
      '';
    };

    # Opened by systemd so that only root can connect, though the daemon isn't
    # root itself
    systemd.sockets.wifi-keyd = {
      wantedBy = [ "sockets.target" ];
      listenStreams = [ "/run/wifi-keyd.sock" ];
      socketConfig.SocketMode = "0600";
    };

    systemd.services.wifi-keyd = {
      description = "Manage the wifi password of each device";
      wantedBy = [ "multi-user.target" ];
      requires = [ "wifi-keyd.socket" ];
      wants = [ "radius-secret.service" ];
      after = [ "radius-secret.service" ];
      serviceConfig = {
        EnvironmentFile = environment;
        ExecStart = "${wifi-keyd} --state ${keyDirectory}/keys.json --csv ${keyFile} --reports ${keyReports} --freeradius ${config.services.freeradius.package} ${networkVlans}";
        User = "radius";
        Group = "radius";
        UMask = "0077";
        StateDirectory = "wifi-keys";
        StateDirectoryMode = "0700";
        Restart = "always";
        RestartSec = "5s";
      };
    };

    services.freeradius = {
      enable = true;
      inherit configDir;
    };
    users.users.radius.uid = config.ids.uids.radius;
    users.groups.radius.gid = config.ids.gids.radius;

    systemd.services.freeradius = {
      wants = [ "wifi-identity.service" "radius-secret.service" ];
      after = [ "wifi-identity.service" "radius-secret.service" ];
      restartTriggers = [ config.age.secrets."radius/users".file ];
      # It won't start without the file
      preStart = lib.mkBefore "[ -e ${keyFile} ] || (umask 077; touch ${keyFile})";
      serviceConfig = {
        LoadCredential = [
          "key.pem:${identity.key}"
          "cert.pem:${identity.certificate}"
          "users:${config.age.secrets."radius/users".path}"
        ];
        EnvironmentFile = environment;
        RuntimeDirectory = "radiusd";
        StateDirectory = "wifi-keys";
        StateDirectoryMode = "0700";
        Restart = lib.mkForce "always";
        RestartSec = lib.mkForce "5s";
      };
    };
  };
}
