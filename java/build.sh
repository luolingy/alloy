#!/usr/bin/env bash
# Java 兼容层构建脚本（纯 javac，无 Gradle / Maven）。
#
# 流程：
#   1. 校验方块表是否与 Rust 侧同源（漂移就失败）
#   2. 编译 compat-core（引擎侧 API + 兼容层）
#   3. 从 compat-core **反推**出模组编译期桩 jar（net/minecraft/**）
#   4. 用桩 jar 编译三个示例模组并打包
#   5. 编译测试宿主并运行
#
# 第 3 步是关键：桩不是手写的，而是从实现反推的 ——
# 桩和实现不可能漂移，这正是 TASK.md §3 想要的性质。
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
BUILD="$HERE/build"

# Git Bash / MSYS 下 javac 是原生 Windows 程序，必须喂 Windows 路径
winpath() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$1"
  else
    printf '%s' "$1"
  fi
}
# 把 `find` 输出的 MSYS 路径逐行转成 Windows 路径
winlist() {
  while IFS= read -r p; do
    winpath "$p"
    printf '\n'
  done
}

# ---- JDK ----
if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/javac" ]; then
  JDK="$JAVA_HOME"
elif [ -x "/e/JavaRunTime/jdk11/bin/javac" ]; then
  JDK="/e/JavaRunTime/jdk11"
elif command -v javac >/dev/null 2>&1; then
  JDK="$(dirname "$(dirname "$(command -v javac)")")"
else
  echo "找不到 javac，请设置 JAVA_HOME" >&2
  exit 1
fi
JAVAC="$JDK/bin/javac"
JAR="$JDK/bin/jar"
JAVA="$JDK/bin/java"

WB="$BUILD"
echo "== Alloy Java 兼容层 =="
echo "JDK: $JDK"
"$JAVAC" -version

# ---- 1. 方块表一致性 ----
if command -v node >/dev/null 2>&1; then
  echo
  echo "-- 校验方块表同源 --"
  node "$(winpath "$ROOT/tools/mcdata/gen-blocks.mjs")" --check
else
  echo "（跳过方块表校验：没有 node）"
fi

# 某些环境装了「安全删除」类驱动，会拒绝 rm -rf（返回非 0 但不阻塞）。
# 这里不让清理失败拖垮整个构建：清不掉就复用目录，javac 会覆盖同名类。
rm -rf "$BUILD" 2>/dev/null || true
mkdir -p "$BUILD/classes/compat-core" "$BUILD/classes/testbed" "$BUILD/mods"

# ---- 2. compat-core ----
echo
echo "-- 编译 compat-core --"
find "$HERE/compat-core/src/main/java" -name '*.java' | winlist > "$BUILD/compat-sources.txt"
"$JAVAC" --release 11 -encoding UTF-8 -Xlint:-options \
  -d "$(winpath "$BUILD/classes/compat-core")" @"$(winpath "$BUILD/compat-sources.txt")"
echo "  $(wc -l < "$BUILD/compat-sources.txt") 个源文件"

# ---- 3. 反推桩 jar ----
echo
echo "-- 生成模组编译期桩 --"
"$JAVA" -Dfile.encoding=UTF-8 -cp "$(winpath "$BUILD/classes/compat-core")" dev.alloy.compat.cli.MakeStubJar \
  "$(winpath "$BUILD/classes/compat-core")" "$(winpath "$BUILD/alloy-stubs.jar")"

# ---- 4. 模组 ----
echo
echo "-- 编译示例模组 --"
for mod in demo_fabric forge_demo neoforge_demo; do
  src="$HERE/testbed/mods/$mod/src"
  out="$BUILD/classes/$mod"
  mkdir -p "$out"
  find "$src" -name '*.java' | winlist > "$BUILD/$mod-sources.txt"
  "$JAVAC" --release 11 -encoding UTF-8 -Xlint:-options \
    -cp "$(winpath "$BUILD/alloy-stubs.jar")" \
    -d "$(winpath "$out")" @"$(winpath "$BUILD/$mod-sources.txt")"
  res="$HERE/testbed/mods/$mod/resources"
  if [ -d "$res" ]; then
    "$JAR" --create --file "$(winpath "$BUILD/mods/$mod.jar")" \
      -C "$(winpath "$out")" . -C "$(winpath "$res")" .
  else
    "$JAR" --create --file "$(winpath "$BUILD/mods/$mod.jar")" -C "$(winpath "$out")" .
  fi
  echo "  $mod.jar"
done

# ---- 5. 测试宿主 ----
echo
echo "-- 编译测试宿主 --"
find "$HERE/testbed/src" -name '*.java' | winlist > "$BUILD/testbed-sources.txt"
"$JAVAC" --release 11 -encoding UTF-8 -Xlint:-options \
  -cp "$(winpath "$BUILD/classes/compat-core")" \
  -d "$(winpath "$BUILD/classes/testbed")" @"$(winpath "$BUILD/testbed-sources.txt")"

echo
echo "-- 运行测试宿主 --"
LIBPATH="$(winpath "$ROOT/engine/target/release")"
CP="$(winpath "$BUILD/classes/compat-core");$(winpath "$BUILD/classes/testbed")"
"$JAVA" -Dfile.encoding=UTF-8 -cp "$CP" -Djava.library.path="$LIBPATH" \
  dev.alloy.testbed.TestMain "$(winpath "$BUILD/mods")"
