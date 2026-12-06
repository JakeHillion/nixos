{ lib, stdenvNoCC, unstable, agent-policy }:

let
  pi = unstable.pi-coding-agent;
  piModules = "${pi}/lib/node_modules/pi-monorepo";
in
stdenvNoCC.mkDerivation {
  pname = "pi-permissions";
  version = "1.0.0";

  src = ./.;

  postPatch = ''
    substituteInPlace index.ts \
      --replace-fail '@agentPolicy@' '${lib.getExe agent-policy}' \
      --replace-fail '@jj@' '${lib.getExe unstable.jujutsu}' \
      --replace-fail '@pi@' '${lib.getExe pi}' \
      --replace-fail '@out@' "$out"
    substituteInPlace provenance.ts \
      --replace-fail '@jj@' '${lib.getExe unstable.jujutsu}' \
      --replace-fail '@piPathUtils@' '${piModules}/dist/core/tools/path-utils.js'
  '';

  dontBuild = true;

  nativeCheckInputs = [ unstable.nodejs_24 unstable.jujutsu ];
  doCheck = true;
  checkPhase = ''
    runHook preCheck
    export HOME=$TMPDIR
    mkdir -p node_modules/@earendil-works
    ln -s ${piModules} node_modules/@earendil-works/pi-coding-agent
    ln -s ${piModules}/node_modules/typebox node_modules/typebox
    node --test *.test.ts
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm644 -t $out index.ts approver.ts provenance.ts policy.md
    runHook postInstall
  '';
}
