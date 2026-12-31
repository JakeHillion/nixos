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

  # Captures the access point's address, which the handshake is computed over
  isKeyNetwork = "&Called-Station-Id =~ /^${lib.strings.concatStringsSep "-" (lib.lists.replicate 6 "([0-9a-f]{2})")}:${lib.strings.escapeRegex keySsid}$/i";

  wifi-key = pkgs.writeShellApplication {
    name = "wifi-key";
    runtimeInputs = with pkgs; [ coreutils gnugrep gnused util-linux ];
    text = ''
      file="${keyFile}"

      usage() {
        echo "usage: wifi-key add NAME NETWORK | wifi-key remove NAME | wifi-key list" >&2
        exit 2
      }

      fail() {
        echo "wifi-key: $1" >&2
        exit 1
      }

      # The server reads the file on every join, so it's only ever swapped whole
      replace() {
        install -m 0600 -o radius -g radius /dev/stdin "$file.new"
        sync "$file.new"
        mv "$file.new" "$file"
      }

      exec 9> "${keyDirectory}/lock"
      flock 9

      name="''${2:-}"
      case "''${1:-} $#" in
        "add 3" | "remove 2")
          [[ "$name" =~ ^[a-z0-9-]+$ ]] || fail "names are lowercase letters, digits and hyphens"
          ;;
        "list 1") ;;
        *) usage ;;
      esac

      case "$1" in
        add)
          case "$3" in
            ${lib.strings.concatStringsSep "\n      " (lib.attrsets.mapAttrsToList (name: network: "${name}) vlan=${toString network.vlan} ;;") networks)}
            *) fail "no network called $3" ;;
          esac
          if grep -q "^$name," "$file"; then fail "$name already has a key"; fi
          password=$(head -c 512 /dev/urandom | tr -dc 'a-zA-Z0-9')
          # As much entropy as the 256-bit key WPA2 derives from it
          password="''${password:0:43}"
          { cat "$file"; echo "$name,$password,,$vlan"; } | replace
          echo "$password"
          ;;
        remove)
          grep -q "^$name," "$file" || fail "no key called $name"
          sed "/^$name,/d" "$file" | replace
          ;;
        list)
          cut -d, -f1,4 --output-delimiter=" " "$file"
          ;;
      esac
    '';
  };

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
