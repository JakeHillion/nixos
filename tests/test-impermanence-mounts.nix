# Impermanence with cache enabled snapshot test
{ testLib, lib, ... }:

let
  inherit (testLib) evalConfig;

  config = evalConfig {
    modules = [{
      custom.impermanence.enable = true;
      custom.impermanence.cache = {
        enable = true;
        device = "/dev/sda3";
        extraDirs = [ "/var/cache/example" ];
      };
    }];
  };

in
{
  fileSystems."/data".neededForBoot = config.config.fileSystems."/data".neededForBoot;
  persistentStoragePaths = lib.lists.sort (a: b: a < b) (lib.lists.unique (lib.lists.concatMap
    (fs: fs.depends)
    (builtins.filter (fs: builtins.elem "bind" fs.options) (builtins.attrValues config.config.fileSystems))));
}
