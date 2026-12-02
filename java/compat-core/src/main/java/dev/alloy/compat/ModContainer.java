//! 模组容器：一个已加载模组的全部信息。
package dev.alloy.compat;

import java.util.Collections;
import java.util.Map;

/** 一个模组。 */
public final class ModContainer {

    private final String id;
    private final String version;
    private final String loader;
    private final String jarName;
    private final String entryClass;
    private final ClassLoader classLoader;
    private final Map<String, byte[]> classes;
    private final int remappedUtf8;

    ModContainer(String id, String version, String loader, String jarName, String entryClass,
                 ClassLoader classLoader, Map<String, byte[]> classes, int remappedUtf8) {
        this.id = id;
        this.version = version;
        this.loader = loader;
        this.jarName = jarName;
        this.entryClass = entryClass;
        this.classLoader = classLoader;
        this.classes = Collections.unmodifiableMap(classes);
        this.remappedUtf8 = remappedUtf8;
    }

    public String id() {
        return id;
    }

    public String version() {
        return version;
    }

    /** `forge` / `neoforge` / `fabric`。 */
    public String loader() {
        return loader;
    }

    public String jarName() {
        return jarName;
    }

    /** 入口类全名（`a.b.C`）。 */
    public String entryClass() {
        return entryClass;
    }

    public ClassLoader classLoader() {
        return classLoader;
    }

    /** 重映射后的类字节（内部名 → 字节）。 */
    public Map<String, byte[]> classes() {
        return classes;
    }

    /** 这个模组一共改写了多少条常量池 Utf8。 */
    public int remappedUtf8() {
        return remappedUtf8;
    }

    @Override
    public String toString() {
        return id + "@" + version + "(" + loader + ")";
    }
}
