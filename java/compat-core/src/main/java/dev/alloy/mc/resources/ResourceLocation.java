//! 引擎侧的资源标识（`net.minecraft.resources.ResourceLocation` 的对应实现）。
//!
//! 模组字节码里的 `net/minecraft/resources/ResourceLocation`
//! 在加载时会被重映射成 `dev/alloy/mc/resources/ResourceLocation`。
package dev.alloy.mc.resources;

import java.util.Objects;

/** `namespace:path` 形式的资源标识。 */
public final class ResourceLocation implements Comparable<ResourceLocation> {

    private final String namespace;
    private final String path;
    private final String full;

    public ResourceLocation(String full) {
        int colon = full.indexOf(':');
        if (colon < 0) {
            this.namespace = "minecraft";
            this.path = full;
        } else {
            this.namespace = full.substring(0, colon);
            this.path = full.substring(colon + 1);
        }
        if (this.namespace.isEmpty() || this.path.isEmpty()) {
            throw new IllegalArgumentException("非法 ResourceLocation：" + full);
        }
        this.full = this.namespace + ":" + this.path;
    }

    public ResourceLocation(String namespace, String path) {
        this(namespace + ":" + path);
    }

    public String getNamespace() {
        return namespace;
    }

    public String getPath() {
        return path;
    }

    @Override
    public String toString() {
        return full;
    }

    @Override
    public boolean equals(Object o) {
        return o instanceof ResourceLocation && ((ResourceLocation) o).full.equals(full);
    }

    @Override
    public int hashCode() {
        return Objects.hash(full);
    }

    @Override
    public int compareTo(ResourceLocation o) {
        return full.compareTo(o.full);
    }
}
