//! 引擎侧的注册表。
//!
//! 对应 `net.minecraft.core.Registry`。模组的 `Registry.register(...)`
//! 重映射后落在这里。
package dev.alloy.mc.core;

import dev.alloy.mc.resources.ResourceLocation;

import java.util.ArrayList;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** 一个「名字 ↔ 对象 ↔ 数字 id」的注册表。 */
public class Registry<T> {

    private final String key;
    private final Map<ResourceLocation, T> byName = new LinkedHashMap<>();
    private final Map<T, ResourceLocation> nameOf = new IdentityHashMap<>();
    private final Map<T, Integer> idOf = new IdentityHashMap<>();
    private final List<T> byId = new ArrayList<>();

    public Registry(String key) {
        this.key = key;
    }

    /**
     * 静态注册辅助，对齐原版 `Registry.register(Registry, ResourceLocation, T)`。
     *
     * <p>之所以是静态方法：模组写的是 `Registry.register(...)`，
     * 而 `Registry` 本身是实例类型 —— 原版就是这么设计的。
     */
    public static <T> T register(Registry<T> registry, ResourceLocation id, T value) {
        return registry.register(id, value);
    }

    /** 注册一个对象。重复名字直接报错（对齐原版，不静默覆盖）。 */
    public T register(ResourceLocation id, T value) {
        if (id == null || value == null) {
            throw new IllegalArgumentException("register(null)");
        }
        if (byName.containsKey(id)) {
            throw new IllegalStateException("重复注册：" + id + "（" + key + "）");
        }
        byName.put(id, value);
        nameOf.put(value, id);
        int numeric = allocateId(id, value);
        idOf.put(value, numeric);
        byId.add(value);
        return value;
    }

    /**
     * 分配数字 id。
     *
     * <p>默认按注册顺序从 0 递增；方块注册表会覆盖这个方法，
     * 让 id 落在「官方 32366 个状态之后」，与 Rust 侧对齐。
     */
    protected int allocateId(ResourceLocation id, T value) {
        return byId.size();
    }

    public T get(ResourceLocation id) {
        return byName.get(id);
    }

    public ResourceLocation getKey(T value) {
        return nameOf.get(value);
    }

    public int getId(T value) {
        Integer v = idOf.get(value);
        return v == null ? -1 : v;
    }

    public T byId(int id) {
        return (id >= 0 && id < byId.size()) ? byId.get(id) : null;
    }

    public int size() {
        return byId.size();
    }

    public String key() {
        return key;
    }

    /** 只读视图，按注册顺序。 */
    public List<T> values() {
        return Collections.unmodifiableList(byId);
    }

    /** 清空（测试用）。 */
    public void clear() {
        byName.clear();
        nameOf.clear();
        idOf.clear();
        byId.clear();
    }
}
