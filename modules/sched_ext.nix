{ config, pkgs, lib, utils, ... }:

let
  cfg = config.custom.sched_ext;

  # Only the one scheduler, rather than the closure of every scx scheduler.
  scx_lavd = pkgs.runCommand "scx_lavd" { } ''
    mkdir -p $out/bin
    install ${pkgs.unstable.scx.rustscheds}/bin/scx_lavd $out/bin
  '';
in
{
  options.custom.sched_ext = {
    enable = lib.mkEnableOption "sched_ext";

    scheduler = lib.mkOption {
      description = "Scheduler to activate";
      type = with lib.types; nullOr (enum [
        "scx_lavd"
      ]);
      default = null;
    };

    extraArgs = lib.mkOption {
      description = "Arguments passed to the scheduler";
      type = with lib.types; listOf str;
      default = [ ];
    };
  };

  config = lib.mkIf cfg.enable (lib.mkMerge [
    {
      assertions = [{
        assertion = config.boot.kernelPackages.kernelAtLeast "6.12";
        message = "sched_ext requires a kernel >=6.12";
      }];

      boot.kernelPackages =
        lib.mkOverride 999 (if pkgs.linuxPackages.kernelAtLeast "6.12" then pkgs.linuxPackages
        else if pkgs.linuxPackages_latest.kernelAtLeast "6.12" then pkgs.linuxPackages_latest
        else if pkgs.unstable.linuxPackages_latest.kernelAtLeast "6.12" then pkgs.unstable.linuxPackages_latest
        else pkgs.unstable.linuxPackages_testing);
    }

    (lib.mkIf (cfg.scheduler == "scx_lavd") {
      systemd.services.scx = {
        description = "sched_ext scheduler";
        wantedBy = [ "multi-user.target" ];

        unitConfig.ConditionPathIsDirectory = "/sys/kernel/sched_ext";
        startLimitIntervalSec = 30;
        startLimitBurst = 2;

        serviceConfig = {
          Type = "simple";
          ExecStart = utils.escapeSystemdExecArgs ([ "${scx_lavd}/bin/scx_lavd" ] ++ cfg.extraArgs);
          Restart = "on-failure";
        };
      };
    })
  ]);
}

