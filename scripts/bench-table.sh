#!/usr/bin/env bash
# Print the speed table used in the README.
#
# Runs `--bench` several times per model and reports the median of each
# figure, so one unlucky run does not decide the number.
#
# Usage:  bash scripts/bench-table.sh [runs] [cells]
#         bash scripts/bench-table.sh 7 200x60
#
# Needs a release build (cargo build --release) and the test models
# (bash scripts/fetch-models.sh).
set -euo pipefail

RUNS="${1:-7}"
CELLS="${2:-200x60}"
MODELS="BoxTextured Avocado Duck DamagedHelmet DragonAttenuation"

cd "$(dirname "$0")/.."
BIN=target/release/terminal-3d-viewer
[ -x "$BIN" ] || BIN="$BIN.exe"

# The middle value of the numbers given on standard input.
median() {
  sort -n | awk '{ v[NR] = $1 } END { print v[int((NR + 1) / 2)] }'
}

echo "$RUNS runs per model, 300 frames per pass, $CELLS cells; median of the runs."
echo
echo "| Model | Triangles | Drawn per frame | Draw only | Draw + encode changed cells | Draw + encode every cell |"
echo "|---|---:|---:|---:|---:|---:|"
for name in $MODELS; do
  draw=""; changed=""; every=""
  for _ in $(seq "$RUNS"); do
    out="$("$BIN" "models/$name.glb" --bench --frames 300 --cells "$CELLS")"
    triangles="$(echo "$out" | awk '/^triangles:/ { print $2 }')"
    drawn="$(echo "$out" | awk '/^triangles:/ { print $6 }')"
    draw="$draw$(echo "$out" | awk '/^draw only:/ { print $3 }')"$'\n'
    changed="$changed$(echo "$out" | awk '/^draw \+ encode changed cells:/ { print $6 }')"$'\n'
    every="$every$(echo "$out" | awk '/^draw \+ encode every cell:/ { print $6 }')"$'\n'
  done
  printf "| %s | %s | %s | %.0f fps | %.0f fps | %.0f fps |\n" "$name" "$triangles" "$drawn" \
    "$(printf "%s" "$draw" | median)" "$(printf "%s" "$changed" | median)" "$(printf "%s" "$every" | median)"
done
