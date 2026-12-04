#!/usr/bin/env bash
# Alloy 一键构建：Rust 引擎 + Java 兼容层。
#
#   ./build.sh          构建并跑全部测试
#   ./build.sh --release 用 release 配置构建（跑服务器请用这个，debug 慢 20 倍）
#   ./build.sh --quick   只编译不测试
#
# 环境变量：
#   JAVA_HOME  指定 JDK（默认找 E:\JavaRunTime\jdk11，再退回 PATH 里的 javac）
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
MODE="${1:-}"
CARGO_ARGS=()
TEST=1
case "$MODE" in
  --release) CARGO_ARGS=(--release) ;;
  --quick)   TEST=0 ;;
  "")        ;;
  *) echo "未知参数：$MODE（可用 --release / --quick）" >&2; exit 1 ;;
esac

# cargo 装在非标准位置，PATH 里可能没有
if ! command -v cargo >/dev/null 2>&1 && [ -x /f/cache/cargo/bin/cargo ]; then
  export PATH="/f/cache/cargo/bin:$PATH"
fi

echo "==== 1/4 生成表一致性 ===="
# 方块表 / 物品表都是从官方 jar 导出的数据派生的，手工改过就会漂移。
# 这里只校验不重写：真漂移了要重跑 tools/mcdata 下的导出 + 生成脚本。
if command -v node >/dev/null 2>&1; then
  node "$ROOT/tools/mcdata/gen-blocks.mjs" --check
  node "$ROOT/tools/mcdata/gen-items.mjs" --check
  # 包表也能校验，但要官方 server jar。设了 ALLOY_SERVER_JAR 才跑。
  if [ -n "${ALLOY_SERVER_JAR:-}" ]; then
    node "$ROOT/tools/protocol-probe/gen-packets-rs.mjs" "$ALLOY_SERVER_JAR" --check
  else
    echo "跳过包表校验（未设置 ALLOY_SERVER_JAR）"
  fi
else
  echo "跳过（没找到 node）"
fi

echo
echo "==== 2/4 Rust 引擎 ===="
cd "$ROOT/engine"
if [ ${#CARGO_ARGS[@]} -gt 0 ]; then
  cargo build "${CARGO_ARGS[@]}"
else
  cargo build
fi
if [ "$TEST" = 1 ]; then
  cargo test "${CARGO_ARGS[@]}"
fi

echo
echo "==== 3/4 JNI 动态库 ===="
# Java 侧通过 -Djava.library.path 找这个库；必须和 compat-core 一起构建才有意义
cargo build --release -p alloy-jni

echo
echo "==== 4/4 Java 兼容层 ===="
bash "$ROOT/java/build.sh"

echo
echo "==== 全部完成 ===="
