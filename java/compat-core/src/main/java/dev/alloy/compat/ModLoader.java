//! 模组加载器：读 jar → 重映射字节码 → 自定义 ClassLoader 定义 → 实例化入口类。
//!
//! 一个容易踩的坑（TASK.md §9）：类加载器是懒加载的，如果定义完类就把 jar 关掉，
//! 后面触发加载时会 `ZipFile closed` 崩掉。
//! 这里的做法是**进内存**：jar 里的每个 class 都先读成 `byte[]` 再关文件，
//! 之后所有加载都从内存取，天然没有这个问题。
package dev.alloy.compat;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/** 从 jar 加载模组。 */
public final class ModLoader {

    private static final String FORGE_MOD_DESC = "Lnet/minecraftforge/fml/common/Mod;";
    private static final String NEOFORGE_MOD_DESC = "Lnet/neoforged/fml/common/Mod;";

    private final MappingTable table = new MappingTable();
    private final ClassRemapper remapper = new ClassRemapper(table);
    private final List<ModContainer> mods = new ArrayList<>();

    public MappingTable mapping() {
        return table;
    }

    public ClassRemapper remapper() {
        return remapper;
    }

    public List<ModContainer> loaded() {
        return Collections.unmodifiableList(mods);
    }

    /** 加载一个模组 jar（不实例化）。 */
    public ModContainer load(Path jar) throws IOException {
        Map<String, byte[]> raw = new LinkedHashMap<>();
        byte[] fabricMeta = null;
        try (ZipInputStream zin = new ZipInputStream(Files.newInputStream(jar))) {
            ZipEntry e;
            while ((e = zin.getNextEntry()) != null) {
                if (e.isDirectory()) {
                    continue;
                }
                String name = e.getName();
                byte[] bytes = readAll(zin);
                if (name.endsWith(".class")) {
                    String internal = name.substring(0, name.length() - ".class".length());
                    raw.put(internal, bytes);
                } else if (name.equals("fabric.mod.json")) {
                    fabricMeta = bytes;
                }
            }
        }
        if (raw.isEmpty()) {
            throw new IOException("jar 里没有任何 class：" + jar);
        }

        // 判定顺序必须是「注解优先」，不能「有 fabric.mod.json 就是 Fabric」。
        // 真实例子：JourneyMap 的 Forge 版故意塞了一个 id 为 journeymap-wrongloader
        // 的 fabric.mod.json，就是为了让 Fabric 加载器明确拒绝它。按文件存在判定
        // 会把 Forge 模组误判成 Fabric，然后报「没有声明入口类」——锅在加载器，不在模组。
        String loader;
        String entry;
        String forgeEntry = findAnnotatedEntry(raw, FORGE_MOD_DESC);
        String neoEntry = findAnnotatedEntry(raw, NEOFORGE_MOD_DESC);
        if (neoEntry != null) {
            loader = "neoforge";
            entry = neoEntry;
        } else if (forgeEntry != null) {
            loader = "forge";
            entry = forgeEntry;
        } else if (fabricMeta != null) {
            loader = "fabric";
            entry = parseFabricEntry(new String(fabricMeta, StandardCharsets.UTF_8));
            if (entry == null) {
                throw new IOException("fabric.mod.json 里没有 entrypoints.main：" + jar);
            }
        } else {
            throw new IOException("找不到 @Mod 入口类，也没有 fabric.mod.json：" + jar);
        }

        // 重映射：只改常量池 Utf8，其余字节原样
        Map<String, byte[]> remapped = new LinkedHashMap<>();
        int before = remapper.utf8Rewritten();
        for (Map.Entry<String, byte[]> e : raw.entrySet()) {
            remapped.put(e.getKey(), remapper.remap(e.getValue()));
        }
        int rewritten = remapper.utf8Rewritten() - before;

        ClassLoader cl = new ModClassLoader(remapped, ModLoader.class.getClassLoader());

        String id = entry;
        String version = "1.0.0";
        try {
            Class<?> entryClass = Class.forName(entry, false, cl);
            for (java.lang.annotation.Annotation a : entryClass.getAnnotations()) {
                if (!a.annotationType().getSimpleName().equals("Mod")) {
                    continue;
                }
                try {
                    Object v = a.annotationType().getMethod("value").invoke(a);
                    if (v instanceof String) {
                        id = (String) v;
                    }
                } catch (ReflectiveOperationException ignored) {
                    // 没有 value 属性 → 用类名当 id
                }
            }
        } catch (ClassNotFoundException | LinkageError ex) {
            throw new IOException("入口类无法加载：" + entry + "（" + ex + "）", ex);
        }
        // 只有判定成 Fabric 时才采信 fabric.mod.json 的 id/version。
        // 否则 JourneyMap 这种「Forge 版 + 假 fabric 元数据」会被改成 journeymap-wrongloader。
        if ("fabric".equals(loader)) {
            String meta = new String(fabricMeta, StandardCharsets.UTF_8);
            String mid = jsonString(meta, "id");
            String mver = jsonString(meta, "version");
            if (mid != null) {
                id = mid;
            }
            if (mver != null) {
                version = mver;
            }
        }

        ModContainer c = new ModContainer(id, version, loader, jar.getFileName().toString(),
                entry, cl, remapped, rewritten);
        mods.add(c);
        return c;
    }

