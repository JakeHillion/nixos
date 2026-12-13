{ lib, rustPlatform, makeWrapper, git, testers }:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "merge-bot";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ../../.;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../rust-toolchain.toml
      (lib.fileset.fileFilter (f: f.hasExt "rs" || f.hasExt "toml") ../../crates)
    ];
  };

  cargoLock.lockFile = ../../Cargo.lock;
  buildAndTestSubdir = "crates/merge-bot";

  nativeBuildInputs = [ makeWrapper ];
  nativeCheckInputs = [ git ];
  postFixup = ''
    wrapProgram "$out/bin/merge-bot" --prefix PATH : ${lib.makeBinPath [ git ]}
  '';

  passthru.tests.vm = import ./vm.nix { inherit testers; merge-bot = finalAttrs.finalPackage; };

  meta = {
    description = "Speculative merge queue for Gitea";
    license = lib.licenses.mit;
    mainProgram = "merge-bot";
  };
})
