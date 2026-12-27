{ config, lib, pkgs, utils, ... }:

let
  cfg = config.custom.impermanence;

  # Wanted by (not required by) the mount so that restarting this unit never
  # propagates to the mount and unmounts a cache that is in use.
  resetCacheUnit = mountPoint: unit: {
    description = "Recreate ${cfg.cache.path} as an empty btrfs subvolume";
    wantedBy = [ "${utils.escapeSystemdPath mountPoint}.mount" ];
    before = [ "${utils.escapeSystemdPath mountPoint}.mount" ];
    requires = [ "${utils.escapeSystemdPath cfg.cache.device}.device" ];
    after = [ "${utils.escapeSystemdPath cfg.cache.device}.device" ];
    unitConfig.DefaultDependencies = false;
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
    };
  } // unit;

  # Unless mountPoint is already mounted, mounts the btrfs top level at $top and
  # replaces the cache subvolume with an empty one, running extra before $top is
  # unmounted. Never touches a subvolume that is in use at mountPoint.
  recreateCacheSubvolume = { mountPoint, extra ? "" }: ''
    while read -r _ mnt _; do
      if [ "$mnt" = ${mountPoint} ]; then
        echo "${mountPoint} is already mounted, leaving it alone"
        exit 0
      fi
    done < /proc/self/mounts

    top=$(mktemp -d -p /run reset-cache.XXXXXX)
    mount -t btrfs -o subvolid=5 ${cfg.cache.device} "$top"
    trap 'umount "$top" && rmdir "$top"' EXIT

    if [ -e "$top/${cfg.cache.subvolume}" ]; then
      btrfs subvolume delete --recursive "$top/${cfg.cache.subvolume}"
    fi
    btrfs subvolume create "$top/${cfg.cache.subvolume}"
    chmod 1777 "$top/${cfg.cache.subvolume}"
    ${extra}
  '';

  # "/a//b/" -> [ "a" "b" ]
  splitPath = path: builtins.filter (s: builtins.isString s && s != "") (builtins.split "/" path);
  concatPaths = paths:
    lib.strings.optionalString (lib.strings.hasPrefix "/" (builtins.head paths)) "/"
    + lib.strings.concatStringsSep "/" (lib.lists.concatMap splitPath paths);
  # "/a/b/c" -> [ "/a" "/a/b" ]
  parentsOf = path:
    let parts = splitPath path; in
    builtins.genList
      (i: concatPaths [ "/" (lib.strings.concatStringsSep "/" (lib.lists.take (i + 1) parts)) ])
      (builtins.length parts - 1);

  # If the cache cannot be prepared, carry on with it and the directories
  # persisted on it in RAM rather than failing local-fs.target and dropping to
  # emergency mode. nofail drops the ordering before the filesystem targets, so
  # add it back: boot still waits for the mounts.
  cacheNofail = [
    "nofail"
    "x-systemd.before=local-fs.target"
    "x-systemd.before=initrd-fs.target"
  ];

  systemStorage = "${cfg.base}/system";
  cacheStorage = "${cfg.cache.path}/system";

  # Persistent storage path -> directories bind mounted from it. Processed in
  # attribute name order, which fixes the order directories are created in.
  persistence = {
    ${systemStorage} = [
      "/etc/nixos"
      "/var/lib/systemd/timers" # persistent timer "stamp" files, e.g. "stamp-nix-gc.timer"
    ] ++
    cfg.extraDirs ++
    (lib.lists.optional config.services.postgresql.enable config.services.postgresql.dataDir) ++
    (lib.lists.optional config.hardware.bluetooth.enable "/var/lib/bluetooth") ++
    (lib.lists.optional (config.virtualisation.oci-containers.containers != { }) "/var/lib/containers") ++
    (lib.lists.optional config.services.caddy.enable "/var/lib/caddy") ++
    (lib.lists.optional config.services.unbound.enable "/var/lib/unbound") ++
    (lib.lists.optional config.services.ntfy-sh.enable "/var/lib/private/ntfy-sh");
  } // lib.attrsets.optionalAttrs cfg.cache.enable {
    ${cacheStorage} = cfg.cache.extraDirs ++
      (lib.lists.optional config.services.postgresqlBackup.enable config.services.postgresqlBackup.location);
  };

  directories = lib.lists.concatLists (lib.attrsets.mapAttrsToList
    (storage: dirs: builtins.map (dir: { inherit storage dir; }) dirs)
    persistence);

  # Parents come first. A missing persistent copy is created root:root 0755,
  # and its mount point is created and given the persistent copy's ownership
  # and mode. Storage paths and their parents are their own persistent copy.
  createDirectories =
    let
      storageDirs = lib.lists.unique (builtins.map (d: d.storage) directories);
      storageParents = lib.lists.unique (lib.lists.concatMap parentsOf storageDirs);
      parents = lib.lists.unique (lib.lists.concatMap
        (d: builtins.map (dir: { inherit (d) storage; inherit dir; }) (parentsOf d.dir))
        directories);
    in
    ''
      persistDirectory() {
        [ -d "$1$2" ] || install -d -m 0755 -o root -g root "$1$2" || return
        [ -d "$2" ] || mkdir "$2" || return
        chown --reference="$1$2" "$2" && chmod --reference="$1$2" "$2"
      }
    ''
    + lib.strings.concatMapStrings
      (d: "persistDirectory ${lib.strings.escapeShellArgs [ d.storage d.dir ]}\n")
      (builtins.map (dir: { storage = ""; inherit dir; }) (storageParents ++ storageDirs) ++ parents ++ directories);

  # Home directory files are home-manager symlinks into persistent storage.
  # Home directories are bindfs mounts, held by a user service while the
  # user's systemd instance runs and by home-manager activation while that runs.
  homePersistence = user: { config, pkgs, ... }:
    let
      storage = "${cfg.base}/users/${user}";
      files = cfg.userExtraFiles.${user} or [ ];
      findmnt = "${pkgs.util-linux}/bin/findmnt";

      dirs = builtins.map
        (dir: rec {
          source = lib.strings.escapeShellArg (concatPaths [ storage dir ]);
          target = lib.strings.escapeShellArg (concatPaths [ config.home.homeDirectory dir ]);
          # The unit keeps its name across generations: a switch stops a unit
          # that disappears, which would unmount the directory.
          unit = "bindMount-" + builtins.replaceStrings [ "." ] [ "" ]
            (lib.strings.sanitizeDerivationName (lib.strings.removePrefix "/" source));
          bindfs = "${pkgs.bindfs}/bin/bindfs -o no-allow-other,fsname=${source} ${source} ${target}";
        })
        (cfg.userExtraDirs.${user} or [ ]);

      bindMountService = d: {
        name = d.unit;
        value = {
          Unit = {
            Description = "Bind mount ${d.source} at ${d.target}";
            # Restarting would unmount the directory under running programs.
            X-RestartIfChanged = false;
            DefaultDependencies = false;
            Before = [
              "bluetooth.target"
              "basic.target"
              "default.target"
              "paths.target"
              "sockets.target"
              "timers.target"
            ];
          };
          Install.WantedBy = [ "paths.target" ];
          Service = {
            Type = "forking";
            ExecStart = pkgs.writeShellScript d.unit ''
              set -eu
              ${findmnt} -rno TARGET | while read -r mnt; do
                case $mnt in
                  ${d.target} | ${d.target}/*)
                    echo "$mnt is already mounted" >&2
                    exit 1
                    ;;
                esac
              done
              mkdir -p ${d.target}
              exec ${d.bindfs}
            '';
            ExecStop = pkgs.writeShellScript "unmount-${d.unit}" ''
              if ${findmnt} -rn --mountpoint ${d.target} >/dev/null; then
                for attempt in 1 2 3 4 5; do
                  fusermount3 -u ${d.target} && exit 0
                  sleep 5
                done
                fusermount3 -u ${d.target} || fusermount3 -uz ${d.target}
              fi
            '';
            Environment = "PATH=${lib.strings.makeBinPath [ pkgs.coreutils ]}:/run/wrappers/bin";
          };
        };
      };

      # Directories already held by the user service are left alone. Anything
      # mounted here is unmounted again before the user services are reloaded,
      # or when activation fails.
      mountDirs = ''
        PATH=$PATH:/run/wrappers/bin
        persistentHomeMounts=()
        unmountPersistentHomeDirs() {
          for mnt in ''${persistentHomeMounts[@]+"''${persistentHomeMounts[@]}"}; do
            fusermount3 -u "$mnt" || { sleep 1; fusermount3 -u "$mnt"; } || { sleep 1; fusermount3 -u "$mnt"; } || fusermount3 -uz "$mnt"
          done
          persistentHomeMounts=()
        }
        trap unmountPersistentHomeDirs ERR
        mountedBelow() {
          ${findmnt} -rno TARGET | { while read -r mnt; do case $mnt in "$1"/*) exit 0 ;; esac; done; exit 1; }
        }
      '' + lib.strings.concatMapStrings
        (d: ''
          mkdir -p ${d.source} ${d.target}
          if ${findmnt} -rn --mountpoint ${d.target} >/dev/null; then
            :
          elif mountedBelow ${d.target}; then
            echo "Not mounting ${d.source} at ${d.target}, something is mounted below it" >&2
          else
            ${d.bindfs}
            persistentHomeMounts+=(${d.target})
          fi
        '')
        dirs;
    in
    {
      home = {
        file = builtins.listToAttrs (builtins.map
          (file: { name = file; value.source = config.lib.file.mkOutOfStoreSymlink (concatPaths [ storage file ]); })
          files);

        activation = lib.mkMerge [
          (lib.mkIf (dirs != [ ]) {
            mountPersistentHomeDirs = config.lib.dag.entryBefore [ "writeBoundary" ] mountDirs;
            unmountPersistentHomeDirs = config.lib.dag.entryBetween [ "reloadSystemd" ] [ "writeBoundary" ] "unmountPersistentHomeDirs\n";
          })
          (lib.mkIf (files != [ ]) {
            createPersistentHomeFileDirs = config.lib.dag.entryBefore [ "writeBoundary" ]
              "mkdir -p ${lib.strings.escapeShellArgs (lib.lists.unique (builtins.map (file: concatPaths [ storage (dirOf file) ]) files))}\n";
          })
        ];

        sessionVariables = lib.attrsets.optionalAttrs config.programs.zoxide.enable { _ZO_DATA_DIR = "${storage}/.local/share/zoxide"; };
      };

      systemd.user.services = builtins.listToAttrs (builtins.map bindMountService dirs);

      programs = {
        zsh.history.path = lib.mkOverride 999 "${storage}/.zsh_history";
      };
    };
in
{
  options.custom.impermanence = {
    enable = lib.mkEnableOption "impermanence";

    base = lib.mkOption {
      type = lib.types.str;
      default = "/data";
    };
    cache = {
      enable = lib.mkEnableOption "impermanence.cache";
      path = lib.mkOption {
        type = lib.types.str;
        default = "/cache";
      };
      device = lib.mkOption {
        type = lib.types.strMatching "/dev/.+";
        example = "/dev/mapper/disk0-crypt";
        description = "Block device of the btrfs filesystem holding the cache subvolume. Must be btrfs.";
      };
      subvolume = lib.mkOption {
        type = lib.types.str;
        default = "cache";
        description = "Name of the subvolume directly under the btrfs top level (subvolid=5), recreated empty on every boot and mounted at path.";
      };
      extraDirs = lib.mkOption {
        type = with lib.types; listOf str;
        default = [ ];
        description = "Directories to persist on the cache mount (wiped on boot, on real storage in the meantime).";
      };
    };

    extraDirs = lib.mkOption {
      type = with lib.types; listOf str;
      default = [ ];
    };

    users = lib.mkOption {
      type = with lib.types; listOf str;
      default = [ "root" config.custom.user ];
    };

    userExtraFiles = lib.mkOption {
      type = with lib.types; attrsOf (listOf str);
      default = { };
    };
    userExtraDirs = lib.mkOption {
      type = with lib.types; attrsOf (listOf str);
      default = { };
    };
  };

  config = lib.mkIf cfg.enable {
    assertions =
      let
        mountPoints = builtins.map (d: d.dir) directories;
        duplicates = lib.lists.unique (builtins.filter
          (dir: builtins.length (builtins.filter (d: d == dir) mountPoints) > 1)
          mountPoints);
      in
      [{
        assertion = duplicates == [ ];
        message = "custom.impermanence: directories persisted more than once: ${lib.strings.concatStringsSep ", " duplicates}";
      }];

    warnings =
      let
        usersWithoutUid = builtins.attrNames (lib.attrsets.filterAttrs (_: u: u.uid == null) config.users.users);
        groupsWithoutGid = builtins.attrNames (lib.attrsets.filterAttrs (_: g: g.gid == null) config.users.groups);
        varLibNixosPersistent = builtins.any
          (fs: builtins.elem fs.mountPoint [ "/var" "/var/lib" "/var/lib/nixos" ])
          (builtins.attrValues config.fileSystems);
      in
      lib.lists.optional (!varLibNixosPersistent && (usersWithoutUid != [ ] || groupsWithoutGid != [ ])) ''
        custom.impermanence: /var/lib/nixos is not persisted, so users and groups
        without a fixed uid/gid are renumbered on every boot.
        ${lib.strings.optionalString (usersWithoutUid != [ ]) "Users missing a uid: ${lib.strings.concatStringsSep ", " usersWithoutUid}"}
        ${lib.strings.optionalString (groupsWithoutGid != [ ]) "Groups missing a gid: ${lib.strings.concatStringsSep ", " groupsWithoutGid}"}
      '';

    fileSystems = lib.mkMerge [
      {
        ${cfg.base}.neededForBoot = true;
      }
      (lib.mkIf cfg.cache.enable {
        ${cfg.cache.path} = {
          device = cfg.cache.device;
          fsType = "btrfs";
          options = [ "subvol=${cfg.cache.subvolume}" ] ++ cacheNofail;
          neededForBoot = true;
        };
      })
      (builtins.listToAttrs (builtins.map
        ({ storage, dir }: {
          name = concatPaths [ "/" dir ];
          value = {
            device = concatPaths [ storage dir ];
            fsType = "none";
            noCheck = true;
            options = [ "bind" "X-fstrim.notrim" "x-gvfs-hide" ]
              ++ lib.lists.optionals (storage == cacheStorage) cacheNofail;
            depends = [ storage ];
          };
        })
        directories))
    ];

    # The cache is a disk-backed /tmp. Whenever it is about to be mounted and
    # isn't already, its subvolume is recreated empty: in the initrd on every
    # boot, and in the running system when the cache is enabled live.
    boot.initrd.systemd.services.reset-cache = lib.mkIf cfg.cache.enable (resetCacheUnit "/sysroot${cfg.cache.path}" {
      script = recreateCacheSubvolume { mountPoint = "/sysroot${cfg.cache.path}"; };
    });
    systemd.services.reset-cache = lib.mkIf cfg.cache.enable (resetCacheUnit cfg.cache.path {
      # Only ever started by cache.mount; never re-run by a switch.
      restartIfChanged = false;
      path = [ pkgs.btrfs-progs pkgs.util-linux ];
      script = recreateCacheSubvolume {
        mountPoint = cfg.cache.path;
        # Activation has already created the persisted directories at the
        # unmounted mount point. Recreate them on the new subvolume so their
        # bind mounts find their sources.
        extra = ''
          if [ -d ${cfg.cache.path} ]; then
            (cd ${cfg.cache.path} && find . -mindepth 1 -type d) | while read -r dir; do
              mkdir "$top/${cfg.cache.subvolume}/$dir"
              chown --reference="${cfg.cache.path}/$dir" "$top/${cfg.cache.subvolume}/$dir"
              chmod --reference="${cfg.cache.path}/$dir" "$top/${cfg.cache.subvolume}/$dir"
            done
          fi
        '';
      };
    });

    services = {
      openssh.hostKeys = [
        { path = "${cfg.base}/system/etc/ssh/ssh_host_ed25519_key"; type = "ed25519"; }
        { path = "${cfg.base}/system/etc/ssh/ssh_host_rsa_key"; type = "rsa"; bits = 4096; }
      ];
    };

    # Home directories are bindfs mounts, which need the fusermount3 wrapper.
    programs.fuse.enable = lib.mkIf (builtins.any (user: cfg.userExtraDirs.${user} or [ ] != [ ]) cfg.users) true;

    home-manager.users = lib.attrsets.genAttrs cfg.users homePersistence;

    systemd = {
      tmpfiles.rules = lib.lists.flatten (builtins.map
        (user:
          let details = config.users.users.${user}; in [
            "d ${cfg.base}/users/${user} 0700 ${user} ${details.group} - -"
            "L ${details.home}/local - ${user} ${details.group} - ${cfg.base}/users/${user}"
          ])
        cfg.users);
    };

    system.activationScripts =
      let
        usesPrivateDir = subdir:
          builtins.any (d: lib.strings.hasPrefix "/var/${subdir}/private/" d.dir) directories;
      in
      {
        createPersistentStorageDirs = {
          deps = [ "users" "groups" ];
          text = createDirectories;
        };
      } // lib.attrsets.optionalAttrs (usesPrivateDir "lib") {
        fix-var-lib-private-permissions = {
          text = "${lib.getExe' pkgs.coreutils "chmod"} 0700 /var/lib/private";
          deps = [ "createPersistentStorageDirs" ];
        };
      } // lib.attrsets.optionalAttrs (usesPrivateDir "cache") {
        fix-var-cache-private-permissions = {
          text = "${lib.getExe' pkgs.coreutils "chmod"} 0700 /var/cache/private";
          deps = [ "createPersistentStorageDirs" ];
        };
      };
  };
}
