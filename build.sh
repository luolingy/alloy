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

echo "==== 1/3 Rust 引擎 ===="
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
echo "==== 2/3 JNI 动态库 ===="
# Java 侧通过 -Djava.library.path 找这个库；必须和 compat-core 一起构建才有意义
cargo build --release -p alloy-jni

echo
echo "==== 3/3 Java 兼容层 ===="
bash "$ROOT/java/build.sh"

echo
echo "==== 全部完成 ===="
