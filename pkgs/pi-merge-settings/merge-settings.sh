# Usage: pi-merge-settings DECLARED TARGET
declared=$1
target=$2

current='{}'
if [ -e "$target" ]; then
  current=$(<"$target")
fi

jq -r --slurpfile declared "$declared" '
  def leaves: if type == "object" and length > 0
    then to_entries[] | [.key] + (.value | leaves)
    else [] end;

  . as $cur | $declared[0] as $decl
  | $decl | keys[] as $k
  | select($cur | has($k))
  | $cur[$k] | [leaves][] as $p
  | select([$decl[$k] | getpath($p)?] != [$cur[$k] | getpath($p)])
  | "pi settings: replaced \([$k] + $p | join(".")), which NixOS declares"
' <<<"$current"

jq --slurpfile declared "$declared" '. + $declared[0]' <<<"$current" >"$target.tmp"
mv "$target.tmp" "$target"
