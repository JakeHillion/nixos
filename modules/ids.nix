{ config, pkgs, lib, ... }:

{
  config = {
    ids.uids = {
      ## Defined System Users (see https://github.com/NixOS/nixpkgs/blob/master/nixos/modules/misc/ids.nix)
      # unifi = 183; # Removed 2026-11-16
      # chia = 185; # Removed 2026-10-17
      gitea = 186;
      node-exporter = 188;
      # step-ca = 198; # Removed 2026-05-16
      frigate = 200;
      nebula-ogygia = 205;
      immich = 206;
      # ollama = 210; # Removed 2026-05-10
      privatebin = 211;
      jellyfin = 216;
      radicale = 401;
      homebox = 402;
      firefly-iii = 403;
      # async-coder = 404; # Removed 2026-12-13
      firefly-iii-data-importer = 405;
      personal-agent = 407;
      victorialogs = 408;
      etcd = 409;
      buildbot = 410;
      buildbot-worker = 411;
      open-webui = 412;
      mautrix-discord = 413;
      gitea-actions-vm = 415;
      backup-git = 416;
      shairport = 417;
      go-librespot = 418;
      ogygia-nix-eval-fuzz = 419;
      vmail = 420;
      acme = 421;
      redis-rspamd = 422;
      vms = 423;
      chhoto-url = 424;
      ogygia-nix-fixer = 425;
      radius = 426;
      christmas-olympics = 427;

      ## Consistent People
      jake = 1000;
      joseph = 1001;
    };
    ids.gids = {
      ## Defined System Groups (see https://github.com/NixOS/nixpkgs/blob/master/nixos/modules/misc/ids.nix)
      foldingathome = 37; # reserved but commented out upstream
      # unifi = 183; # Removed 2026-11-16
      # chia = 185; # Removed 2026-10-17
      gitea = 186;
      node-exporter = 188;
      # step-ca = 198; # Removed 2026-05-16
      frigate = 200;
      nebula-ogygia = 205;
      immich = 206;
      # ollama = 210; # Removed 2026-05-10
      jellyfin = 216;
      radicale = 401;
      homebox = 402;
      # async-coder = 404; # Removed 2026-12-13
      personal-agent = 407;
      victorialogs = 408;
      etcd = 409;
      buildbot = 410;
      buildbot-worker = 411;
      open-webui = 412;
      mautrix-discord = 413;
      mautrix-discord-registration = 414;
      gitea-actions-vm = 415;
      backup-git = 416;
      shairport = 417;
      go-librespot = 418;
      ogygia-nix-eval-fuzz = 419;
      vmail = 420;
      acme = 421;
      redis-rspamd = 422;
      vms = 423;
      chhoto-url = 424;
      ogygia-nix-fixer = 425;
      radius = 426;
      christmas-olympics = 427;

      ## Consistent Groups
      mediaaccess = 1200;
    };
  };
}
