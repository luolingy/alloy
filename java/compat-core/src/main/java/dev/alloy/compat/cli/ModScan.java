//! 模组兼容性扫描：把真实 mod jar 逐个喂给兼容层，记录每一步能走多远。
//!
//! 和 `testbed` 的区别：testbed 断言「三个示例模组必须全过」，任何失败都算 bug；
//! 这里承认**真实模组会失败**，目标是产出可读的失败画像 ——
//! 是缺类、缺方法、还是缺 API 语义。失败不是异常退出，是报告的一行。
//!
//! 用法：
//! ```
//! java -cp build/classes/compat-core dev.alloy.compat.cli.ModScan <mods 目录>
//! ```
//! 退出码：全部成功 0，有失败 1（方便脚本判断）。
package dev.alloy.compat.cli;

import dev.alloy.compat.CoverageReport;
import dev.alloy.compat.ModContainer;
import dev.alloy.compat.ModLoader;
import dev.alloy.compat.UnsupportedApiException;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.stream.Stream;

/** 真实模组兼容性扫描器。 */
public final class ModScan {

    private ModScan() {
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args.length > 0 ? args[0] : "build/mods");
        if (!Files.isDirectory(dir)) {
            System.err.println("不是目录：" + dir.toAbsolutePath());
            System.exit(2);
        }

        List<Path> jars = new ArrayList<>();
        try (Stream<Path> s = Files.list(dir)) {
            s.filter(p -> p.getFileName().toString().toLowerCase(Locale.ROOT).endsWith(".jar"))
                    .sorted()
                    .forEach(jars::add);
        }

        System.out.println("== Alloy 模组兼容性扫描 ==");
        System.out.println("目录 : " + dir.toAbsolutePath());
        System.out.println("Java : " + System.getProperty("java.version"));
        System.out.println("数量 : " + jars.size());
        System.out.println();

        List<String> ok = new ArrayList<>();
        List<String> loadFail = new ArrayList<>();
        List<String> initFail = new ArrayList<>();

        int i = 0;
        for (Path jar : jars) {
            i++;
            String name = jar.getFileName().toString();
            System.out.printf("[%d/%d] %s%n", i, jars.size(), name);

            CoverageReport.GLOBAL.reset();
            ModLoader loader = new ModLoader();

            // ---- 阶段 1：读 jar + 重映射 + 找入口 ----
            ModContainer mod;
            long t0 = System.nanoTime();
            try {
                mod = loader.load(jar);
            } catch (Throwable t) {
                long ms = (System.nanoTime() - t0) / 1_000_000;
                System.out.printf("  加载    : 失败 (%d ms)%n", ms);
                printCause(t);
                loadFail.add(name + " — " + brief(t));
                System.out.println();
                continue;
            }
            long loadMs = (System.nanoTime() - t0) / 1_000_000;
            System.out.printf("  加载    : OK (%d ms)  id=%s  loader=%s  重映射 Utf8=%d%n",
                    loadMs, mod.id(), mod.loader(), mod.remappedUtf8());
            System.out.printf("  入口    : %s%n", mod.entryClass());

            // ---- 阶段 2：实例化（构造器里会注册方块、挂监听器）----
            long t1 = System.nanoTime();
            try {
                loader.instantiate(mod);
                long ms = (System.nanoTime() - t1) / 1_000_000;
                System.out.printf("  实例化  : OK (%d ms)%n", ms);
                ok.add(name + " — " + mod.id());
            } catch (Throwable t) {
                long ms = (System.nanoTime() - t1) / 1_000_000;
                System.out.printf("  实例化  : 失败 (%d ms)%n", ms);
                printCause(t);
                initFail.add(name + " — " + brief(t));
            }

            // ---- 阶段 3：这一步实际触碰了哪些未实现 API ----
            if (!CoverageReport.GLOBAL.isClean()) {
                System.out.println("  未实现 API：");
                for (String line : CoverageReport.GLOBAL.render().split("\n")) {
                    if (line.startsWith("  !") || line.startsWith("  ~")) {
                        System.out.println("  " + line);
                    }
                }
            }
            System.out.println();
        }

        // ---- 汇总 ----
        System.out.println("== 汇总 ==");
        System.out.printf("成功 %d / %d%n", ok.size(), jars.size());
        for (String s : ok) {
            System.out.println("  ✓ " + s);
        }
        if (!loadFail.isEmpty()) {
            System.out.println("加载失败 " + loadFail.size() + "：");
            for (String s : loadFail) {
                System.out.println("  × " + s);
            }
        }
        if (!initFail.isEmpty()) {
            System.out.println("实例化失败 " + initFail.size() + "：");
            for (String s : initFail) {
                System.out.println("  × " + s);
            }
        }

        System.exit(loadFail.isEmpty() && initFail.isEmpty() ? 0 : 1);
    }

    /** 打出根因链和第一处模组栈帧 —— 兼容层的 bug 和模组的问题要能一眼分开。 */
    private static void printCause(Throwable t) {
        Throwable root = t;
        while (root.getCause() != null && root.getCause() != root) {
            root = root.getCause();
        }
        String kind = root.getClass().getSimpleName();
        String msg = root.getMessage();
        System.out.println("    根因 : " + kind + (msg == null ? "" : ": " + oneLine(msg)));

        if (root instanceof UnsupportedApiException) {
            System.out.println("    含义 : 兼容层没实现这个 API（设计上如此，需要补）");
        } else if (root instanceof NoClassDefFoundError || root instanceof ClassNotFoundException) {
            System.out.println("    含义 : 模组引用了兼容层没有的类（重映射后找不到）");
        } else if (root instanceof NoSuchMethodError || root instanceof NoSuchFieldError) {
            System.out.println("    含义 : 类存在但成员签名对不上（版本漂移）");
        } else if (root instanceof VerifyError) {
            System.out.println("    含义 : 字节码校验失败（重映射破坏了类型一致性）");
        } else if (root instanceof LinkageError) {
            System.out.println("    含义 : 链接期错误");
        }

        StackTraceElement[] st = root.getStackTrace();
        int shown = 0;
        for (StackTraceElement e : st) {
            String cn = e.getClassName();
            if (cn.startsWith("java.") || cn.startsWith("jdk.") || cn.startsWith("sun.")
                    || cn.startsWith("dev.alloy.compat.")) {
                continue;
            }
            System.out.println("    位置 : " + cn + "." + e.getMethodName()
                    + "(" + e.getFileName() + ":" + e.getLineNumber() + ")");
            if (++shown >= 2) {
                break;
            }
        }
    }

    private static String brief(Throwable t) {
        Throwable root = t;
        while (root.getCause() != null && root.getCause() != root) {
            root = root.getCause();
        }
        return root.getClass().getSimpleName() + (root.getMessage() == null ? "" : ": " + oneLine(root.getMessage()));
    }

    private static String oneLine(String s) {
        String v = s.replace('\n', ' ').replace('\r', ' ').trim();
        return v.length() > 160 ? v.substring(0, 157) + "..." : v;
    }
}
