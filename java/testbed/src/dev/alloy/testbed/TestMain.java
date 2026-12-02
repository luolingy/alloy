//! 兼容层测试宿主。
//!
//! 做四件事，每一步都是可断言的事实而不是「看起来跑通了」：
//! 1. 加载三个示例模组（Fabric / Forge / NeoForge），字节码全部重映射；
//! 2. 实例化入口类，让模组自己注册方块、挂监听器；
//! 3. 由引擎侧扇出生命周期事件，检查三套 API 都收到；
//! 4. 校验方块回流（Java 注册的方块能在 Rust 侧按 id 反查到）与覆盖度报告。
package dev.alloy.testbed;

import dev.alloy.compat.CoverageReport;
import dev.alloy.compat.ModContainer;
import dev.alloy.compat.ModLoader;
import dev.alloy.compat.NativeBridge;
import dev.alloy.compat.event.EventBridge;
import dev.alloy.mc.blocks.GeneratedBlocks;
import dev.alloy.mc.core.BuiltInRegistries;
import dev.alloy.mc.server.MinecraftServer;
import dev.alloy.mc.world.level.block.Block;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

/** 测试宿主主程序。 */
public final class TestMain {

    private static final List<String> FAILURES = new ArrayList<>();
    private static int checks;

    private TestMain() {
    }

    public static void main(String[] args) throws Exception {
        Path modsDir = Path.of(args.length > 0 ? args[0] : "build/mods");

        System.out.println("== Alloy 兼容层测试宿主 ==");
        System.out.println("Java      : " + System.getProperty("java.version"));
        System.out.println("方块状态数 : " + GeneratedBlocks.STATE_COUNT + "（官方 0.."
                + (GeneratedBlocks.STATE_COUNT - 1) + "，模组从 " + GeneratedBlocks.MOD_BLOCK_BASE + " 起）");
        System.out.println("JNI 后端   : " + NativeBridge.backend()
                + (NativeBridge.isNative() ? "" : "（原生库未加载：" + NativeBridge.loadError() + "）"));
        System.out.println();

        // ---- 1. 加载模组 ----
        ModLoader loader = new ModLoader();
        List<Path> jars = new ArrayList<>();
        try (var stream = Files.list(modsDir)) {
            stream.filter(p -> p.toString().endsWith(".jar")).sorted().forEach(jars::add);
        }
        if (jars.isEmpty()) {
            throw new IllegalStateException("没有找到模组 jar：" + modsDir.toAbsolutePath());
        }
        System.out.println("-- 加载模组 --");
        for (Path jar : jars) {
            ModContainer mod = loader.load(jar);
            System.out.printf("  %-16s %-9s 入口 %-38s 重映射 Utf8 %d 条%n",
                    mod.id(), mod.loader(), mod.entryClass(), mod.remappedUtf8());
        }
        check("加载了 3 个模组", loader.loaded().size() == 3, "实际 " + loader.loaded().size());
        check("三个加载器各一个",
                loader.byId("demo_fabric") != null
                        && loader.byId("forge_demo") != null
                        && loader.byId("neoforge_demo") != null,
                loader.loaded().toString());

        // ---- 2. 实例化（模组在这里注册方块与监听器）----
        System.out.println();
        System.out.println("-- 实例化入口 --");
        for (ModContainer mod : loader.loaded()) {
            Object instance = loader.instantiate(mod);
            System.out.println("  " + mod.id() + " → " + instance.getClass().getName());
        }

        // ---- 3. 扇出事件 ----
        List<String> ids = new ArrayList<>();
        for (ModContainer m : loader.loaded()) {
            ids.add(m.id());
        }
        MinecraftServer server = new MinecraftServer("26.2", ids);
        System.out.println();
        System.out.println("-- 事件桥 --");
        System.out.print(EventBridge.describe());
        int listeners = EventBridge.countListeners();
        check("监听器总数 = 6（每套 API 2 个）", listeners == 6, "实际 " + listeners);

        EventBridge.fireServerStarting(server);
        EventBridge.fireServerStarted(server);
        server.setRunning(true);

        String fabricLog = modLog(loader.byId("demo_fabric"), "com.example.fabric.DemoFabric");
        String forgeLog = modLog(loader.byId("forge_demo"), "com.example.forge.ForgeDemo");
        String neoLog = modLog(loader.byId("neoforge_demo"), "com.example.neoforge.NeoForgeDemo");
        System.out.println();
        System.out.println("-- 模组日志 --");
        System.out.println("  fabric   : " + fabricLog);
        System.out.println("  forge    : " + forgeLog);
        System.out.println("  neoforge : " + neoLog);

        check("Fabric 收到 starting 且版本是 26.2", fabricLog.contains("fabric:starting:26.2"), fabricLog);
        check("Fabric 收到 started", fabricLog.contains("fabric:started"), fabricLog);
        check("Forge 收到 starting 且版本是 26.2", forgeLog.contains("forge:starting:26.2"), forgeLog);
        check("Forge 收到 started", forgeLog.contains("forge:started"), forgeLog);
        check("NeoForge 收到 starting 且版本是 26.2", neoLog.contains("neoforge:starting:26.2"), neoLog);
        check("NeoForge 收到 started", neoLog.contains("neoforge:started"), neoLog);

        // ---- 4. 方块回流 ----
        System.out.println();
        System.out.println("-- 方块回流 --");
        check("注册表里有 3 个模组方块", BuiltInRegistries.BLOCK.size() == 3,
                "实际 " + BuiltInRegistries.BLOCK.size());
        for (Block b : BuiltInRegistries.BLOCK.values()) {
            int id = b.defaultStateId();
            String back = NativeBridge.lookupBlock(id);
            System.out.printf("  %-24s state=%-6d 反查=%s%n", b.id(), id, back);
            check("方块 id 在模组区间（>= " + GeneratedBlocks.MOD_BLOCK_BASE + "）",
                    id >= GeneratedBlocks.MOD_BLOCK_BASE, b.id() + " → " + id);
            check("Rust/Java 两侧名字一致：" + b.id(),
                    b.id().toString().equals(back), "反查得到 " + back);
        }
        check("模组方块计数 = 3", NativeBridge.modBlockCount() == 3,
                "实际 " + NativeBridge.modBlockCount());

        // ---- 5. 覆盖度 ----
        System.out.println();
        System.out.println("-- 覆盖度 --");
        System.out.print(CoverageReport.GLOBAL.render());
        check("没有触碰未实现的 API", CoverageReport.GLOBAL.isClean(),
                CoverageReport.GLOBAL.totalMisses() + " 次未实现调用");

        // ---- 汇总 ----
        System.out.println();
        if (FAILURES.isEmpty()) {
            System.out.println("全部通过：" + checks + " 项断言");
        } else {
            System.out.println("失败 " + FAILURES.size() + " / " + checks + " 项：");
            for (String f : FAILURES) {
                System.out.println("  × " + f);
            }
            System.exit(1);
        }
    }

    private static String modLog(ModContainer mod, String className) throws ReflectiveOperationException {
        if (mod == null) {
            return "";
        }
        Class<?> c = Class.forName(className, true, mod.classLoader());
        Object v = c.getField("LOG").get(null);
        return v == null ? "" : v.toString();
    }

    private static void check(String what, boolean ok, String detail) {
        checks++;
        if (ok) {
            System.out.println("  ✓ " + what);
        } else {
            System.out.println("  × " + what + "  ← " + detail);
            FAILURES.add(what + "（" + detail + "）");
        }
    }
}
