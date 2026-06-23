#!/usr/bin/env bash
# Sweep sparrow over several RNG seeds on the lap_order instance and record
# achieved width/density per seed. Each run gets the full machine (sequential).
#
# Usage: tools/run_seeds.sh [TIME_LIMIT_SEC] [SEED ...]
# Defaults: TIME_LIMIT_SEC=1200, seeds "0 1 2 3".
# Requires: ./target/release/sparrow built (any feature set; only_final_svg recommended).
set -euo pipefail
cd "$(dirname "$0")/.."
source "$HOME/.cargo/env" 2>/dev/null || true

T="${1:-1200}"; shift || true
SEEDS="${*:-0 1 2 3}"
RESULTS="output/seed_sweep_t${T}.tsv"
printf "seed\tt\twidth\tdensity\trun_time_sec\n" > "$RESULTS"

for s in $SEEDS; do
  echo "=== seed $s (t=$T) starting $(date +%H:%M:%S) ==="
  ./target/release/sparrow -i data/input/lap_order.json -t "$T" -s "$s" \
      > "output/run_seed${s}_t${T}.log" 2>&1
  cp output/final_lap_order.json "output/seed${s}_t${T}_final.json"
  cp output/final_lap_order.svg  "output/seed${s}_t${T}_final.svg"
  python3 - "$s" "$T" "$RESULTS" <<'PY'
import json, sys
s, T, res = sys.argv[1], sys.argv[2], sys.argv[3]
sol = json.load(open("output/final_lap_order.json"))["solution"]
with open(res, "a") as f:
    f.write(f"{s}\t{T}\t{sol['strip_width']:.3f}\t{sol['density']:.5f}\t{sol['run_time_sec']}\n")
print(f"seed {s}: width={sol['strip_width']:.3f}  density={sol['density']:.5f}  run_time={sol['run_time_sec']}s")
PY
done

echo "=== SWEEP DONE $(date +%H:%M:%S) ==="
cat "$RESULTS"
