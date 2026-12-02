//! 类名映射表。
//!
//! 设计约束（TASK.md §3 第 2 条）：**只改引用不改类名结构**，
//! `net/minecraft/**` → `dev/alloy/mc/**` 前缀平移。
//!
//! 前缀平移有一个容易被低估的好处：**嵌套类自动覆盖**。
//! `net/minecraft/x/Outer$Inner` 平移后是 `dev/alloy/mc/x/Outer$Inner`，
//! 不需要为每个 `Outer$Inner` 单独登记一条映射。
//! 早期版本用手写映射表，漏一条就是 `NoClassDefFoundError: ...$ServerStarting`。
//!
//! 表是**双向可用**的：`MappingTable.reverse()` 生成反方向，
//! 用来把引擎侧 API 反推成「模组编译期看到的原版 API」（见 `cli/MakeStubJar`）。
package dev.alloy.compat;

import java.util.HashMap;
import java.util.Map;

/** 类名映射：默认前缀平移，可用 {@link #override} 指定例外。 */
public final class MappingTable {

    /** 引擎侧（重映射后的）包前缀。 */
    public static final String ENGINE_PREFIX = "dev/alloy/mc/";
    /** 原版（模组编译时看到的）包前缀。 */
    public static final String VANILLA_PREFIX = "net/minecraft/";

    private final String from;
    private final String to;
    private final Map<String, String> overrides = new HashMap<>();

    /** 正向表：原版 → 引擎。 */
    public MappingTable() {
        this(VANILLA_PREFIX, ENGINE_PREFIX);
    }

    /** 自定义方向。 */
    public MappingTable(String from, String to) {
        this.from = from;
        this.to = to;
    }

    /** 反向表：引擎 → 原版（生成编译期桩用）。 */
    public static MappingTable reverse() {
        return new MappingTable(ENGINE_PREFIX, VANILLA_PREFIX);
    }

    /** 加一条例外映射（输入是内部名，如 `net/minecraft/x/Y`）。 */
    public MappingTable override(String fromName, String toName) {
        overrides.put(fromName, toName);
        return this;
    }

    /** 映射一个内部类名（`a/b/C` 形式）。非原版类原样返回。 */
    public String mapInternalName(String name) {
        if (name == null || name.isEmpty()) {
            return name;
        }
        String hit = overrides.get(name);
        if (hit != null) {
            return hit;
        }
        if (name.charAt(0) == '[') {
            // 数组类型（`[Lnet/minecraft/x/Y;`）走描述符路径
            return mapDescriptor(name);
        }
        if (name.startsWith(from)) {
            return to + name.substring(from.length());
        }
        return name;
    }

    /**
     * 映射描述符或泛型签名里的所有类引用。
     *
     * <p>直接扫描 `L...;` 段，`<` `>` `;` `[` 等分隔符原样拷贝，
     * 因此 `Ljava/util/List<Lnet/minecraft/x/Y;>;` 这种嵌套泛型也能正确改写。
     */
    public String mapDescriptor(String desc) {
        if (desc == null || desc.indexOf(from) < 0) {
            return desc;
        }
        StringBuilder out = new StringBuilder(desc.length() + 32);
        int i = 0;
        int n = desc.length();
        while (i < n) {
            char c = desc.charAt(i);
            if (c == 'L') {
                int start = i + 1;
                int j = start;
                while (j < n && desc.charAt(j) != ';' && desc.charAt(j) != '<') {
                    j++;
                }
                out.append('L').append(mapInternalName(desc.substring(start, j)));
                i = j;
            } else {
                out.append(c);
                i++;
            }
        }
        return out.toString();
    }

    /** 是否是原版类名（平移前的）。 */
    public static boolean isVanilla(String name) {
        return name != null && name.startsWith(VANILLA_PREFIX);
    }

    /** 是否是引擎侧类名。 */
    public static boolean isEngine(String name) {
        return name != null && name.startsWith(ENGINE_PREFIX);
    }
}
