{ config, lib, ... }:

let
  registry = config.custom.network;
  name = lib.strings.removeSuffix ".${config.ogygia.domain}" config.networking.fqdn;

  # The routed network this host's interface carries untagged, if it has a
  # registry record. Its router serves NTP on it.
  untagged = lib.attrsets.attrNames (lib.attrsets.filterAttrs
    (netName: membership: !membership.tagged && registry.networks.${netName}.router != null)
    (registry.devices.${name}.net or { }));
in
{
  config = lib.mkIf (untagged != [ ]) {
    services.chrony = {
      enable = true;
      servers = [ registry.networks.${lib.lists.head untagged}.gateway ];
    };
  };
}
