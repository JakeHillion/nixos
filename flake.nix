{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-26.05";
    nixpkgs-unstable.url = "github:JakeHillion/nixpkgs2/nixos-unstable";

    nixos-hardware.url = "github:nixos/nixos-hardware";

    flake-utils.url = "github:numtide/flake-utils";

    treefmt-nix.url = "github:numtide/treefmt-nix";
    treefmt-nix.inputs.nixpkgs.follows = "nixpkgs";

    darwin.url = "github:lnl7/nix-darwin/nix-darwin-26.05";
    darwin.inputs.nixpkgs.follows = "nixpkgs";

    agenix.url = "github:ryantm/agenix";
    agenix.inputs.nixpkgs.follows = "nixpkgs";

    agenix-rekey.url = "github:oddlama/agenix-rekey";
    agenix-rekey.inputs.nixpkgs.follows = "nixpkgs";

    home-manager.url = "github:nix-community/home-manager/release-26.05";
    home-manager.inputs.nixpkgs.follows = "nixpkgs";
    home-manager-unstable.url = "github:nix-community/home-manager";
    home-manager-unstable.inputs.nixpkgs.follows = "nixpkgs-unstable";

    impermanence.url = "github:nix-community/impermanence/4b3e914cdf97a5b536a889e939fb2fd2b043a170";

    disko.url = "github:nix-community/disko";
    disko.inputs.nixpkgs.follows = "nixpkgs";

    nixos-generators.url = "github:nix-community/nixos-generators";
    nixos-generators.inputs.nixpkgs.follows = "nixpkgs";

    ogygia.url = "github:JakeHillion/ogygia-nix";
    ogygia.inputs.nixpkgs.follows = "nixpkgs";


    dancefloor.url = "git+https://gitea.hillion.co.uk/JakeHillion/dancefloor-monorepo.git";
    dancefloor.inputs.nixpkgs.follows = "nixpkgs";

    hearthd.url = "github:JakeHillion/hearthd";
    hearthd.inputs.nixpkgs.follows = "nixpkgs";

    magicbluetoothd.url = "git+https://gitea.hillion.co.uk/JakeHillion/magicbluetoothd.git";
    magicbluetoothd.inputs.nixpkgs.follows = "nixpkgs";

    personal-agent.url = "git+https://gitea.hillion.co.uk/JakeHillion/personal-agent.git";
    personal-agent.inputs.nixpkgs.follows = "nixpkgs";

    qnaplcd-menu.url = "github:stephenhouser/QnapLCD-Menu";
    qnaplcd-menu.flake = false;

    buildbot-nix.url = "github:nix-community/buildbot-nix";
    buildbot-nix.inputs.nixpkgs.follows = "nixpkgs";
  };

  description = "Hillion Nix flake";

  outputs =
    { self
    , agenix
    , agenix-rekey
    , buildbot-nix
    , dancefloor
    , darwin
    , disko
    , flake-utils
    , hearthd
    , home-manager
    , home-manager-unstable
    , impermanence
    , nixos-generators
    , nixos-hardware
    , nixpkgs
    , nixpkgs-unstable
    , ogygia
    , personal-agent
    , qnaplcd-menu
    , treefmt-nix
    , ...
    }@inputs:
    let
      getSystemOverlays = system: nixpkgsConfig: [
        (final: prev: {
          unstable = import nixpkgs-unstable {
            inherit (prev.stdenv.hostPlatform) system;
            config = {
              allowUnfree = true;
            };
          };

          "storj" = final.callPackage ./pkgs/storj.nix { };
          "pbcli" = final.callPackage ./pkgs/pbcli.nix { };
          "firectl" = final.callPackage ./pkgs/firectl.nix { };
          "caddy-with-dns" = final.callPackage ./pkgs/caddy-with-dns.nix { };
          "ogygia" = ogygia.packages.${final.stdenv.hostPlatform.system}.ogygia;
          "qnaplcd" = final.callPackage ./pkgs/qnaplcd.nix { inherit qnaplcd-menu; };
          "agent-scope" = final.callPackage ./pkgs/agent-scope { };
          "agent-policy" = final.callPackage ./pkgs/agent-policy { };
          "gitea-actions-vm-image" = final.callPackage ./pkgs/gitea-actions-vm-image {
            gitea-actions-runner = final.unstable.gitea-actions-runner;
          };
          "llm-proxy" = final.callPackage ./pkgs/llm-proxy.nix { };
          "merge-bot" = final.callPackage ./pkgs/merge-bot { };
          "piPackages"."pi-web-access" = final.callPackage ./pkgs/pi-web-access.nix { };
          "piPackages"."bash" = final.callPackage ./pkgs/pi-bash { };
          "piPackages"."background-subagents" = final.callPackage ./pkgs/pi-background-subagents { };
          "piPackages"."loop" = final.callPackage ./pkgs/pi-loop { };
          "piPackages"."permissions" = final.callPackage ./pkgs/pi-permissions { };
          "piPackages"."merge-settings" = final.callPackage ./pkgs/pi-merge-settings { };
          "piPackages"."cgroup" = final.callPackage ./pkgs/pi-cgroup { };
        })
      ];
      mkSystem = import ./lib/mkSystem.nix { inherit inputs; };
      treefmtEval = pkgs: treefmt-nix.lib.evalModule pkgs {
        projectRootFile = "flake.nix";
        programs.nixpkgs-fmt.enable = true;
        programs.gofumpt.enable = true;
        programs.black.enable = true;
        programs.rustfmt.enable = true;
        settings.formatter.black.options = [ "--line-length" "79" ];
      };
    in
    {
      inherit mkSystem;

      agenix-rekey = agenix-rekey.configure {
        userFlake = self;
        nixosConfigurations = self.nixosConfigurations;
      };

      # Castaways: fleet members with no NixOS configuration, such as Macs
      # running the Ogygia app. See modules/castaway.
      ogygiaConfigurations =
        let
          mkCastaway = import ./lib/mkCastaway.nix { inherit ogygia; inherit (nixpkgs) lib; };
        in
        nixpkgs.lib.genAttrs (builtins.attrNames (builtins.readDir ./castaways)) mkCastaway;

      nixosConfigurations =
        let
          fqdns = builtins.attrNames (builtins.readDir ./hosts);
          mkHost = fqdn:
            let
              system = nixpkgs.lib.strings.trim (builtins.readFile ./hosts/${fqdn}/system);
              func = if builtins.pathExists ./hosts/${fqdn}/unstable then nixpkgs-unstable.lib.nixosSystem else nixpkgs.lib.nixosSystem;
              home-manager-pick = if builtins.pathExists ./hosts/${fqdn}/unstable then home-manager-unstable else home-manager;
            in
            func {
              inherit system;
              specialArgs = inputs;
              modules = mkSystem.modules home-manager-pick ++ [
                ./hosts/${fqdn}

                ({ config, lib, ... }: {
                  system.configurationRevision = nixpkgs.lib.mkIf (self ? rev) self.rev;
                  nixpkgs.overlays = getSystemOverlays config.nixpkgs.hostPlatform.system config.nixpkgs.config;

                  networking = let parts = lib.splitString "." fqdn; in {
                    hostName = builtins.head parts;
                    domain = lib.concatStringsSep "." (builtins.tail parts);
                  };
                })
              ];
            };
        in
        nixpkgs.lib.genAttrs fqdns mkHost;

      darwinConfigurations = nixpkgs.lib.genAttrs (builtins.attrNames (builtins.readDir ./darwin)) (hostName:
        darwin.lib.darwinSystem {
          system = "aarch64-darwin";
          specialArgs = inputs;

          modules = [
            ./darwin/${hostName}/configuration.nix

            ({ config, ... }: {
              system.configurationRevision = nixpkgs.lib.mkIf (self ? rev) self.rev;
              nixpkgs.overlays = getSystemOverlays "aarch64-darwin" config.nixpkgs.config;
            })
          ];
        });

    } // nixpkgs.lib.recursiveUpdate
      (nixpkgs.lib.recursiveUpdate
        (flake-utils.lib.eachDefaultSystem (system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = getSystemOverlays system { };
            config = { allowUnfree = true; };
          };
        in
        {
          formatter = (treefmtEval pkgs).config.build.wrapper;

          checks = {
            formatting = (treefmtEval pkgs).config.build.check self;
          };

          packages.caddy-with-dns = pkgs.caddy-with-dns;
          packages.llm-proxy = pkgs.llm-proxy;
          packages.merge-bot = pkgs.merge-bot;
          packages.pi-web-access = pkgs.piPackages.pi-web-access;

          devShells.default = pkgs.mkShell {
            # merge-bot embeds these at compile time.
            MERGE_BOT_FONTS = pkgs.merge-bot.fonts;
            packages = [
              agenix-rekey.packages.${system}.default
              (pkgs.writeShellApplication {
                name = "agent-secret";
                runtimeInputs = [ pkgs.age pkgs.git pkgs.jq ];
                text = builtins.readFile ./scripts/agent-secret.sh;
              })
              pkgs.age
              pkgs.cargo
              pkgs.clippy
              pkgs.nebula
              pkgs.rustc
              pkgs.rustfmt
            ];
          };

          # Tooling for the flake-update workflow, pinned by this flake rather
          # than pulled from the registry at job time.
          devShells.ci = pkgs.mkShell {
            packages = [
              pkgs.jq
              pkgs.unstable.jujutsu
            ];
          };
        }))
        (flake-utils.lib.eachSystem [ "x86_64-linux" "aarch64-linux" ] (
          system:
          let
            pkgs = import nixpkgs {
              inherit system;
              overlays = getSystemOverlays system { };
              config = { allowUnfree = true; };
            };
            nixosMachines = nixpkgs.lib.mapAttrs'
              (name: nixos: nixpkgs.lib.nameValuePair "nixos-${name}"
                (nixos.extendModules {
                  modules = [{
                    system.configurationRevision = nixpkgs.lib.mkForce "0000000000000000000000000000000000000000";
                  }];
                }).config.system.build.toplevel
              )
              (nixpkgs.lib.filterAttrs (_: nixos: nixos.pkgs.stdenv.hostPlatform.system == system) self.nixosConfigurations);
            installerIso = (nixpkgs.lib.nixosSystem {
              modules = [
                ./installer
                { nixpkgs.hostPlatform = system; }
              ];
            }).config.system.build.isoImage;
          in
          {
            checks = {
              agent-policy = pkgs.agent-policy;
              pi-bash = pkgs.piPackages.bash;
              pi-cgroup = pkgs.piPackages.cgroup;
              pi-permissions = pkgs.piPackages.permissions;
              installer-iso = installerIso;
            } // nixosMachines;

            packages.installer-iso = installerIso;
          }
        )))
      (flake-utils.lib.eachSystem [ "x86_64-linux" ] (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = getSystemOverlays system { };
            config = { allowUnfree = true; };
          };
        in
        {
          # NixOS module tests
          checks = import ./tests
            {
              inherit pkgs system inputs;
              lib = nixpkgs.lib;
            } // {
            rekeyed-secrets = import ./lib/checkRekeyedSecrets.nix {
              inherit pkgs;
              inherit (self) nixosConfigurations;
              lib = nixpkgs.lib;
              root = ./.;
            };
          }
          # Every package's passthru.tests, as nixpkgs CI runs them.
          // nixpkgs.lib.concatMapAttrs
            (name: pkg: nixpkgs.lib.mapAttrs' (test: drv: nixpkgs.lib.nameValuePair "${name}-${test}" drv) (pkg.passthru.tests or { }))
            self.packages.${system};

          # App to auto-generate all snapshots: `nix run .#generate-snapshots`
          apps.generate-snapshots = {
            type = "app";
            program = "${import ./tests/generate-snapshots.nix {
            inherit pkgs system inputs;
            lib = nixpkgs.lib;
          }}/bin/generate-snapshots";
          };
        }
      ));
}
