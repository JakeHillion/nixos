{ testers, merge-bot }:

testers.runNixOSTest {
  name = "merge-bot";

  nodes.machine = { config, lib, pkgs, ... }: {
    imports = [ ../../modules/services/merge-bot ];

    options = {
      age.secrets = lib.mkOption { type = lib.types.attrs; default = { }; };
      custom.impermanence = {
        enable = lib.mkEnableOption "impermanence";
        extraDirs = lib.mkOption { type = lib.types.listOf lib.types.str; default = [ ]; };
        cache.enable = lib.mkEnableOption "impermanence cache";
        cache.extraDirs = lib.mkOption { type = lib.types.listOf lib.types.str; default = [ ]; };
      };
    };

    config = {
      services.gitea = {
        enable = true;
        database.type = "sqlite3";
        settings = {
          server = {
            HTTP_ADDR = "127.0.0.1";
            ROOT_URL = "http://127.0.0.1:3000/";
            DISABLE_SSH = true;
          };
          service.DISABLE_REGISTRATION = true;
          # The bot listens on loopback, where Gitea delivers no webhooks by default.
          security.ALLOWED_HOST_LIST = "loopback";
        };
      };
      custom.services.merge_bot = {
        enable = true;
        package = merge-bot;
        giteaUrl = "http://127.0.0.1:3000";
        pollInterval = 1;
        tokenFile = "/run/merge-bot-token";
        web = {
          address = "127.0.0.1";
          port = 8097;
          publicUrl = "http://127.0.0.1:8097";
          clientId = "vm-oauth-client-id";
          clientSecretFile = "/run/merge-bot-oauth-secret";
        };
      };
      systemd.services.merge-bot.wantedBy = lib.mkForce [ ];
      environment.systemPackages = [ config.services.gitea.package pkgs.git pkgs.python3 ];
      environment.etc."merge-bot-test.py".source = ./vm.py;
    };
  };

  testScript = ''
    machine.start()
    machine.wait_for_unit("gitea.service")
    machine.wait_for_open_port(3000)
    try:
        status, output = machine.execute("python3 /etc/merge-bot-test.py 2>&1")
        print(output)
        assert status == 0, "merge queue scenarios failed"
    finally:
        print(machine.succeed("journalctl -u merge-bot -u gitea --no-pager -n 100"))
  '';
}
