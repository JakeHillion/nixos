{ pkgs, lib, config, ... }:

let
  cfg = config.custom.home.git;

  jj-update-pr-unwrapped = pkgs.writers.writePython3Bin "jj-update-pr"
    {
      libraries = [ pkgs.python3Packages.pyyaml ];
    }
    (builtins.readFile ./jj-update-pr.py);

  # gh supplies the GitHub token; jj comes from the alias that invokes this.
  jj-update-pr = pkgs.symlinkJoin {
    name = "jj-update-pr";
    paths = [ jj-update-pr-unwrapped ];
    nativeBuildInputs = [ pkgs.makeWrapper ];
    postBuild = ''
      wrapProgram $out/bin/jj-update-pr \
        --prefix PATH : ${lib.makeBinPath [ pkgs.gh ]}
    '';
  };
in
{
  options.custom.home.git = {
    enable = lib.mkEnableOption "git";
  };

  config = lib.mkIf cfg.enable {
    home-manager.users.jake = {
      home.packages = with pkgs; [ git-branchless unstable.jujutsu ];

      programs = {
        sapling = lib.mkIf (config.custom.user == "jake") {
          enable = true;
          userName = "Jake Hillion";
          userEmail = "jake@hillion.co.uk";

          extraConfig = {
            ui = {
              "merge:interactive" = ":merge3";
            };
          };
        };

        jujutsu = lib.mkIf (config.custom.user == "jake") {
          enable = true;
          package = pkgs.unstable.jujutsu;
          settings = {
            user = {
              name = "Jake Hillion";
              email = "jake@hillion.co.uk";
            };
            templates = {
              git_push_bookmark = "\"jj/\" ++ change_id.short()";
            };
            ui = {
              default-command = "log";
              pager = "${lib.getExe pkgs.less} -FRX";
            };
            remotes.origin.fetch-bookmarks = "~ogygia/deployed-commits-archive";
            aliases = {
              submit-stack = [ "git" "push" "--change" "trunk()..@-" ];
              update-pr = [ "util" "exec" "--" "${jj-update-pr}/bin/jj-update-pr" ];
              newt = [ "util" "exec" "--" "bash" "-c" "jj git fetch && jj new 'trunk()'" "" ];
              rpull = [ "util" "exec" "--" "bash" "-c" "jj git fetch && jj rebase -d 'trunk()'" ];
            };
          };
        };

        git = lib.mkIf (config.custom.user == "jake") {
          enable = true;

          settings = {
            user = {
              name = "Jake Hillion";
              email = "jake@hillion.co.uk";
            };
            pull = {
              rebase = true;
            };
            merge = {
              conflictstyle = "diff3";
            };
            init = {
              defaultBranch = "main";
            };
          };
        };
      };
    };
  };
}
