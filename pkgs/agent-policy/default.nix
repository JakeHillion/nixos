{ stdenvNoCC, python3 }:

stdenvNoCC.mkDerivation {
  pname = "agent-policy";
  version = "1.0.0";

  src = ./.;

  buildInputs = [ python3 ];
  nativeCheckInputs = [ python3 ];

  doCheck = true;
  checkPhase = ''
    runHook preCheck
    python3 -m unittest
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 agent_policy.py $out/bin/agent-policy
    runHook postInstall
  '';

  meta.mainProgram = "agent-policy";
}
