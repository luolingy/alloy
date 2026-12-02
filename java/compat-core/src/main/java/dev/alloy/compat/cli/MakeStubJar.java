//! 生成「模组编译期桩 jar」：把引擎侧 API 反推回原版包名。
//!
//! 为什么要这么绕：模组是按 `net.minecraft.*` 写的，运行时要被重映射到 `dev/alloy.mc.*`。
//! 如果另手写一份桩，桩和实现就会漂移（签名不一致 → 编译过、运行炸）。
//! 反过来做——**从实现反推桩**——签名天然一致，这也是 `build.sh` 里 `--check` 的思路。
//!
//! 用法：
//! ```text
//! java dev.alloy.compat.cli.MakeStubJar <classesDir> <outJar>
//! ```
package dev.alloy.compat.cli;

import dev.alloy.compat.ClassRemapper;
import dev.alloy.compat.MappingTable;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/** 命令行入口。 */
public final class MakeStubJar {

    private MakeStubJar() {
    }

    public static void main(String[] args) throws IOException {
        if (args.length < 2) {
            System.err.println("用法: MakeStubJar <classesDir> <outJar>");
            System.exit(2);
        }
        Path classesDir = Path.of(args[0]);
        Path outJar = Path.of(args[1]);
        if (!Files.isDirectory(classesDir)) {
            System.err.println("不是目录：" + classesDir);
            System.exit(2);
        }

        MappingTable table = MappingTable.reverse();
        ClassRemapper remapper = new ClassRemapper(table);

        List<Path> files = new ArrayList<>();
        try (Stream<Path> walk = Files.walk(classesDir)) {
            walk.filter(p -> p.toString().endsWith(".class")).forEach(files::add);
        }
        files.sort(Path::compareTo);

        int count = 0;
        try (OutputStream os = Files.newOutputStream(outJar);
             ZipOutputStream zos = new ZipOutputStream(os)) {
            for (Path p : files) {
                String rel = classesDir.relativize(p).toString().replace('\\', '/');
                String internal = rel.substring(0, rel.length() - ".class".length());
                String target = table.mapInternalName(internal);
                byte[] mapped = remapper.remap(Files.readAllBytes(p));
                zos.putNextEntry(new ZipEntry(target + ".class"));
                zos.write(mapped);
                zos.closeEntry();
                count++;
            }
        }
        System.out.println("[stub] " + count + " 个类 → " + outJar
                + "（改写 Utf8 " + remapper.utf8Rewritten() + " 条）");
    }
}
