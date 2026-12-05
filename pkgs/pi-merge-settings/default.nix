{ writeShellApplication, jq }:

writeShellApplication {
  name = "pi-merge-settings";
  runtimeInputs = [ jq ];
  text = builtins.readFile ./merge-settings.sh;
}
