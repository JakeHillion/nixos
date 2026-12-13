{ pkgs, lib, config, nixpkgs-unstable, ... }:

let
  cfg = config.custom.www.global;
  locations = config.custom.locations.locations;
in
{
  imports = [ "${nixpkgs-unstable}/nixos/modules/services/web-servers/caddy" ];
  disabledModules = [ "services/web-servers/caddy/default.nix" ];

  options.custom.www.global = {
    enable = lib.mkEnableOption "global";
  };

  config = lib.mkIf cfg.enable {
    age.secrets = (
      let
        mkSecret = domain: {
          name = "caddy/${domain}.pem";
          value = {
            file = ../../secrets/certs/${domain}.pem.age;
            owner = config.services.caddy.user;
            group = config.services.caddy.group;
          };
        };
      in
      builtins.listToAttrs (builtins.map mkSecret [
        "hillion.co.uk"
        "blog.hillion.co.uk"
        "links.hillion.co.uk"
        "pastes.hillion.co.uk"
        "status.jakehillion.me"
      ])
    ) // {
      "cloudflare/zone_keys.env" = {
        file = ../../secrets/cloudflare/zone_keys.env.age;
        owner = config.services.caddy.user;
        group = config.services.caddy.group;
      };
    };

    custom.www.www-repo.enable = true;

    services.caddy = {
      enable = true;

      environmentFile = config.age.secrets."cloudflare/zone_keys.env".path;

      globalConfig = ''
        email acme@hillion.co.uk
      '';

      virtualHosts = {
        "hillion.co.uk".extraConfig = ''
          tls ${./certs/hillion.co.uk.pem} ${config.age.secrets."caddy/hillion.co.uk.pem".path}
          handle /.well-known/* {
            header /.well-known/matrix/* Content-Type application/json
            header /.well-known/matrix/* Access-Control-Allow-Origin *

            respond /.well-known/matrix/server "{\"m.server\": \"matrix.hillion.co.uk:443\"}" 200
            respond /.well-known/matrix/client `${builtins.toJSON {
              "m.homeserver" = { "base_url" = "https://matrix.hillion.co.uk"; };
            }}` 200

            respond 404
          }

          handle {
            redir https://blog.hillion.co.uk{uri}
          }
        '';
        "blog.hillion.co.uk".extraConfig = ''
          tls ${./certs/blog.hillion.co.uk.pem} ${config.age.secrets."caddy/blog.hillion.co.uk.pem".path}
          root * /var/www/blog.hillion.co.uk
          file_server
        '';
        "gitea.hillion.co.uk".logFormat = "output stderr";
        "gitea.hillion.co.uk".extraConfig = ''
          respond /robots.txt `${builtins.readFile ./gitea-robots.txt}` 200

          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }

          # Anubis binds its proof-of-work clearance to the client IP, which it
          # reads from X-Real-IP. Set it on both Anubis hops so challenge
          # issuance and the pass-challenge endpoint agree.
          @anubis_assets path /.within.website/*
          reverse_proxy @anubis_assets http://${locations.services.gitea}:8923 {
            header_up X-Real-IP {remote_host}
          }

          @expensive {
            not method POST
            path_regexp ^/[^/]+/[^/]+/(blame|commits|commit|compare|graph|activity|search|src/(commit|branch|tag)|raw/commit|tree-view|archive)(/.*)?$
          }
          reverse_proxy @expensive http://${locations.services.gitea}:8923 {
            header_up X-Real-IP {remote_host}
          }

          reverse_proxy http://${locations.services.gitea}:3000
        '';
        "links.hillion.co.uk".extraConfig = ''
          tls ${./certs/links.hillion.co.uk.pem} ${config.age.secrets."caddy/links.hillion.co.uk.pem".path}
          redir https://matrix.to/#/@jake:hillion.co.uk
        '';
        "pastes.hillion.co.uk".extraConfig = ''
          tls ${./certs/pastes.hillion.co.uk.pem} ${config.age.secrets."caddy/pastes.hillion.co.uk.pem".path}
          reverse_proxy https://privatebin.${config.ogygia.domain} {
            header_up Host {http.reverse_proxy.upstream.hostport}
          }
        '';
        "radicale.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy https://radicale.${config.ogygia.domain} {
            header_up Host {http.reverse_proxy.upstream.hostport}
          }
        '';
        "status.jakehillion.me".extraConfig = ''
          tls ${./certs/status.jakehillion.me.pem} ${config.age.secrets."caddy/status.jakehillion.me.pem".path}
          reverse_proxy https://status.${config.ogygia.domain} {
            header_up Host {http.reverse_proxy.upstream.hostport}
          }
        '';
        "buildbot.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy http://${locations.services.buildbot-nix-master}:8010
        '';
        "dancefloor.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy http://${locations.services.dancefloor}:8080
        '';
        "mergebot.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy http://${locations.services.merge_bot}:${toString config.custom.services.merge_bot.web.port}
        '';
        "ntfy.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy http://localhost:2586
        '';
        "matrix.hillion.co.uk".extraConfig = ''
          tls {
            dns cloudflare {
              zone_token {env.CF_ZONE_TOKEN}
              api_token {env.CF_API_TOKEN_HILLION_CO_UK}
            }
          }
          reverse_proxy /_matrix/* http://${locations.services.matrix}:8008
          reverse_proxy /_synapse/client/* http://${locations.services.matrix}:8008
        '';
      };
    };
  };
}
