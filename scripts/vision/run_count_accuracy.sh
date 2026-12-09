#!/usr/bin/env bash
# D1 on all 2000 frames: N parallel single-thread workers, then merge into docs/results.
# usage: bash run_count_accuracy.sh [model=small] [threshold=0.3] [workers=4]
set -e
cd "$(dirname "$0")"
MODEL=${1:-small}; THR=${2:-0.3}; N=${3:-4}
mkdir -p .cache/parts
rm -f .cache/parts/_part*.csv
for k in $(seq 0 $((N-1))); do
  uv run python count_accuracy.py --data .cache/mall/mall_dataset --out .cache/parts --model "$MODEL" \
    --threshold "$THR" --nshards "$N" --shard "$k" --threads 1 > ".cache/parts/log$k.txt" 2>&1 &
done
wait
uv run python count_accuracy.py --data .cache/mall/mall_dataset --out ../../docs/results --model "$MODEL" \
  --threshold "$THR" --parts .cache/parts
