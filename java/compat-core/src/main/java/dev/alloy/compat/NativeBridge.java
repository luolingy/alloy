//! JNI 桥：Java 侧注册的方块要能回流到 Rust 侧。
//!
//! 布局：官方 26.2 的方块状态是 `0..32365`，模组方块从 32366 起分配。
//! Rust 侧维护同一张表，这样「Java 注册的方块」在 Rust 区块编码里也能查回名字。
//!
//! 原生库不在时退化为纯 Java 表 —— 这样单元测试和 CI 不需要先编 DLL，
//! 但 `backend()` 会如实报告当前用的是哪种实现，不假装。
package dev.alloy.compat;

import dev.alloy.mc.blocks.GeneratedBlocks;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;

/** 原生方法入口。 */
public final class NativeBridge {

    private static final boolean NATIVE;
    private static final String LOAD_ERROR;

    static {
        boolean ok;
        String err = null;
        try {
            System.loadLibrary("alloy_jni");
            ok = true;
        } catch (Throwable t) {
            ok = false;
            err = t.getClass().getSimpleName() + ": " + t.getMessage();
        }
        NATIVE = ok;
        LOAD_ERROR = err;
    }

    /** 纯 Java 兜底表。 */
    private static final Map<Integer, String> FALLBACK = new ConcurrentHashMap<>();
    private static final AtomicInteger FALLBACK_NEXT =
            new AtomicInteger(GeneratedBlocks.MOD_BLOCK_BASE);

    private NativeBridge() {
    }

    /** 原生库是否加载成功。 */
    public static boolean isNative() {
        return NATIVE;
    }

    /** 原生库加载失败的原因（成功时为 null）。 */
    public static String loadError() {
        return LOAD_ERROR;
    }

    /** 当前后端：`rust` 或 `java`。 */
    public static String backend() {
        return NATIVE ? nativeBackend() : "java";
    }

    /** 注册一个模组方块，返回分配到的方块状态 id。 */
    public static int registerBlock(String namespace, String path) {
        if (NATIVE) {
            return nativeRegisterBlock(namespace, path);
        }
        int id = FALLBACK_NEXT.getAndIncrement();
        FALLBACK.put(id, namespace + ":" + path);
        return id;
    }

    /** 已注册的模组方块数量。 */
    public static int modBlockCount() {
        return NATIVE ? nativeModBlockCount() : FALLBACK.size();
    }

    /** 按状态 id 反查方块名（查不到返回 null）。 */
    public static String lookupBlock(int stateId) {
        return NATIVE ? nativeLookupBlock(stateId) : FALLBACK.get(stateId);
    }

    /** 清空兜底表（测试用）。 */
    public static void resetFallback() {
        FALLBACK.clear();
        FALLBACK_NEXT.set(GeneratedBlocks.MOD_BLOCK_BASE);
    }

    private static native int nativeRegisterBlock(String namespace, String path);

    private static native int nativeModBlockCount();

    private static native String nativeLookupBlock(int stateId);

    private static native String nativeBackend();
}
