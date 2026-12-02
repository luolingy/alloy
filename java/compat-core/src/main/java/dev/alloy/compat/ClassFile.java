//! 兼容层：类文件常量池解析与重写。
//!
//! 设计约束（见 TASK.md §3）：**只改 `CONSTANT_Utf8` 的内容，不增删常量池条目**。
//! 这样 `Code`、`StackMapTable` 等属性可以原样搬运，重映射器不需要理解字节码语义。
//!
//! 关键点：注解属性里的类名也是常量池里的 Utf8
//! （`RuntimeVisibleAnnotations.type_index`、element_value 的 `c`/`e` tag 全指向 Utf8），
//! 所以只要把「所有看起来像类名/描述符的 Utf8」都改写，注解就自动跟着改。
//! 早期版本只改方法/字段描述符，注解没改 → JVM 认为注解类型不存在 → **静默丢弃**。
package dev.alloy.compat;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * 一个 class 文件的「常量池视图」。
 *
 * <p>解析时只把常量池拆开，`access_flags` 之后的全部字节原样保留为 {@link #tail}，
 * 写出时再把改写后的常量池和 tail 拼回去。
 */
public final class ClassFile {

    /** 常量池里的一项。非 Utf8 项保留原始字节。 */
    private static final class Entry {
        final int tag;
        /** Utf8 项的内容（tag == 1 时有效）。 */
        String utf8;
        /** 非 Utf8 项的原始字节（含 tag）。 */
        byte[] raw;

        Entry(int tag) {
            this.tag = tag;
        }
    }

    private final int minor;
    private final int major;
    private final List<Entry> pool;
    /** `access_flags` 及其之后的全部字节（原样保留）。 */
    private final byte[] tail;

    private ClassFile(int minor, int major, List<Entry> pool, byte[] tail) {
        this.minor = minor;
        this.major = major;
        this.pool = pool;
        this.tail = tail;
    }

    /** 解析 class 文件字节。 */
    public static ClassFile parse(byte[] data) {
        Reader r = new Reader(data);
        int magic = r.u4();
        if (magic != 0xCAFEBABE) {
            throw new IllegalArgumentException("不是 class 文件（magic=0x" + Integer.toHexString(magic) + "）");
        }
        int minor = r.u2();
        int major = r.u2();
        int count = r.u2();
        List<Entry> pool = new ArrayList<>(count);
        pool.add(null); // 常量池下标从 1 开始
        for (int i = 1; i < count; i++) {
            int tag = r.u1();
            Entry e = new Entry(tag);
            switch (tag) {
                case 1: { // Utf8
                    int len = r.u2();
                    e.utf8 = new String(data, r.pos, len, StandardCharsets.UTF_8);
                    r.pos += len;
                    break;
                }
                case 3: // Integer
                case 4: // Float
                    r.skip(4);
                    break;
                case 5: // Long
                case 6: // Double
                    r.skip(8);
                    // 这两类占**两个**常量池下标，第二格留 null
                    pool.add(e);
                    pool.add(null);
                    i++;
                    continue;
                case 7: // Class
                case 8: // String
                case 16: // MethodType
                case 19: // Module
                case 20: // Package
                    r.skip(2);
                    break;
                case 9: // Fieldref
                case 10: // Methodref
                case 11: // InterfaceMethodref
                case 12: // NameAndType
                case 17: // Dynamic
                case 18: // InvokeDynamic
                    r.skip(4);
                    break;
                case 15: // MethodHandle
                    r.skip(3);
                    break;
                default:
                    throw new IllegalArgumentException("未知常量池 tag=" + tag + "（下标 " + i + "）");
            }
            pool.add(e);
        }
        // 上面的 switch 用「跳过」的方式读非 Utf8 项，但写出时需要原始字节，
        // 所以这里重新走一遍把 raw 填上（简单可靠，常量池通常只有几百项）。
        new ClassFile(minor, major, pool, new byte[0]).fillRaw(data);
        byte[] tail = new byte[data.length - r.pos];
        System.arraycopy(data, r.pos, tail, 0, tail.length);
        return new ClassFile(minor, major, pool, tail);
    }

    /**
     * 重新扫描一遍常量池，把每个非 Utf8 项的原始字节记录下来。
     *
     * <p>放在单独一遍是刻意的：第一遍只关心「跳到下一项」，
     * 第二遍才知道每项的起止。两遍都很快，换来的是代码简单、不易错。
     */
    private void fillRaw(byte[] data) {
        Reader r = new Reader(data);
        r.skip(8); // magic + minor + major
        int count = r.u2();
        for (int i = 1; i < count; i++) {
            int start = r.pos;
            int tag = r.u1();
            boolean twoSlots = false;
            switch (tag) {
                case 1: {
                    int len = r.u2();
                    r.skip(len);
                    break;
                }
                case 3:
                case 4:
                    r.skip(4);
                    break;
                case 5:
                case 6:
                    r.skip(8);
                    twoSlots = true;
                    break;
                case 7:
                case 8:
                case 16:
                case 19:
                case 20:
                    r.skip(2);
                    break;
                case 9:
                case 10:
                case 11:
                case 12:
                case 17:
                case 18:
                    r.skip(4);
                    break;
                case 15:
                    r.skip(3);
                    break;
                default:
                    throw new IllegalArgumentException("未知常量池 tag=" + tag);
            }
            Entry e = pool.get(i);
            if (e != null && e.tag != 1) {
                byte[] raw = new byte[r.pos - start];
                System.arraycopy(data, start, raw, 0, raw.length);
                e.raw = raw;
            }
            if (twoSlots) {
                i++;
            }
        }
    }

    /** 常量池条目数（含下标 0 的占位）。 */
    public int poolCount() {
        return pool.size();
    }

    /**
     * 哪些 Utf8 下标是「被 `CONSTANT_Class` 引用的类名」。
     *
     * <p>有了这个集合，重映射就能精确区分「类名」和「长得像类名的字符串常量」：
     * 类名无条件按前缀平移，其余只按描述符语法改写。
     */
    public java.util.Set<Integer> classRefNameIndices() {
        java.util.Set<Integer> out = new java.util.HashSet<>();
        for (int i = 1; i < pool.size(); i++) {
            Entry e = pool.get(i);
            if (e != null && e.tag == 7 && e.raw != null) {
                int nameIndex = ((e.raw[1] & 0xFF) << 8) | (e.raw[2] & 0xFF);
                out.add(nameIndex);
            }
        }
        return out;
    }

    /** 遍历所有 Utf8 项的下标。 */
    public List<Integer> utf8Indices() {
        List<Integer> out = new ArrayList<>();
        for (int i = 1; i < pool.size(); i++) {
            Entry e = pool.get(i);
            if (e != null && e.tag == 1) {
                out.add(i);
            }
        }
        return out;
    }

    /** 取某个 Utf8 项的内容；下标不是 Utf8 时返回 null。 */
    public String utf8(int index) {
        Entry e = pool.get(index);
        return (e != null && e.tag == 1) ? e.utf8 : null;
    }

    /** 改写某个 Utf8 项的内容（长度可变，条目数不变）。 */
    public void setUtf8(int index, String value) {
        Entry e = pool.get(index);
        if (e == null || e.tag != 1) {
            throw new IllegalArgumentException("下标 " + index + " 不是 Utf8 项");
        }
        e.utf8 = value;
    }

    /** 序列化回字节。 */
    public byte[] toBytes() {
        try {
            ByteArrayOutputStream bos = new ByteArrayOutputStream(tail.length + 1024);
            DataOutputStream out = new DataOutputStream(bos);
            out.writeInt(0xCAFEBABE);
            out.writeShort(minor);
            out.writeShort(major);
            out.writeShort(pool.size());
            for (int i = 1; i < pool.size(); i++) {
                Entry e = pool.get(i);
                if (e == null) {
                    continue; // Long/Double 的第二个槽位
                }
                if (e.tag == 1) {
                    byte[] bytes = e.utf8.getBytes(StandardCharsets.UTF_8);
                    out.writeByte(1);
                    out.writeShort(bytes.length);
                    out.write(bytes);
                } else {
                    out.write(e.raw);
                }
            }
            out.write(tail);
            out.flush();
            return bos.toByteArray();
        } catch (IOException ex) {
            throw new IllegalStateException("序列化 class 失败", ex);
        }
    }

    /** 小端无关的顺序读取器。 */
    private static final class Reader {
        final byte[] data;
        int pos;

        Reader(byte[] data) {
            this.data = data;
        }

        int u1() {
            return data[pos++] & 0xFF;
        }

        int u2() {
            int v = ((data[pos] & 0xFF) << 8) | (data[pos + 1] & 0xFF);
            pos += 2;
            return v;
        }

        int u4() {
            int v = ((data[pos] & 0xFF) << 24)
                    | ((data[pos + 1] & 0xFF) << 16)
                    | ((data[pos + 2] & 0xFF) << 8)
                    | (data[pos + 3] & 0xFF);
            pos += 4;
            return v;
        }

        void skip(int n) {
            pos += n;
        }
    }
}
