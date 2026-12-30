{ config, pkgs, lib, ... }:

let
  cfg = config.custom.networking.router;
  registry = config.custom.network;

  ip = import ./lib.nix { inherit lib; };
in
{
  options.custom.networking.router = {
    auto = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Whether to route the networks the registry assigns to this host";
    };

    interface = lib.mkOption {
      type = lib.types.str;
      description = "Interface carrying the networks' VLANs";
    };

    networks = lib.mkOption {
      type = lib.types.attrsOf (lib.types.submodule {
        options = {
          subnetId = lib.mkOption {
            type = lib.types.ints.positive;
            description = "ID of this network's DHCP subnet. Leases are stored under it, so it must never change.";
          };

          dnsServers = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "DNS servers for this network";
          };

          internetAccess = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Whether this network has access to the internet";
          };

          trustedNetwork = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Whether this network is trusted to access the router";
          };
        };
      });
      description = "Router settings for the networks this host routes, by network name";
    };

    portForwarding = lib.mkOption {
      type = lib.types.listOf (lib.types.submodule {
        options = {
          description = lib.mkOption {
            type = lib.types.str;
            description = "Description of the port forwarding rule";
          };

          externalPort = lib.mkOption {
            type = lib.types.int;
            description = "External port to forward";
          };

          internalIP = lib.mkOption {
            type = lib.types.str;
            description = "Internal IP address to forward to";
          };

          internalPort = lib.mkOption {
            type = lib.types.nullOr lib.types.int;
            default = null;
            description = "Internal port to forward to (defaults to same as external)";
          };

          protocol = lib.mkOption {
            type = lib.types.enum [ "tcp" "udp" ];
            default = "tcp";
            description = "Protocol for port forwarding";
          };

          loopbackEnabled = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Whether to enable NAT loopback for this port forward";
          };
        };
      });
      default = [ ];
      description = "Port forwarding rules";
    };

    flows = lib.mkOption {
      type = lib.types.listOf (lib.types.submodule {
        options = {
          description = lib.mkOption {
            type = lib.types.str;
            description = "Description of the flow";
          };

          from = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            description = "Interface the traffic arrives on, or null for any. A network's interface is named after the network.";
          };

          to = lib.mkOption {
            type = lib.types.str;
            description = "Interface the traffic leaves on";
          };

          host = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            description = "Registered device on the destination network that the flow is limited to";
          };

          tcp = lib.mkOption {
            type = lib.types.listOf lib.types.port;
            default = [ ];
            description = "TCP ports the flow is limited to";
          };

          udp = lib.mkOption {
            type = lib.types.listOf lib.types.port;
            default = [ ];
            description = "UDP ports the flow is limited to";
          };
        };
      });
      default = [ ];
      description = "Traffic the router forwards between interfaces, beyond what each network's settings allow. Replies to a flow from a named interface are allowed back.";
    };

    wan = {
      interface = lib.mkOption {
        type = lib.types.str;
        description = "Interface that traffic to and from the internet uses";
      };

      address = lib.mkOption {
        type = lib.types.nullOr lib.types.str;
        default = null;
        description = "Static IP address of the WAN, for NAT reflection/loopback";
      };

      uplinks = lib.mkOption {
        type = lib.types.attrsOf (lib.types.submodule {
          options = {
            macAddress = lib.mkOption {
              type = lib.types.nullOr lib.types.str;
              default = null;
              description = "MAC address to set on the uplink (for ISP identification)";
            };

            initrd = lib.mkOption {
              type = lib.types.bool;
              default = false;
              description = "Whether the uplink is brought up in initrd";
            };
          };
        });
        description = ''
          Physical interfaces the WAN runs over, by name: the WAN interface
          itself, or what carries it when it is a tunnel. Each takes DHCP,
          and inbound traffic on it is dropped like the WAN's.
        '';
      };
    };

    extraForwardRules = lib.mkOption {
      type = lib.types.lines;
      default = "";
      description = "Extra nftables rules at the start of the forward chain, ahead of every rule the router derives";
    };

    extraInputRules = lib.mkOption {
      type = lib.types.lines;
      default = "";
      description = "Extra nftables rules to add to the input chain";
    };
  };

  config =
    let
      # The registry names fleet hosts by their FQDN without the fleet domain
      self = lib.strings.removeSuffix ".${config.ogygia.domain}" config.networking.fqdn;

      # Networks this host routes, with their router settings
      routed = lib.attrsets.filterAttrs (_: netCfg: netCfg.router == self) registry.networks;
      networks = lib.attrsets.mapAttrs (netName: netCfg: netCfg // cfg.networks.${netName}) routed;

      # Filter networks that have DHCP enabled
      dhcpNetworks = lib.attrsets.filterAttrs (_: netCfg: netCfg.pool != null) networks;

      # Networks carrying a public prefix the ISP routes here, whose hosts
      # use their public addresses directly
      publicNetworks = lib.attrsets.filterAttrs (_: netCfg: netCfg.routed4 != null || netCfg.routed6 != null) networks;
      routed4 = lib.lists.filter (prefix: prefix != null) (lib.attrsets.mapAttrsToList (_: netCfg: netCfg.routed4) networks);

      # A unique local prefix reaches nothing beyond the router
      isGlobal = prefix: !(lib.strings.hasPrefix "fd" prefix);

      # Networks whose hosts reach the internet over IPv6
      internet6InterfaceNames = lib.attrsets.attrNames (lib.attrsets.filterAttrs
        (_: netCfg: netCfg.internetAccess && netCfg.ipv6 != null && isGlobal netCfg.ipv6)
        networks);

      # Whether any routed network has IPv6
      hasIpv6 = lib.lists.any (netCfg: netCfg.gateway6 != null) (lib.attrsets.attrValues networks);

      quote = lib.strings.concatMapStringsSep ", " (i: "\"${i}\"");

      flowRules = flow:
        let
          interfaces = lib.strings.optionalString (flow.from != null) "iifname \"${flow.from}\" " + "oifname \"${flow.to}\"";
          host = registry.devices.${flow.host}.net.${flow.to};
          addresses =
            if flow.host == null then [ "" ]
            else lib.lists.optional (host.ipv4 != null) " ip daddr ${host.ipv4}"
              ++ lib.lists.optional (host.ipv6 != null) " ip6 daddr ${host.ipv6}";
          ports = protocol: list: " ${protocol} dport { ${lib.strings.concatMapStringsSep ", " toString list} }";
          services =
            if flow.tcp == [ ] && flow.udp == [ ] then [ "" ]
            else lib.lists.optional (flow.tcp != [ ]) (ports "tcp" flow.tcp)
              ++ lib.lists.optional (flow.udp != [ ]) (ports "udp" flow.udp);
        in
        lib.lists.concatMap
          (address: map (service: "${interfaces}${address}${service} counter accept comment \"${flow.description}\"") services)
          addresses
        ++ lib.lists.optional (flow.from != null)
          "iifname \"${flow.to}\" oifname \"${flow.from}\" ct state { established, related } counter accept comment \"${flow.description} replies\"";

      # Hosts on a public network are reachable for ICMP and for replies, and
      # reach the WAN only from their public addresses
      publicRules = netName: netCfg:
        [
          "oifname \"${netName}\" meta l4proto { icmp, ipv6-icmp } counter accept comment \"ICMP to ${netName}\""
          "oifname \"${netName}\" ct state { established, related } counter accept comment \"Established to ${netName}\""
        ]
        ++ lib.lists.optional (netCfg.routed4 != null)
          "iifname \"${netName}\" oifname \"${cfg.wan.interface}\" ip saddr ${netCfg.routed4} counter accept comment \"${netName} to WAN\""
        ++ lib.lists.optional (netCfg.routed6 != null)
          "iifname \"${netName}\" oifname \"${cfg.wan.interface}\" ip6 saddr ${netCfg.routed6} counter accept comment \"${netName} to WAN over IPv6\""
        ++ [
          "iifname \"${netName}\" ct state { established, related } counter accept comment \"Established from ${netName}\""
        ];

      # Networks with an IPv6 prefix, in VLAN order
      slaacNetworks = lib.lists.sort (a: b: networks.${a}.vlan < networks.${b}.vlan)
        (lib.attrsets.attrNames (lib.attrsets.filterAttrs (_: netCfg: netCfg.ipv6 != null) networks));

      uplinks = lib.attrsets.attrNames cfg.wan.uplinks;

      # Interfaces whose inbound traffic is dropped unless explicitly allowed
      untrustedInterfaces = lib.lists.unique ([ cfg.wan.interface ] ++ uplinks);

      # Each network's interface on the router is a VLAN named after it
      trustedInterfaceNames = lib.attrsets.attrNames
        (lib.attrsets.filterAttrs (_: netCfg: netCfg.trustedNetwork) networks);
      internetInterfaceNames = lib.attrsets.attrNames
        (lib.attrsets.filterAttrs (_: netCfg: netCfg.internetAccess) networks);

      # Helper to determine if a port forward is for the router itself
      isRouterService = rule:
        builtins.elem rule.internalIP (lib.attrsets.mapAttrsToList (_: netCfg: netCfg.gateway) networks);

      # DHCP reservations for the registered devices with an address on a network
      reservations = netName:
        let
          devices = lib.attrsets.filterAttrs
            (_: device: device.mac != null && (device.net.${netName}.ipv4 or null) != null)
            registry.devices;
          address = devName: devices.${devName}.net.${netName}.ipv4;
        in
        map
          (devName: {
            ip-address = address devName;
            hw-address = devices.${devName}.mac;
            hostname = lib.lists.head (lib.strings.splitString "." devName);
          })
          (lib.lists.sort (a: b: ip.toInt (address a) < ip.toInt (address b)) (lib.attrsets.attrNames devices));
    in
    lib.mkIf cfg.auto {
      # Every routed network has router settings, even if only the defaults
      custom.networking.router.networks = lib.attrsets.mapAttrs (_: _: { }) routed;

      networking = {
        # Disable firewall and NAT since we'll configure nftables
        firewall.enable = lib.mkForce false;
        nat.enable = lib.mkForce false;

        # Disable global DHCP - we'll configure per interface
        useDHCP = false;

        # Each network is a VLAN on the trunk interface
        vlans = lib.attrsets.mapAttrs
          (_: netCfg: {
            id = netCfg.vlan;
            interface = cfg.interface;
          })
          networks;

        # Configure network interfaces
        interfaces =
          lib.attrsets.genAttrs uplinks (_: { useDHCP = true; }) //
          # The router is the gateway of each network
          lib.attrsets.mapAttrs
            (_: netCfg: {
              ipv4.addresses = [
                {
                  address = netCfg.gateway;
                  prefixLength = ip.prefixLength netCfg.ipv4;
                }
              ];
              ipv6.addresses = lib.lists.optional (netCfg.gateway6 != null) {
                address = netCfg.gateway6;
                prefixLength = if netCfg.ipv6 != null then ip.prefixLength netCfg.ipv6 else 64;
              };
            })
            networks;

        # Configure nftables firewall
        nftables = {
          enable = true;
          ruleset = ''
            table inet filter {
              chain output {
                type filter hook output priority 100; policy accept;
              }

              chain input {
                type filter hook input priority filter; policy drop;

                # Allow all loopback traffic
                iifname "lo" counter accept

                # Allow trusted networks to access the router
                iifname {
                  ${lib.strings.concatStringsSep ",\n      " (map (i: "\"${i}\"") (["lo"] ++ trustedInterfaceNames ++ ["neb.ogygia"]))}
                } counter accept

                # Every network can reach the router's NTP server
                iifname {
                  ${lib.strings.concatStringsSep ",\n      " (map (i: "\"${i}\"") (lib.attrsets.attrNames networks))}
                } udp dport 123 counter accept comment "NTP"

                # Allow ICMP from anywhere
                ip protocol icmp counter accept comment "accept all ICMP types"

                # Allow established connections
                ct state { established, related } counter accept

                # Allow specific services from WAN (both router services and port forwarding)
                ${lib.strings.concatStringsSep "\n    " 
                  (map (rule: 
                    "meta nfproto ipv4 iifname \"${cfg.wan.interface}\" ${rule.protocol} dport ${toString rule.externalPort} counter accept comment \"${rule.description}\""
                  ) cfg.portForwarding)
                }

                # ICMPv6 (NDP, PMTU) from the WAN and from public networks
                ${lib.strings.concatStringsSep "\n    " (
                  lib.lists.optional hasIpv6 "meta nfproto ipv6 iifname \"${cfg.wan.interface}\" meta l4proto ipv6-icmp counter accept comment \"WAN ICMPv6\""
                  ++ lib.attrsets.mapAttrsToList (netName: _: "meta nfproto ipv6 iifname \"${netName}\" meta l4proto ipv6-icmp counter accept comment \"${netName} ICMPv6\"")
                    (lib.attrsets.filterAttrs (_: netCfg: netCfg.routed6 != null) publicNetworks)
                )}

                # Extra input rules
                ${cfg.extraInputRules}

                # Drop all other WAN traffic
                iifname {
                  ${lib.strings.concatStringsSep ",\n      " (map (i: "\"${i}\"") untrustedInterfaces)}
                } counter drop
              }

              chain forward {
                type filter hook forward priority filter; policy drop;

                # Extra forward rules
                ${cfg.extraForwardRules}

                # Allow trusted LAN to WAN (internet access)
                meta nfproto ipv4 iifname {
                  ${lib.strings.concatStringsSep ",\n      " (map (i: "\"${i}\"") internetInterfaceNames)}
                } oifname {
                  "${cfg.wan.interface}"
                } counter accept comment "Allow trusted LAN to WAN"

                # Allow established connections back to LANs
                meta nfproto ipv4 iifname {
                  "${cfg.wan.interface}"
                } oifname {
                  ${lib.strings.concatStringsSep ",\n      " (map (i: "\"${i}\"") internetInterfaceNames)}
                } ct state { established, related } counter accept comment "Allow established back to LANs"

                # The same over IPv6, for networks with a global prefix
                ${lib.strings.concatStringsSep "\n    " (lib.lists.optionals (internet6InterfaceNames != [ ]) [
                  ''meta nfproto ipv6 iifname { ${quote internet6InterfaceNames} } oifname "${cfg.wan.interface}" counter accept comment "Allow trusted LAN to WAN over IPv6"''
                  ''meta nfproto ipv6 iifname "${cfg.wan.interface}" oifname { ${quote internet6InterfaceNames} } ct state { established, related } counter accept comment "Allow established back to LANs over IPv6"''
                ])}

                # Port forwarding rules. A forward to the router itself is never
                # forwarded, so only the input chain accepts it.
                ${lib.strings.concatStringsSep "\n    " 
                  (map (rule: 
                    if rule.internalPort != null then
                      "ip daddr ${rule.internalIP} ${rule.protocol} dport ${toString rule.internalPort} counter accept comment \"${rule.description}\""
                    else
                      "ip daddr ${rule.internalIP} ${rule.protocol} dport ${toString rule.externalPort} counter accept comment \"${rule.description}\""
                  ) (lib.lists.filter (rule: !(isRouterService rule)) cfg.portForwarding))
                }

                # Flows between interfaces
                ${lib.strings.concatStringsSep "\n    " (lib.lists.concatMap flowRules cfg.flows)}

                # Public networks
                ${lib.strings.concatStringsSep "\n    " (lib.lists.flatten (lib.attrsets.mapAttrsToList publicRules publicNetworks))}
              }
            }

            table ip nat {
              chain prerouting {
                type nat hook prerouting priority filter; policy accept;

                # Port forwarding (skip DNAT for router services)
                ${lib.strings.concatStringsSep "\n    " 
                  (map (rule: 
                    "iifname ${cfg.wan.interface} ${rule.protocol} dport ${toString rule.externalPort} counter dnat to ${rule.internalIP}:${
                      toString (if rule.internalPort != null then rule.internalPort else rule.externalPort)
                    }"
                  ) (lib.lists.filter (rule: !(isRouterService rule)) cfg.portForwarding))
                }
                
                # NAT loopback/reflection for internal clients accessing WAN IP
                ${lib.strings.optionalString (cfg.wan.address != null) (
                  lib.strings.concatStringsSep "\n    " 
                  (lib.lists.flatten 
                    (map (rule: 
                      if (rule.loopbackEnabled) then
                        # Clients connect from the trusted networks
                        map (iface:
                          "iifname ${iface} ip daddr ${cfg.wan.address} ${rule.protocol} dport ${toString rule.externalPort} counter dnat to ${rule.internalIP}:${
                            toString (if rule.internalPort != null then rule.internalPort else rule.externalPort)
                          }"
                        ) trustedInterfaceNames
                      else
                        []
                    ) cfg.portForwarding)
                  )
                )}
              }

              chain postrouting {
                type nat hook postrouting priority filter; policy accept;

                # Masquerade outgoing WAN traffic
                oifname "${cfg.wan.interface}" ${lib.strings.optionalString (routed4 != [ ]) "ip saddr != { ${lib.strings.concatStringsSep ", " routed4} } "}masquerade

              }
            }
          '';
        };
      };

      # Public addresses are only valid as sources from their own network
      networking.nftables.tables = lib.attrsets.mapAttrs'
        (netName: netCfg: lib.attrsets.nameValuePair "${netName}-antispoof" {
          family = "inet";
          content = ''
            chain prerouting {
              type filter hook prerouting priority raw; policy accept;
              ${lib.strings.optionalString (netCfg.routed4 != null) ''iifname != "${netName}" ip saddr ${netCfg.routed4} counter drop comment "${netName} IPv4 prefix from elsewhere"''}
              ${lib.strings.optionalString (netCfg.routed6 != null) ''iifname != "${netName}" ip6 saddr ${netCfg.routed6} counter drop comment "${netName} IPv6 prefix from elsewhere"''}
            }
          '';
        })
        publicNetworks;

      # Configure kernel IP forwarding for routing
      boot.kernel.sysctl = {
        "net.ipv4.conf.all.forwarding" = true;
        "net.ipv6.conf.all.forwarding" = lib.mkIf hasIpv6 true;
      };

      # Advertise each IPv6 prefix for SLAAC. A unique local prefix reaches
      # nothing beyond the router, so on it the router is not a default router.
      services.radvd = lib.mkIf (slaacNetworks != [ ]) {
        enable = true;
        config = lib.strings.concatMapStrings
          (netName: ''
            interface ${netName} {
              AdvSendAdvert on;
              AdvManagedFlag off;
              AdvOtherConfigFlag off;${lib.strings.optionalString (!(isGlobal networks.${netName}.ipv6)) "\n  AdvDefaultLifetime 0;"}
              prefix ${networks.${netName}.ipv6} {
                AdvOnLink on;
                AdvAutonomous on;
                AdvRouterAddr on;
              };
            };
          '')
          slaacNetworks;
      };

      # Set an uplink's MAC via a .link file so udev applies it the moment the
      # interface appears (in initrd too, since stage 2 .link files are bundled
      # into systemd stage 1's initramfs). Needed for tang/clevis unlock against
      # an upstream that expects a stable MAC.
      systemd.network.links = lib.attrsets.mapAttrs'
        (uplink: uplinkCfg: lib.attrsets.nameValuePair "10-${uplink}" {
          matchConfig.OriginalName = uplink;
          linkConfig.MACAddress = uplinkCfg.macAddress;
        })
        (lib.attrsets.filterAttrs (_: uplinkCfg: uplinkCfg.macAddress != null) cfg.wan.uplinks);

      # The router's own networks are not needed to reach tang, so initrd
      # only brings up the uplinks marked for it.
      boot.initrd.systemd.network =
        let
          disable = names: lib.attrsets.genAttrs (map (name: "40-${name}") names) (_: { enable = false; });
        in
        {
          netdevs = disable (lib.attrsets.attrNames networks);
          networks = disable (lib.attrsets.attrNames networks ++ [ cfg.interface ]
            ++ lib.attrsets.attrNames (lib.attrsets.filterAttrs (_: uplinkCfg: !uplinkCfg.initrd) cfg.wan.uplinks));
        };

      # The router resolves through its configured nameservers. Ignoring the
      # leases' DNS servers also stops networkd pinning host routes to them via
      # the uplinks.
      systemd.network.networks = lib.mkIf config.networking.useNetworkd (
        lib.attrsets.listToAttrs (map (uplink: lib.attrsets.nameValuePair "40-${uplink}" { dhcpV4Config.UseDNS = false; }) uplinks)
        //
        # The VLANs' parent carries no addresses and never leaves the configuring
        # state, which holds network-online.target until wait-online times out.
        {
          "40-${cfg.interface}".linkConfig.RequiredForOnline = "no";
        } //
        # A routed public prefix is on-link on its network
        lib.attrsets.mapAttrs'
          (netName: netCfg: lib.attrsets.nameValuePair "40-${netName}" {
            routes = map (prefix: { Destination = prefix; })
              (lib.lists.filter (prefix: prefix != null) [ netCfg.routed4 netCfg.routed6 ]);
          })
          publicNetworks
      );

      custom.impermanence.extraDirs = lib.mkIf (config.custom.impermanence.enable && dhcpNetworks != { }) [
        "/var/lib/private/kea"
      ];

      # Serve time to every network. The host sets the upstream servers.
      services.chrony = {
        enable = true;
        extraConfig = lib.strings.concatMapStringsSep "\n" (prefix: "allow ${prefix}")
          (lib.lists.filter (prefix: prefix != null) (lib.lists.concatMap
            (netCfg: [ netCfg.ipv4 netCfg.ipv6 netCfg.routed4 netCfg.routed6 ])
            (lib.attrsets.attrValues networks)));
      };

      # Configure DHCP server for networks that have it enabled
      services.kea.dhcp4 = lib.mkIf (dhcpNetworks != { }) {
        enable = true;

        settings = {
          # Configure interfaces for DHCP
          interfaces-config = {
            interfaces = lib.attrsets.attrNames dhcpNetworks;
            service-sockets-max-retries = 60;
            service-sockets-retry-wait-time = 5000;
          };

          lease-database = {
            type = "memfile";
            persist = true;
            name = "/var/lib/kea/dhcp4.leases";
          };

          # Define APC option for vendor-specific requirements
          option-def = [
            {
              name = "cookie";
              space = "vendor-encapsulated-options-space";
              code = 1;
              type = "string";
              array = false;
            }
          ];

          # Define APC client class
          client-classes = [
            {
              name = "APC";
              test = "option[vendor-class-identifier].text == 'APC'";
              option-data = [
                {
                  always-send = true;
                  name = "vendor-encapsulated-options";
                }
                {
                  name = "cookie";
                  space = "vendor-encapsulated-options-space";
                  code = 1;
                  data = "1APC";
                }
              ];
            }
          ];

          # Configure DHCP subnets
          subnet4 =
            lib.attrsets.mapAttrsToList
              (name: netCfg: {
                id = netCfg.subnetId;
                subnet = netCfg.ipv4;
                interface = name;

                # Configure DHCP pools
                pools = [{
                  pool = "${netCfg.pool.start} - ${netCfg.pool.end}";
                }];

                # Configure DHCP options
                option-data = [
                  {
                    name = "routers";
                    data = netCfg.gateway;
                  }
                  {
                    name = "broadcast-address";
                    data = ip.broadcast netCfg.ipv4;
                  }
                  {
                    name = "domain-name-servers";
                    data = lib.strings.concatStringsSep ", "
                      (if netCfg.dnsServers != [ ] then netCfg.dnsServers else [ "1.1.1.1" "8.8.8.8" ]);
                  }
                  {
                    name = "ntp-servers";
                    data = netCfg.gateway;
                  }
                ];

                reservations = reservations name;
              })
              dhcpNetworks;
        };
      };

      systemd.services.kea-dhcp4-server = lib.mkIf (dhcpNetworks != { }) {
        serviceConfig = {
          Restart = lib.mkForce "always";
          RestartSec = "15s";
        };
      };
    };
}