    /** 实例化入口类（构造器里通常就会注册监听器和方块）。 */
    public Object instantiate(ModContainer mod) throws ReflectiveOperationException {
        Class<?> c = Class.forName(mod.entryClass(), true, mod.classLoader());
        java.lang.reflect.Constructor<?> ctor = c.getDeclaredConstructor();
        ctor.setAccessible(true);
        Object instance = ctor.newInstance();
        // Fabric 的入口不是构造器，而是 ModInitializer#onInitialize
        if (instance instanceof net.fabricmc.api.ModInitializer) {
            ((net.fabricmc.api.ModInitializer) instance).onInitialize();
        }
        return instance;
    }

    /** 按 id 找已加载的模组。 */
    public ModContainer byId(String id) {
        for (ModContainer m : mods) {
            if (m.id().equals(id)) {
                return m;
            }
        }
        return null;
    }

    /** 在 class 字节里找带 `@Mod` 注解的类（常量池里会有注解描述符）。 */
    private static String findAnnotatedEntry(Map<String, byte[]> classes, String annotationDesc) {
        byte[] needle = annotationDesc.getBytes(StandardCharsets.US_ASCII);
        for (Map.Entry<String, byte[]> e : classes.entrySet()) {
            if (indexOf(e.getValue(), needle) >= 0) {
                return e.getKey().replace('/', '.');
            }
        }
        return null;
    }

    /** `fabric.mod.json` 的 `entrypoints.main` 第一项。 */
    private static String parseFabricEntry(String json) {
        int ep = json.indexOf("\"entrypoints\"");
        if (ep < 0) {
            return null;
        }
        int main = json.indexOf("\"main\"", ep);
        if (main < 0) {
            return null;
        }
        int arr = json.indexOf('[', main);
        if (arr < 0) {
            return null;
        }
        int q1 = json.indexOf('"', arr);
        if (q1 < 0) {
            return null;
        }
        int q2 = json.indexOf('"', q1 + 1);
        if (q2 < 0) {
            return null;
        }
        String v = json.substring(q1 + 1, q2);
        // 支持 "com.example.Mod::new" 形式
        int sep = v.indexOf("::");
        return sep < 0 ? v : v.substring(0, sep);
    }

    private static String jsonString(String json, String key) {
        int i = json.indexOf("\"" + key + "\"");
        if (i < 0) {
            return null;
        }
        int colon = json.indexOf(':', i);
        if (colon < 0) {
            return null;
        }
        int q1 = json.indexOf('"', colon);
        if (q1 < 0) {
            return null;
        }
        int q2 = json.indexOf('"', q1 + 1);
        if (q2 < 0) {
            return null;
        }
        return json.substring(q1 + 1, q2);
    }

    private static int indexOf(byte[] haystack, byte[] needle) {
        outer:
        for (int i = 0; i + needle.length <= haystack.length; i++) {
            for (int j = 0; j < needle.length; j++) {
                if (haystack[i + j] != needle[j]) {
                    continue outer;
                }
            }
            return i;
        }
        return -1;
    }

    private static byte[] readAll(InputStream in) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream(8192);
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) > 0) {
            bos.write(buf, 0, n);
        }
        return bos.toByteArray();
    }

    /** 只从内存里的（已重映射的）字节定义类。 */
    private static final class ModClassLoader extends ClassLoader {
        private final Map<String, byte[]> classes;

        ModClassLoader(Map<String, byte[]> classes, ClassLoader parent) {
            super(parent);
            this.classes = classes;
        }

        @Override
        protected Class<?> findClass(String name) throws ClassNotFoundException {
            byte[] b = classes.get(name.replace('.', '/'));
            if (b == null) {
                throw new ClassNotFoundException(name);
            }
            return defineClass(name, b, 0, b.length);
        }
    }
}
