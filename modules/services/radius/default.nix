{ config, lib, pkgs, ... }:

let
  cfg = config.custom.services.radius;
  inherit (config.custom.networking.wifi) identity;
  inherit (config.custom.network) networks;

  # Read from the credentials systemd passes the service
  credentials = "/run/credentials/freeradius.service";

  directory = "/var/lib/radius";
  environment = "${directory}/environment";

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
      files users {
        filename = ${credentials}/users
        key = "%{User-Name}"
      }
      pap {
      }
      mschap {
      }
      always reject {
        rcode = reject
      }
      eap {
        default_eap_type = peap
        max_sessions = 1024

        tls-config wifi {
          private_key_file = ${credentials}/key.pem
          certificate_file = ${credentials}/cert.pem
          auto_chain = no
          cache {
            enable = no
          }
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

      authorize {
        eap
      }
      authenticate {
        eap
      }
      post-auth {
        update {
          &reply: += &session-state:
        }
        if (!&reply:Tunnel-Private-Group-Id) {
          reject
        }
        # The access points put clients without a VLAN on their untagged network
        elsif (&reply:Tunnel-Private-Group-Id == "${toString networks.lan.vlan}") {
          update reply {
            &Tunnel-Private-Group-Id !* ANY
          }
        }
        else {
          update reply {
            &Tunnel-Type := VLAN
            &Tunnel-Medium-Type := IEEE-802
          }
        }
        Post-Auth-Type REJECT {
          eap
        }
      }
    }

    # Runs inside the PEAP and TTLS tunnels
    server password {
      authorize {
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
  };

  config = lib.mkIf cfg.enable {
    custom.networking.wifi.identity.enable = true;

    age.secrets."radius/users".rekeyFile = ./users.age;

    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ directory ];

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
      serviceConfig = {
        LoadCredential = [
          "key.pem:${identity.key}"
          "cert.pem:${identity.certificate}"
          "users:${config.age.secrets."radius/users".path}"
        ];
        EnvironmentFile = environment;
        RuntimeDirectory = "radiusd";
        Restart = lib.mkForce "always";
        RestartSec = lib.mkForce "5s";
      };
    };
  };
}
