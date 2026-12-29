{ config, pkgs, lib, ... }:

let
  cfg = config.custom.services.gitea;
  gitea = config.services.gitea;
  giteaExe = lib.getExe' gitea.package "gitea";
  appIni = "${gitea.customDir}/conf/app.ini";
  sshUser = "git";

  publicInterface = lib.findSingle (i: i.name == cfg.publicInterface)
    (throw "no interface is named ${cfg.publicInterface}")
    (throw "several interfaces are named ${cfg.publicInterface}")
    (lib.attrValues config.networking.interfaces);
  publicIpv4 = map (a: a.address) publicInterface.ipv4.addresses;
  publicIpv6 = lib.filter (a: !lib.hasPrefix "fe80:" a) (map (a: a.address) publicInterface.ipv6.addresses);

  hostKeys = [
    "${gitea.stateDir}/data/ssh/gitea.rsa"
    "${gitea.stateDir}/data/ssh/gitea_mldsa44_ed25519"
  ];

  # sshd refuses an AuthorizedKeysCommand under the group-writable /nix/store.
  keysCommandEtc = "gitea/ssh-keys";
  keysCommand = pkgs.writeShellScript "gitea-ssh-keys" ''
    exec ${giteaExe} --config=${appIni} keys -e ${sshUser} -u "$1" -t "$2" -k "$3"
  '';

  servCommand = pkgs.writeShellScript "gitea-ssh-serv" ''
    if [[ $# -ne 1 || ! $1 =~ ^[0-9]+$ ]]; then
      echo "usage: gitea-ssh-serv KEY_ID" >&2
      exit 1
    fi
    exec ${giteaExe} --config=${appIni} serv "key-$1"
  '';

  sshdGitConfig = pkgs.writeText "sshd-git.conf" (lib.concatLines (
    map (k: "HostKey ${k}") hostKeys
    ++ [
      "AllowUsers ${sshUser}"
      "AuthenticationMethods publickey"
      "PasswordAuthentication no"
      "KbdInteractiveAuthentication no"
      "PermitRootLogin no"
      "UsePAM no"
      "AuthorizedKeysFile none"
      "AuthorizedKeysCommand /etc/${keysCommandEtc} %u %t %k"
      "AuthorizedKeysCommandUser ${gitea.user}"
      "AcceptEnv GIT_PROTOCOL"
      "DisableForwarding yes"
      "PermitTTY no"
      "PermitUserRC no"
      "PidFile none"
      "LogLevel VERBOSE"
    ]
  ));
in
{
  options.custom.services.gitea = {
    enable = lib.mkEnableOption "gitea";

    httpPort = lib.mkOption {
      type = lib.types.port;
      default = 3000;
    };
    publicInterface = lib.mkOption {
      type = lib.types.str;
      default = "eth0";
      description = "Interface whose addresses serve Git over SSH on port 22. The host's own SSH listens on port 3022 there.";
    };
  };

  config = lib.mkIf cfg.enable {
    services.gitea.stateDir = lib.mkIf config.custom.impermanence.enable "${config.custom.impermanence.base}/system/var/lib/gitea";

    age.secrets = {
      "gitea/mailer_password" = {
        rekeyFile = ./mailer_password.age;
        owner = config.services.gitea.user;
        group = config.services.gitea.group;
      };
      "gitea/oauth_jwt_secret" = {
        rekeyFile = ./oauth_jwt_secret.age;
        owner = config.services.gitea.user;
        group = config.services.gitea.group;
        path = "${config.services.gitea.customDir}/conf/oauth2_jwt_secret";
      };
      "gitea/lfs_jwt_secret" = {
        rekeyFile = ./lfs_jwt_secret.age;
        owner = config.services.gitea.user;
        group = config.services.gitea.group;
        path = "${config.services.gitea.customDir}/conf/lfs_jwt_secret";
      };
      "gitea/security_secret_key" = {
        rekeyFile = ./security_secret_key.age;
        owner = config.services.gitea.user;
        group = config.services.gitea.group;
        path = "${config.services.gitea.customDir}/conf/secret_key";
      };
      "gitea/security_internal_token" = {
        rekeyFile = ./security_internal_token.age;
        owner = config.services.gitea.user;
        group = config.services.gitea.group;
        path = "${config.services.gitea.customDir}/conf/internal_token";
      };
    };

    users.users.gitea.uid = config.ids.uids.gitea;
    users.groups.gitea.gid = config.ids.gids.gitea;

    services.anubis.instances.gitea = {
      settings = {
        BIND = "${config.custom.dns.nebula.ipv4}:8923";
        BIND_NETWORK = "tcp";
        METRICS_BIND = "127.0.0.1:8924";
        METRICS_BIND_NETWORK = "tcp";
        TARGET = "http://127.0.0.1:${toString cfg.httpPort}";
        DIFFICULTY = 4;
        WEBMASTER_EMAIL = "jake@hillion.co.uk";
      };
      # A custom botPolicy replaces Anubis' baked-in policy wholesale (the module
      # does not merge the two), so re-import the upstream default set and layer
      # one rule on top. Anubis' own headless-browser rule anchors on the string
      # "LightPanda", but the scraper hammering us identifies as "Lightpanda/1.0",
      # so that rule never matches and the bot is served in full. Match the
      # user-agent case-insensitively and weigh it into the proof-of-work
      # challenge tier: it arrives from thousands of cookie-less IPs, so a
      # challenge it never carries forward is enough to keep it off the backend.
      botPolicy = {
        bots = [
          {
            name = "lightpanda";
            user_agent_regex = "(?i)^lightpanda/";
            action = "WEIGH";
            weight.adjust = 20;
          }
          {
            # Sogou's crawler runs compare diffs across branch pairs, which
            # robots.txt disallows, and the upstream rules let it through.
            name = "sogou";
            user_agent_regex = "(?i)sogou";
            action = "CHALLENGE";
          }
          { import = "(data)/meta/default-config.yaml"; }
        ];
        dnsbl = false;
        status_codes = {
          CHALLENGE = 200;
          DENY = 200;
        };
        store = {
          backend = "memory";
          parameters = { };
        };
        thresholds = [
          {
            name = "minimal-suspicion";
            expression = "weight <= 0";
            action = "ALLOW";
          }
          {
            name = "mild-suspicion";
            expression.all = [
              "weight > 0"
              "weight < 10"
            ];
            action = "CHALLENGE";
            challenge = {
              algorithm = "metarefresh";
              difficulty = 1;
            };
          }
          {
            name = "moderate-suspicion";
            expression.all = [
              "weight >= 10"
              "weight < 20"
            ];
            action = "CHALLENGE";
            challenge = {
              algorithm = "fast";
              difficulty = 4;
            };
          }
          {
            name = "mild-proof-of-work";
            expression.all = [
              "weight >= 20"
              "weight < 30"
            ];
            action = "CHALLENGE";
            challenge = {
              algorithm = "fast";
              difficulty = 4;
            };
          }
          {
            name = "extreme-suspicion";
            expression = "weight >= 30";
            action = "CHALLENGE";
            challenge = {
              algorithm = "fast";
              difficulty = 6;
            };
          }
        ];
      };
    };

    services.gitea = {
      enable = true;
      package = pkgs.unstable.gitea;
      mailerPasswordFile = config.age.secrets."gitea/mailer_password".path;

      appName = "Hillion Gitea";

      database = {
        type = "sqlite3";
        name = "gitea";
        path = "${config.services.gitea.stateDir}/data/gitea.db";
      };
      lfs.enable = true;

      settings = {
        server = {
          HTTP_PORT = cfg.httpPort;
          ROOT_URL = "https://gitea.hillion.co.uk/";
          OFFLINE_MODE = false;
          START_SSH_SERVER = false;
          SSH_USER = sshUser;
          # Otherwise Gitea writes user keys to ~gitea/.ssh/authorized_keys,
          # which the host sshd would honour.
          SSH_CREATE_AUTHORIZED_KEYS_FILE = false;
          SSH_AUTHORIZED_KEYS_COMMAND_TEMPLATE = "/run/wrappers/bin/sudo -n -u ${gitea.user} ${servCommand} {{.Key.ID}}";
          SSH_DOMAIN = "ssh.gitea.hillion.co.uk";
          SSH_PORT = 22;
        };

        mailer = {
          ENABLED = true;
          PROTOCOL = "smtps";
          SMTP_ADDR = "mx.jakehillion.me";
          SMTP_PORT = 465;
          FROM = "gitea@hillion.co.uk";
          USER = "gitea@hillion.co.uk";
        };
        security = {
          INSTALL_LOCK = true;
        };
        service = {
          REGISTER_EMAIL_CONFIRM = true;
          ENABLE_NOTIFY_MAIL = true;
          EMAIL_DOMAIN_ALLOWLIST = "hillion.co.uk,cam.ac.uk,cl.cam.ac.uk";
        };
        session = {
          PROVIDER = "file";
        };
        "cron.archive_cleanup" = {
          ENABLED = true;
          SCHEDULE = "@midnight";
          OLDER_THAN = "28d";
        };
      };
    };

    services.openssh.listenAddresses =
      map (addr: { inherit addr; port = 22; }) [ config.custom.dns.nebula.ipv4 "127.0.0.1" "[::1]" ]
      ++ map (addr: { inherit addr; port = 3022; }) (publicIpv4 ++ map (a: "[${a}]") publicIpv6);
    # A socket can bind addresses before Nebula and the public interface
    # have them at boot.
    services.openssh.startWhenNeeded = true;
    systemd.sockets.sshd.socketConfig = {
      FreeBind = true;
      # sshd's own per-source limits don't apply to connections a socket
      # hands it.
      MaxConnections = 64;
      MaxConnectionsPerSource = 16;
    };
    networking.firewall.interfaces.${cfg.publicInterface}.allowedTCPPorts = [ 22 3022 ];

    environment.etc.${keysCommandEtc} = {
      source = keysCommand;
      mode = "0555";
    };

    users.users.${sshUser} = {
      isSystemUser = true;
      group = sshUser;
      # sshd runs the forced command through the login shell.
      useDefaultShell = true;
      # With UsePAM off, sshd refuses accounts whose password starts with "!".
      hashedPassword = "*";
    };
    users.groups.${sshUser} = { };

    security.sudo.extraRules = [{
      users = [ sshUser ];
      runAs = gitea.user;
      commands = [{
        command = "${servCommand}";
        options = [ "NOPASSWD" ];
      }];
    }];
    security.sudo.extraConfig = ''
      Defaults:${sshUser} env_keep += "SSH_ORIGINAL_COMMAND GIT_PROTOCOL", umask = 0027
    '';

    systemd.sockets.sshd-git = {
      description = "SSH socket for Gitea";
      wantedBy = [ "sockets.target" ];
      unitConfig = {
        RequiresMountsFor = [ gitea.stateDir ];
        AssertPathExists = hostKeys;
      };
      socketConfig = {
        ListenStream = map (a: "${a}:22") publicIpv4 ++ map (a: "[${a}]:22") publicIpv6;
        FreeBind = true;
        Accept = true;
        # Wide enough for CI fanning out fetches from one address.
        MaxConnections = 256;
        MaxConnectionsPerSource = 32;
        TriggerLimitIntervalSec = 0;
      };
    };

    systemd.services."sshd-git@" = {
      description = "SSH connection for Gitea";
      # A deploy would otherwise cut off pushes and fetches in progress.
      restartIfChanged = false;
      unitConfig = {
        RequiresMountsFor = [ gitea.stateDir ];
        AssertPathExists = hostKeys;
      };
      serviceConfig = {
        # Failed logins and dropped connections exit non-zero; they are not
        # failures of the unit.
        ExecStart = "-${config.services.openssh.package}/bin/sshd -i -f ${sshdGitConfig}";
        StandardInput = "socket";
        StandardError = "journal";

        ReadWritePaths = lib.unique [
          gitea.stateDir
          gitea.customDir
          gitea.repositoryRoot
          gitea.lfs.contentDir
        ];
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        ProtectHostname = true;
        ProtectClock = true;
        ProtectKernelTunables = true;
        ProtectKernelModules = true;
        ProtectKernelLogs = true;
        ProtectControlGroups = true;
        ProtectProc = "invisible";
        ProcSubset = "pid";
        CapabilityBoundingSet = [
          "CAP_SETUID"
          "CAP_SETGID"
          "CAP_SYS_CHROOT"
          "CAP_DAC_READ_SEARCH"
        ];
        RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        LockPersonality = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" "chroot" ];
      };
    };

    # The sshd filter matches sshd-git by command name, so this jail covers both.
    services.fail2ban.jails.sshd.settings.port = "22,3022";
  };
}
