# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Read [README.md](README.md) for architectural context. It documents cross-cutting strategies — such as the two secret-management mechanisms — that this guide assumes.

## Build and Development Commands

```bash
# Test configuration for a specific host
nix build '.#nixosConfigurations."hostname.domain.tld".config.system.build.toplevel'

# Format code (required before committing)
nix fmt

# Run all checks (linting + tests)
nix flake check --all-systems

# Regenerate test snapshots
nix run .#generate-snapshots

# Build closure and transfer to slow host
STORE_PATH=$(nix build --no-link --print-out-paths '.#nixosConfigurations."boron.cx.neb.jakehillion.me".config.system.build.toplevel')
nix-store --export $(nix-store --query --requisites $STORE_PATH) | zstd > closure.nar.zst
cat closure.nar.zst | ssh boron.cx.neb.jakehillion.me sh -c 'unzstd | sudo nix-store --import'
```

## Project Structure

- `/hosts/` - Host-specific configurations (18 hosts, each in `<fqdn>/default.nix`)
- `/castaways/` - Fleet members with no NixOS configuration, each in `<fqdn>/default.nix` (see [Adding a New Castaway](#adding-a-new-castaway))
- `/modules/` - Reusable NixOS modules (networking, services, www, etc.)
  - `/modules/networking/` - Network registry schema, router, and DHCP configuration
- `/network/` - Network registry data (see [Network Registry and Router Configuration](#network-registry-and-router-configuration))
- `/models/` - Hardware configuration templates (8 models for different hardware)
- `/lib/` - Shared Nix utilities (`mkSystem.nix` for host composition, `mkCastaway.nix` for castaways)
- `/pkgs/` - Custom package definitions
- `/secrets/` - Encrypted secrets via agenix
- `/scripts/` - Utility scripts
- `/tests/` - Module tests with snapshot verification

## Ogygia and Domain Configuration

This repository follows [ogygia-nix](https://github.com/JakeHillion/ogygia-nix) methodologies. Ogygia provides fleet coordination, configuration revision tracking, and peer-to-peer binary caching (irisd).

The key option is `config.ogygia.domain` which resolves to `"neb.jakehillion.me"` and is used in **47+ files** for constructing host FQDNs. Host names in the codebase use the pattern `<name>.<location>.${config.ogygia.domain}` (e.g., `boron.cx.${config.ogygia.domain}` → `boron.cx.neb.jakehillion.me`). Never hardcode the domain — always use `config.ogygia.domain`.

The `custom.ogygia.enable` option (enabled by default in `modules/defaults.nix`) wraps the upstream ogygia module, configuring domain, git remote, nebula, irisd, and etcd integration.

## Key Modules and Abstractions

### Network Registry and Router Configuration

The home networks are described in two layers:

- `/network/` - The network registry: TOML data holding the facts that more than one machine has to agree on.
  - `networks.toml` - Network segments by name: VLAN ID, and for a routed network its IPv4 and IPv6 prefixes, the device that routes it, and the DHCP pool.
  - `devices.toml` - Network interfaces by device name: MAC address and the networks the interface is on, each with its address and whether the interface carries it as a tagged VLAN. Fleet hosts are named by their FQDN without the fleet domain (e.g. `stinger.pop`). A managed switch also has a `kind`.
  - `ports/<switch>.toml` - One port table per managed switch: what each port is cabled to. A port cabled to a registered device is just that device's name, and carries the networks of the device's interface. Any other port states its own `native` and `tagged` networks. A key such as `31-36` covers a range of ports.
- `modules/networking/registry.nix` - The registry's schema. It loads the TOML into the read-only `config.custom.network.{networks,devices,ports}` options, which every host can read.
- `modules/networking/router.nix` - Implements router functionality for the networks the registry assigns to the host.
- `modules/networking/host.nix` - Configures a host's interface from its own record, exposed as `config.custom.network.self`. Enable it with `custom.networking.host = { enable = true; interface = "eth0"; }`. The untagged network is configured on the interface itself and each tagged network on a VLAN interface named after it. Each network's `address` says how: `"dhcp"` (the default), `"static"` (the record's address, with the untagged network's gateway as the default route) or `"none"` (carried without an address). The record's `mtu` is applied too, and only the untagged network is brought up in initrd.

A host's record is also what its switch port is configured from, so to move a host to another network or give it a VLAN, change its record in `network/devices.toml`: the host and its port both follow. The two are deployed separately. Adding or removing a tagged network is safe in either order, but moving a host's untagged network leaves it on the wrong network until both have applied.

Anything that is one machine's behaviour (firewall policy, WAN, DHCP options) is not registry data. It stays in that machine's Nix.

To configure a new router:

1. Name the host as the `router` of its networks in `network/networks.toml`
2. Enable the router module in the host configuration:
   ```nix
   custom.networking.router = {
     auto = true;
     interface = "enp1s0f0";
     wan = {
       interface = "enp2s0";
       uplinks.enp2s0 = { };
     };
   };
   ```

Key design decisions:
- A router routes every network that names it as `router`
- Each network is a VLAN on the router's `interface`, named after the network
- The WAN is described once in `custom.networking.router.wan`: the interface traffic leaves on, and the physical uplinks it runs over, which take DHCP and are untrusted. In initrd only the uplinks marked `initrd` are brought up; the router's own networks never are
- Gateway addresses are always the first address of each prefix (e.g., 10.0.0.1 for 10.0.0.0/24), exposed as `config.custom.network.networks.<name>.gateway`
- DHCP is configured automatically for networks with a `pool`, with a reservation for every device registered on the network. Each needs a `subnetId` in the router's settings for it, which Kea stores leases under and so must never change
- A network's IPv6 prefix is advertised for SLAAC, with the router at its first address. On a unique local prefix the router does not advertise itself as a default router
- A network can carry public prefixes the ISP routes to the router (`routed4`, `routed6`). They are on-link on the network, leave the WAN without masquerading, and are dropped as source addresses anywhere else. Hosts use the network's gateway, which for IPv6 is the fixed link-local address `fe80::1`
- Router firewall (nftables) is configured from the per-network settings in `custom.networking.router.networks` (whether the network reaches the internet, and whether it may reach the router), with IPv6 internet access following from a global IPv6 prefix
- Anything else the router forwards is a flow in `custom.networking.router.flows`: from one interface to another, optionally limited to a registered device and to ports, with replies allowed back. `extraForwardRules` are raw rules placed ahead of everything derived, for what a flow cannot say (such as a drop)

Read `modules/networking/registry.nix` and `modules/networking/router.nix` directly when making changes — they contain the full schema with all available options (DNS servers, NTP servers, uplink MACs, port forwarding with protocol/loopback/internalPort, etc.).

### Switch Configuration

`modules/services/switches/` applies the registry to the managed switches. It runs on the host named in `locations.services.switches`, with one `activate-switch-<name>` oneshot unit per switch. Each unit is handed that switch's desired state (its VLANs and, for every port in its port table, the description, native VLAN and tagged VLANs), so a deploy re-runs exactly the units of the switches whose state changed.

- `edgeswitch.py` drives an EdgeSwitch over its SSH CLI. It diffs the desired state against the running config, sends the commands that close the gap, and only saves the config once the switch and the gateway are still reachable, so power-cycling the switch undoes a change that cut the host off.
- `unifi.py` configures a UniFi switch through the controller's API. It diffs the desired state against the port settings the controller holds for the switch and writes the port overrides that close the gap. A VLAN is matched to the controller's network with that VLAN ID.
- Ports that are not in a switch's port table are left alone, as are VLANs that are on the switch but not in the registry.
- Run a script by hand with `--dry-run` to print what it would change.

### DNS Configuration

DNS is split across two modules:

- **`modules/dns/`** — Centralised DNS/IP mappings for the entire fleet.
  - `authoritative.nix` exposes `config.custom.dns.authoritative.ipv4` (and `.ipv6`), a read-only nested attribute set mapping FQDNs to IP addresses (e.g. `me.jakehillion.neb.cx.boron = "172.20.0.1"`).
  - Derives `config.custom.dns.nebula.ipv4` for the current host from those mappings.
  - Populates `networking.hosts` so every host can resolve every other fleet host locally.
  - Contains an assertion that all Nebula IPs are unique.

- **`modules/services/authoritative_dns.nix`** — Authoritative DNS service using Knot DNS.
  - Runs on the hosts listed in `locations.services.authoritative_dns`. The first host is the primary, the rest are secondaries.
  - Generates the zone file from two sources:
    - **A records** — produced automatically from `config.custom.dns.authoritative.ipv4`.
    - **CNAMEs** — hardcoded in the module for services and aliases (e.g. `couchdb`, `immich`, `deluge.downloads`).
  - Primary pushes zone transfers to secondaries over Nebula.
  - DNSSEC signing is enabled with algorithm `ecdsap256sha256` and eternal KSK/ZSK lifetimes.
  - Knot listens only on the Nebula IP (`${config.custom.dns.nebula.ipv4}@53`).
  - The service depends on `nebula-online@ogygia.service`.

When adding a new host, update `modules/dns/authoritative.nix` with its Nebula IP so it is resolvable both locally and via the authoritative server.

## Common Tasks

### Adding a New Host

1. Create a directory under `/hosts/<fqdn>/`
2. Add a `default.nix` with the host configuration
3. Create a `system` file with the architecture (e.g., `x86_64-linux`)
4. If needed, add a `hardware-configuration.nix` file
5. If the host is on the home networks, add its record to `network/devices.toml` and enable `custom.networking.host` (see [Network Registry and Router Configuration](#network-registry-and-router-configuration))

**When scaffolding from an existing host, do NOT blindly copy its values.** Some settings are point-in-time or host-specific and must be set for the new host, not inherited. In particular:

- **`system.stateVersion`** must match the NixOS release the host is *first installed with* — i.e. the release the flake currently tracks (check the build output, e.g. `nixos-system-<host>-26.05...`), NOT whatever an older host happens to have pinned. Copying an old host's `stateVersion` onto a brand-new host is always wrong.

Treat any copied host as a starting point, and sanity-check each value against what this specific host actually needs.

### Adding a New Castaway

A castaway is a fleet member with no NixOS configuration, such as a Mac running the Ogygia app, that takes only its Nebula config from this repo. Castaways are exposed as the `ogygiaConfigurations` flake output, built by `lib/mkCastaway.nix` from the shared `modules/castaway` module plus the castaway's own directory.

1. Create `/castaways/<fqdn>/default.nix` setting `ogygia.nebula.pubKey` (the key the Ogygia app generated) and any extra `ogygia.nebula.groups`. Set `custom.syncthing.enable = true` for a Syncthing peer.
2. Add its Nebula IP to `modules/dns/authoritative.nix`.
3. Run `ogygia nebula rekey --host <fqdn>` and commit the cert.

Castaways evaluate only `modules/castaway` and what it imports, never the NixOS module tree, so anything shared with them (e.g. `modules/ogygia/fleet.nix`, `modules/syncthing/nebula.nix`) must depend on nothing NixOS provides.

### Secret Management

Secrets are managed with agenix. Place module-specific secrets (API keys, SSH keys) next to the module that uses them. Generic secrets (like Restic shared passwords) go in `/secrets/`.

Two secret mechanisms coexist — classic agenix and agenix-rekey — and they are registered and rekeyed differently. See the "Secret management" section of [README.md](README.md) before adding or moving a secret.

#### Agent-tier secrets

If `/run/agenix/claude/agent-identity` exists on the host you're on, you may read and modify agenix-rekey sources named `*.agent.age` with the devshell's `agent-secret` script:

- `agent-secret cat FILE` decrypts to stdout. `agent-secret write FILE` encrypts stdin to `FILE`, creating it if needed. Edit by catting to a file in your scratchpad, changing it, and writing it back.
- After adding, changing or removing an agent-tier secret, or enabling one on a new host, run `agent-secret rekey` and commit the result under `secrets/rekeyed/`. It writes the new outputs and `git rm`s committed outputs that no host tracks any more, which the `rekeyed-secrets` flake check would otherwise fail CI on. No human is needed for this.
- If it reports an orphan it didn't remove because the file isn't committed, delete that file yourself.
- Use `agent-secret`, never `agenix edit`, for any agenix-rekey source; `agenix edit` drops the agent recipient from `*.agent.age` files.
- Sources named plain `*.age` are master-only. You can't read them. If `agent-secret rekey` lists master-tier outputs as missing, tell the user they need to run `agenix rekey -a` rather than working around it.
- Material that's private but fine for agents to see goes in a new `*.agent.age` source; ask the user when unsure which tier a new secret belongs in.

## Coding Conventions

- **Avoid global `with lib;`**: Use fully qualified names (e.g., `lib.mkOption`, `lib.strings.concatStringsSep`). The main codebase (modules/, hosts/, lib/) strictly follows this — only pkgs/ uses `with lib;` in meta blocks.
- **Format before commit**: Always run `nix fmt` before committing

## Service Configuration and Management

### Service Orchestration with locations.autoServe

The repository uses a centralized service orchestration system through `modules/locations.nix` that automatically deploys services to designated hosts.

#### How locations.autoServe Works

1. **Service Registry**: `modules/locations.nix` maintains a mapping of services to their host locations using `config.ogygia.domain` for FQDNs:
   ```nix
   services = {
     gitea = "boron.cx.${config.ogygia.domain}";
     restic = "phoenix.st.${config.ogygia.domain}";
     # Services can also run on multiple hosts
     authoritative_dns = [
       "boron.cx.${config.ogygia.domain}"
       "cyclone.gw.${config.ogygia.domain}"
       "slider.pop.${config.ogygia.domain}"
     ];
   };
   ```

2. **Automatic Service Activation**: When `custom.locations.autoServe = true` is enabled on a host:
   - The system compares `config.networking.fqdn` against the service mappings
   - Services assigned to that host are automatically enabled
   - Enabled by default in `modules/defaults.nix`

3. **Service Discovery**: Other services can reference locations via:
   ```nix
   config.custom.locations.locations.services.servicename
   ```

#### Service Configuration Patterns

All service modules follow a consistent pattern in `/modules/services/`:

```nix
{ config, lib, ... }:
let
  cfg = config.custom.services.servicename;
in
{
  options.custom.services.servicename = {
    enable = lib.mkEnableOption "servicename";
    # service-specific options
  };
  
  config = lib.mkIf cfg.enable {
    # service configuration
  };
}
```

#### Web Service Architecture

The repository uses **two different architectures** for exposing services:

**World-Accessible Services** (gitea, matrix, blog, ntfy, etc.):
- `modules/www/global.nix` is a **monolithic module** that hardcodes ALL world-accessible virtual hosts in one place
- Service modules (e.g., `modules/services/gitea/`) configure ONLY the service itself — they do NOT configure their own web presence
- When `custom.www.global.enable = true` is set on a host, it creates Caddy virtual hosts that proxy to services by looking up their locations via `config.custom.locations.locations.services`
- Uses Cloudflare DNS for ACME certificates, exposed via `*.hillion.co.uk` domains

**Internal Services** (restic, downloads, privatebin, immich, etc.):
- `modules/www/nebula.nix` is a **framework** that service modules actively use
- Service modules set `custom.www.nebula.enable = true` and define their own `virtualHosts` entries
- When enabled, nebula.nix wraps virtual hosts with internal TLS and binds to the Nebula VPN IP only
- Accessible only via Nebula VPN, uses a custom ACME DNS provider (not an internal CA)

| Aspect | World-Accessible (global.nix) | Internal (nebula.nix) |
|--------|-------------------------------|-----------------------|
| Virtual hosts | Hardcoded in global.nix | Defined by each service module |
| Who enables | Set at host level | Service module sets it itself |
| TLS | Cloudflare + ACME | Custom DNS provider + ACME |
| Network | Public internet | Nebula VPN only |

#### Adding a New Service

**For an internal service** (most common):

1. **Create the service module** in `/modules/services/<name>/default.nix`:
   ```nix
   { config, lib, ... }:
   let
     cfg = config.custom.services.servicename;
   in
   {
     options.custom.services.servicename = {
       enable = lib.mkEnableOption "servicename";
     };

     config = lib.mkIf cfg.enable {
       # ... service configuration ...

       custom.www.nebula = {
         enable = true;
         virtualHosts."servicename.${config.ogygia.domain}".extraConfig = ''
           reverse_proxy http://localhost:<port>
         '';
       };
     };
   }
   ```

2. **Register in locations.nix** (so other services can discover it):
   ```nix
   services = {
     # ... existing services
     servicename = "hostname.${config.ogygia.domain}";
   };
   ```

3. **Add backup configuration** (if needed) with restic integration

**For a world-accessible service** (less common):

1. **Create the service module** in `/modules/services/<name>/default.nix` — configure the service but do NOT configure web presence
2. **Register in locations.nix** as above
3. **Add the virtual host to `modules/www/global.nix`** — add a new entry in `services.caddy.virtualHosts` that proxies to the service
4. **Add TLS certificate secrets** — place encrypted certs in `/secrets/` and reference them in the global.nix virtual host

#### Service Integration Points

- **Secrets**: Use agenix for secret management (`/secrets/` directory)
- **Reverse Proxy**: Caddy handles internal routing and SSL termination
- **Systemd**: Custom service definitions and timers
- **Firewall**: Services automatically configure required ports
- **Backup**: Many services integrate with restic backup system
- **User Management**: Consistent UID/GID allocation via `config.ids`
- **Impermanence**: Configure persistent storage paths for service data

#### Impermanence Configuration

For systems with ephemeral root filesystems, service data must be explicitly persisted. The repository uses two patterns:

**Pattern 1: Override the Service's Data Directory**

When the upstream NixOS module provides a configurable data directory option, override it in the service's module:

```nix
# In the service's module (e.g., modules/services/<name>.nix)
config = lib.mkIf cfg.enable {
  services.<service>.dataDir = lib.mkIf config.custom.impermanence.enable
    "${config.custom.impermanence.base}/services/<service>";

  # Use mkOverride 999 if the option has a low-priority default
  services.<service>.dataDir = lib.mkIf config.custom.impermanence.enable
    (lib.mkOverride 999 "${config.custom.impermanence.base}/services/<service>");
};
```

**Path conventions:**
- Most services: `${config.custom.impermanence.base}/services/<service>`
- System-level services (systemd units in `/var/lib`): `${config.custom.impermanence.base}/system/var/lib/<service>`

**Configuration options typically used:** `dataDir`, `stateDir`, `dataPath`, or service-specific options

**Pattern 2: Persist via extraDirs**

When the service does not support configuring its data directory, add the default path to `extraDirs`:

```nix
# In the service's module
config = lib.mkIf cfg.enable {
  custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable
    [ "/var/lib/<service>" ];
};
```

Both patterns are in active use across the codebase. Check existing service modules for precedent when adding a new service.

**DynamicUser Services**

Services using `DynamicUser = true` store data in `/var/lib/private/<service>`. Persist that path:

```nix
config = lib.mkIf cfg.enable {
  custom.impermanence.extraDirs = lib.mkIf config.custom.impermanence.enable
    [ "/var/lib/private/<service>" ];
};
```

`/var/lib/private` permissions are fixed to `0700` synchronously by the `fix-var-lib-private-permissions` activation script in `modules/impermanence.nix` before any service starts, so no per-service systemd ordering is needed.

Note: DynamicUser services using `CacheDirectory` instead of `StateDirectory` store data in `/var/cache` and typically do not need persistence.

**Cross-Cutting Services**

Add truly cross-cutting services (those that may be enabled from any module, e.g., PostgreSQL, Bluetooth) directly to `modules/impermanence.nix`. Most services should handle their own persistence within their module.

## Git Workflow

This repository uses **Jujutsu (jj)** and follows a **single-commit-per-change** workflow:

- Every pull request must have exactly 1 commit with a `change-id` header (added automatically by jj)
- Use `jj amend` instead of creating fix commits
- The Gitea Actions `commit-validation` workflow validates the single-commit requirement and change-id presence (see [Continuous Integration](#continuous-integration) for the separate build/test CI)

```bash
# Make changes and commit with jj
jj commit -m "feat: add new service"

# Need to fix something? Amend instead of new commit
jj amend
```

## Continuous Integration

CI is **not** a standalone workflow file — it is driven by **buildbot-nix**, the same service whose master+worker run on the fleet (currently `iceman.cx`, configured in `modules/services/buildbot-nix-master.nix` and `buildbot-nix-worker.nix`). The Gitea Actions `commit-validation` workflow (`.gitea/workflows/commit-validation.yaml`) only enforces the single-commit + `change-id` policy; it does **not** build or test anything.

### How buildbot-nix picks up this repo

- buildbot-nix watches the Gitea instance for repositories carrying the `buildbot-nix` topic (`cfg.topic` in the master module, default `"buildbot-nix"`).
- On push or PR, the master checks out the ref and runs `nix-eval-jobs --flake .#checks` to enumerate build jobs. The evaluated attribute is `checks` by default (`nix_attr_prefix` in buildbot-nix's `BuildTrigger`).
- For each system in `services.buildbot-nix.master.buildSystems` (`[ "x86_64-linux" "aarch64-linux" ]`), every derivation under `.#checks.<system>` becomes a build pipeline that the worker builds with `nix build`.

### What that means for this flake

`flake.nix` defines `checks` across three `eachSystem` blocks, so a CI run builds all of:

- **`formatting`** — a treefmt check (`(treefmtEval pkgs).config.build.check self`). This is the CI equivalent of `nix fmt`: treefmt runs `nixpkgs-fmt` (Nix), `gofumpt`, `black`, and `rustfmt` per `flake.nix`'s `treefmtEval`. An unformatted tree fails CI.
- **`nixos-<fqdn>`** — the toplevel of every host whose `system` matches the build system, with `configurationRevision` zeroed. This is effectively `nix build '.#nixosConfigurations."<fqdn>".config.system.build.toplevel'` for the whole fleet, so any host that stops evaluating fails CI.
- **`agent-policy`** and the **`./tests`** module tests (x86_64-linux only) — snapshot-verified NixOS module tests, regenerable via `nix run .#generate-snapshots`.

Because every host's toplevel is a check, a config change that breaks *any* host — not just the one you touched — fails CI. Targeted local `nix build` for the affected host(s) is the fast feedback loop; full CI is the comprehensive one.

### Relationship to ogygia.updated

`ogygia.updated` (see `modules/ogygia.nix`) prefetches `checks.<system>.nixos-<fqdn>` on each host before building — the same derivations buildbot-nix builds. So the CI check attrs and the per-host warm-cache attrs are the same store paths: a passing CI build means every host's toplevel substitutes wholesale from the cache on deploy.

## Important: Nix and Git Integration

When adding new files, you must run `git add <file>` before Nix commands will recognize them. Nix evaluates based on the git index, not the filesystem.

- Always use `git add <specific-file>` for new files
- Never run `git add .`
- Don't commit changes without being asked