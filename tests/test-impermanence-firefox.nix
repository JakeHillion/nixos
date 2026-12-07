# Test Firefox persistence - verifies the bind mounts and the directories created for them
{ testLib, lib, ... }:

let
  inherit (testLib) evalConfig;

  config = evalConfig {
    modules = [{
      custom.impermanence.enable = true;
      custom.desktop.firefox.enable = true;
    }];
  };

in
{
  fileSystems = lib.attrsets.filterAttrs (path: _: lib.strings.hasPrefix "/home/" path) config.config.fileSystems;
  system.activationScripts.createPersistentUserDirs.text =
    config.config.system.activationScripts.createPersistentUserDirs.text;
}
