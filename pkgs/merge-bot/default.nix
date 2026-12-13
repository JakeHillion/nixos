{ lib, rustPlatform, runCommand, python3, roboto, roboto-mono, makeWrapper, git, testers }:

let
  # Google Fonts' Latin subset keeps each file small enough to embed.
  latin = "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD";
  fonts = runCommand "merge-bot-fonts"
    {
      nativeBuildInputs = [ (python3.withPackages (p: [ p.fonttools p.brotli ])) ];
    } ''
    mkdir $out
    subset() {
      pyftsubset "$1" --unicodes=${latin} --layout-features='*' --flavor=woff2 --output-file="$out/$2"
    }
    subset ${roboto}/share/fonts/truetype/Roboto-Regular.ttf roboto-400.woff2
    subset ${roboto}/share/fonts/truetype/Roboto-Medium.ttf roboto-500.woff2
    subset ${roboto}/share/fonts/truetype/Roboto-Bold.ttf roboto-700.woff2
    subset '${roboto-mono}/share/fonts/truetype/RobotoMono[wght].ttf' roboto-mono.woff2
  '';
in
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

  env.MERGE_BOT_FONTS = fonts;

  nativeBuildInputs = [ makeWrapper ];
  nativeCheckInputs = [ git ];
  postFixup = ''
    wrapProgram "$out/bin/merge-bot" --prefix PATH : ${lib.makeBinPath [ git ]}
  '';

  passthru = {
    inherit fonts;
    tests.vm = import ./vm.nix { inherit testers; merge-bot = finalAttrs.finalPackage; };
  };

  meta = {
    description = "Speculative merge queue for Gitea";
    license = lib.licenses.mit;
    mainProgram = "merge-bot";
  };
})
