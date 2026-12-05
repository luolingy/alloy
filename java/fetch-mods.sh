#!/usr/bin/env bash
# 拉取兼容性测试用的真实 mod（26.2 / Forge）。
#
#   ./java/fetch-mods.sh              # 下到 java/mods-real
#   ./java/fetch-mods.sh <目标目录>    # 下到指定目录
#
# jar 不进 git（体积大且是第三方产物），换机器或清过目录后跑这个即可复原。
# 需要 curl + python（用来解析 Modrinth 的 JSON）。
set -euo pipefail

OUT="${1:-$(cd "$(dirname "$0")" && pwd)/mods-real}"
mkdir -p "$OUT"

# 功能类 + 玩法类，共 12 个。玩法类含前置（glitchcore / terrablender）。
MODS=(
  xaeros-minimap
  journeymap
  mouse-tweaks
  spark
  no-chat-reports
  chunky
  biomes-o-plenty
  glitchcore
  terrablender
  carry-on
  serene-seasons
  tough-as-nails
)

fail=0
for slug in "${MODS[@]}"; do
  meta=$(curl -s -m 40 -G "https://api.modrinth.com/v2/project/$slug/version" \
    --data-urlencode 'game_versions=["26.2"]' \
    --data-urlencode 'loaders=["forge"]' \
    | python -c "
import json,sys
d=json.load(sys.stdin)
if not d:
    raise SystemExit(1)
f=d[0]['files'][0]
print(f['url'] + ' ' + f['filename'])
" 2>/dev/null) || { echo "MISS  $slug（26.2/forge 没有可用版本）"; fail=$((fail+1)); continue; }

  url="${meta%% *}"
  fn="${meta#* }"
  if [ -f "$OUT/$fn" ]; then
    echo "SKIP  $slug（$fn 已存在）"
    continue
  fi
  curl -sL -m 600 -o "$OUT/$fn" "$url" \
    && echo "OK    $slug -> $fn ($(stat -c%s "$OUT/$fn") bytes)" \
    || { echo "FAIL  $slug"; fail=$((fail+1)); }
done

echo "---"
echo "目录：$OUT"
ls -1sh "$OUT" | tail -n +2
[ "$fail" -eq 0 ] || { echo "有 $fail 个没下来" >&2; exit 1; }
