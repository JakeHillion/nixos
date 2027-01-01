{ config, lib, ... }:

let
  cfg = config.custom.locations;
in
{
  options.custom.locations = {
    autoServe = lib.mkOption {
      default = false;
      type = lib.types.bool;
    };

    locations = lib.mkOption {
      readOnly = true;
    };
  };

  config = lib.mkMerge [
    {
      custom.locations.locations = {
        services = {
          acme_dns_api = "iceman.cx.${config.ogygia.domain}";
          authoritative_dns = [
            "iceman.cx.${config.ogygia.domain}"
            "cyclone.gw.${config.ogygia.domain}"
            "slider.pop.${config.ogygia.domain}"
          ];
          buildbot-nix-master = "iceman.cx.${config.ogygia.domain}";
          buildbot-nix-worker = "iceman.cx.${config.ogygia.domain}";
          chhoto-url = "iceman.cx.${config.ogygia.domain}";
          christmas-olympics = "goose.pop.${config.ogygia.domain}";
          awtrix-octopus-agile = "stinger.pop.${config.ogygia.domain}";
          couchdb = "warlock.cx.${config.ogygia.domain}";
          dancefloor = "iceman.cx.${config.ogygia.domain}";
          downloads = "phoenix.st.${config.ogygia.domain}";
          etcd = [
            "goose.pop.${config.ogygia.domain}"
            "iceman.cx.${config.ogygia.domain}"
            "warlock.cx.${config.ogygia.domain}"
          ];
          firefly-iii = "warlock.cx.${config.ogygia.domain}";
          firefly-iii-data-importer = "warlock.cx.${config.ogygia.domain}";
          frigate = "phoenix.st.${config.ogygia.domain}";
          gitea = "boron.cx.${config.ogygia.domain}";
          hearthd = "stinger.pop.${config.ogygia.domain}";
          homeassistant = "stinger.pop.${config.ogygia.domain}";
          homebox = "boron.cx.${config.ogygia.domain}";
          immich = "phoenix.st.${config.ogygia.domain}";
          immich-dropbox-importer = "phoenix.st.${config.ogygia.domain}";
          jellyfin = "phoenix.st.${config.ogygia.domain}";
          victorialogs = "phoenix.st.${config.ogygia.domain}";
          mail = "warlock.cx.${config.ogygia.domain}";
          mastodon = "";
          matrix = "boron.cx.${config.ogygia.domain}";
          mautrix_discord = "warlock.cx.${config.ogygia.domain}";
          merge_bot = "iceman.cx.${config.ogygia.domain}";
          meshcore = "stinger.pop.${config.ogygia.domain}";
          mosquitto = "stinger.pop.${config.ogygia.domain}";
          nix-iris-push = [
            "slider.pop.${config.ogygia.domain}"
            "iceman.cx.${config.ogygia.domain}"
          ];
          ntfy = "boron.cx.${config.ogygia.domain}";
          offline-youtube = "phoenix.st.${config.ogygia.domain}";
          ogygia-nix-eval-fuzz = "iceman.cx.${config.ogygia.domain}";
          ogygia-nix-fixer = "iceman.cx.${config.ogygia.domain}";
          openthread-border-router = "stinger.pop.${config.ogygia.domain}";
          openwebui = "warlock.cx.${config.ogygia.domain}";
          personal_agent = "fanboy.cx.${config.ogygia.domain}";
          privatebin = "iceman.cx.${config.ogygia.domain}";
          prometheus = "boron.cx.${config.ogygia.domain}";
          radicale = "boron.cx.${config.ogygia.domain}";
          radius = "cyclone.gw.${config.ogygia.domain}";
          renovate = "iceman.cx.${config.ogygia.domain}";
          restic = "phoenix.st.${config.ogygia.domain}";
          searxng = "warlock.cx.${config.ogygia.domain}";
          snapcast = "stinger.pop.${config.ogygia.domain}";
          status = "iceman.cx.${config.ogygia.domain}";
          supos = "iceman.cx.${config.ogygia.domain}";
          switches = "stinger.pop.${config.ogygia.domain}";
          tang = [
            "boron.cx.${config.ogygia.domain}"
            "cyclone.gw.${config.ogygia.domain}"
            "goose.pop.${config.ogygia.domain}"
            "iceman.cx.${config.ogygia.domain}"
            "phoenix.st.${config.ogygia.domain}"
            "stinger.pop.${config.ogygia.domain}"
            "warlock.cx.${config.ogygia.domain}"
          ];
          unifi-os = "iceman.cx.${config.ogygia.domain}";
          zigbee2mqtt = "stinger.pop.${config.ogygia.domain}";
        };
      };
    }

    (lib.mkIf cfg.autoServe
      {
        custom.services = lib.mapAttrsRecursive
          (path: value: {
            enable =
              if builtins.isList value
              then builtins.elem config.networking.fqdn value
              else config.networking.fqdn == value;
          })
          cfg.locations.services;
      })
  ];
}
