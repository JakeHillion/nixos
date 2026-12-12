{ stdenv, unstable }:

stdenv.mkDerivation {
  pname = "pi-cgroup";
  version = "1.0.0";

  src = ./.;

  postPatch = ''
    substituteInPlace index.ts --replace-fail '@launch@' "$out/bin/launch"
  '';

  buildPhase = ''
    runHook preBuild
    $CC -O2 -Wall -Werror -o launch launch.c
    runHook postBuild
  '';

  nativeCheckInputs = [ unstable.nodejs_24 ];
  doCheck = true;
  checkPhase = ''
    runHook preCheck
    node --test *.test.ts
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 -t $out/bin launch
    install -Dm644 -t $out index.ts
    runHook postInstall
  '';
}
