{ config, lib, pkgs, ... }:

let
  cfg = config.custom.networking.wifi.identity;
  directory = "/var/lib/wifi-identity";
in
{
  options.custom.networking.wifi.identity = {
    enable = lib.mkEnableOption "generating this host's own key and certificate for the home wifi";

    key = lib.mkOption {
      type = lib.types.str;
      default = "${directory}/key.pem";
      readOnly = true;
      description = "The host's private key, readable by root only. It never leaves the host.";
    };

    certificate = lib.mkOption {
      type = lib.types.str;
      default = "${directory}/cert.pem";
      readOnly = true;
      description = "The host's certificate, which others trust by pinning it.";
    };
  };

  config = lib.mkIf cfg.enable {
    custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable [ directory ];

    systemd.services.wifi-identity = {
      description = "Generate the host's wifi key and certificate";
      wantedBy = [ "multi-user.target" ];
      unitConfig.ConditionPathExists = "!${cfg.key}";
      path = [ pkgs.openssl ];

      serviceConfig = {
        Type = "oneshot";
        StateDirectory = "wifi-identity";
        UMask = "0077";
        PrivateNetwork = true;
        PrivateTmp = true;
        ProtectHome = true;
        ProtectSystem = "strict";
      };

      # CA:FALSE is what stops the key from vouching for other certificates.
      # The key gets its name last, as its presence means both are complete.
      # iwd only loads RSA keys.
      script = ''
        cd ${directory}
        openssl req -x509 -newkey rsa:3072 -noenc -days 7300 \
          -subj "/CN=${config.networking.fqdn}" \
          -addext "subjectAltName=DNS:${config.networking.fqdn}" \
          -addext "basicConstraints=critical,CA:FALSE" \
          -addext "keyUsage=critical,digitalSignature,keyEncipherment" \
          -addext "extendedKeyUsage=clientAuth,serverAuth" \
          -keyout key.new -out cert.pem
        chmod 0644 cert.pem
        sync
        mv key.new key.pem
      '';
    };
  };
}
