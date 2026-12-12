{ stdenvNoCC, unstable, which }:

let
  piModules = "${unstable.pi-coding-agent}/lib/node_modules/pi-monorepo";
in
stdenvNoCC.mkDerivation {
  pname = "pi-bash";
  version = "1.0.0";

  src = ./.;

  postPatch = ''
    substituteInPlace index.ts \
      --replace-fail '@piBashTool@' '${piModules}/dist/core/tools/bash.js' \
      --replace-fail '@piPaths@' '${piModules}/dist/utils/paths.js'
  '';

  dontBuild = true;

  nativeCheckInputs = [ unstable.nodejs_24 which ];
  doCheck = true;
  checkPhase = ''
    runHook preCheck
    export HOME=$TMPDIR
    mkdir -p node_modules/@earendil-works
    ln -s ${piModules} node_modules/@earendil-works/pi-coding-agent
    node --test *.test.ts
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm644 -t $out index.ts
    runHook postInstall
  '';
}
