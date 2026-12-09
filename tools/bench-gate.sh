#!/usr/bin/env bash
# Performance gate (PRD "Test layers", NFR-05/NFR-06): fails when any
# criterion benchmark's mean time rose by more than the threshold against the
# baseline it was last compared with (`cargo bench -- --baseline base`).
#
# usage: tools/bench-gate.sh [threshold] [criterion dir]
#   threshold     relative change that fails, default 0.10 (10%)
#   criterion dir default target/criterion
set -euo pipefail

threshold="${1:-0.10}"
dir="${2:-target/criterion}"

mapfile -t files < <(find "$dir" -path '*/change/estimates.json' | sort)
if [ "${#files[@]}" -eq 0 ]; then
  echo "No benchmark comparisons in $dir. Run the benches with --baseline first." >&2
  exit 1
fi

failed=0
printf '%-64s %9s\n' "benchmark" "change"
for file in "${files[@]}"; do
  change="$(perl -MJSON::PP -0777 -ne 'print decode_json($_)->{mean}{point_estimate}' "$file")"
  name="${file#"$dir"/}"
  name="${name%/change/estimates.json}"
  verdict="$(awk -v c="$change" -v t="$threshold" 'BEGIN { print (c > t) ? "FAIL" : "ok" }')"
  printf '%-64s %+8.1f%% %s\n' "$name" "$(awk -v c="$change" 'BEGIN { print c * 100 }')" "$verdict"
  if [ "$verdict" = "FAIL" ]; then
    failed=1
  fi
done

if [ "$failed" -ne 0 ]; then
  echo "A benchmark regressed by more than $(awk -v t="$threshold" 'BEGIN { print t * 100 }')%." >&2
  exit 1
fi
