//! 类重映射器：把模组字节码里的 `net/minecraft/**` 引用平移到 `dev/alloy/mc/**`。
//!
//! 只改常量池 Utf8 内容，条目数不变 → `Code` 等属性可以原样搬运。
//! 由于注解属性里的类名同样存在常量池 Utf8 里，注解也会被一并改写（见 `ClassFile` 的注释）。
package dev.alloy.compat;

import java.util.Set;

/** 重映射入口。 */
public final class ClassRemapper {

    private final MappingTable table;
    private int classesRemapped;
    private int utf8Rewritten;

    public ClassRemapper(MappingTable table) {
        this.table = table;
    }

    public ClassRemapper() {
        this(new MappingTable());
    }

    /** 重映射一个 class 文件的字节。 */
    public byte[] remap(byte[] classBytes) {
        ClassFile cf = ClassFile.parse(classBytes);
        Set<Integer> classNames = cf.classRefNameIndices();
        int changed = 0;
        for (int idx : cf.utf8Indices()) {
            String original = cf.utf8(idx);
            if (original == null) {
                continue;
            }
            String mapped = classNames.contains(idx)
                    ? table.mapInternalName(original)
                    : table.mapDescriptor(original);
            if (!mapped.equals(original)) {
                cf.setUtf8(idx, mapped);
                changed++;
            }
        }
        classesRemapped++;
        utf8Rewritten += changed;
        return cf.toBytes();
    }

    /** 已重映射的类数量。 */
    public int classesRemapped() {
        return classesRemapped;
    }

    /** 已改写的 Utf8 条目数。 */
    public int utf8Rewritten() {
        return utf8Rewritten;
    }

    /** 便捷方法：把内部类名平移成引擎侧名字。 */
    public String engineName(String vanillaInternalName) {
        return table.mapInternalName(vanillaInternalName);
    }
}
