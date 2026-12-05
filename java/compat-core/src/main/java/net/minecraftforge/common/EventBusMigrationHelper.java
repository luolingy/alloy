//! 26.2 的 Forge 全局事件总线外壳（兼容层实现）。
//!
//! 和旧版 `IEventBus` 的差别：
//! - 类型从 `IEventBus` 变成 `EventBusMigrationHelper`（字段类型对不上会 `NoSuchFieldError`）；
//! - `register(...)` 返回 `Collection<EventListener>` 而不是 `void`。
//!
//! 兼容层只有一条全局通道（{@link EventBuses#FORGE}），所以 `BusGroup` 不参与分发，
//! 返回值也总是空集合 —— 也就是说**不支持用句柄反注册**，这一点在覆盖度报告里登记，
//! 不假装支持（TASK.md §3 第 1 条：不许静默返回 null）。
package net.minecraftforge.common;

import dev.alloy.compat.CoverageReport;
import dev.alloy.compat.event.EventBuses;
import net.minecraftforge.eventbus.api.bus.BusGroup;
import net.minecraftforge.eventbus.api.listener.EventListener;

import java.lang.invoke.MethodHandles;
import java.util.Collection;
import java.util.Collections;

/** `MinecraftForge.EVENT_BUS` 的真实类型。 */
public final class EventBusMigrationHelper {

    /** 全局单例（真实 Forge 也有这个字段）。 */
    public static final EventBusMigrationHelper INSTANCE = new EventBusMigrationHelper(null);

    private final BusGroup group;

    public EventBusMigrationHelper(BusGroup group) {
        this.group = group;
    }

    /** 注册一个对象上所有带 `@SubscribeEvent` 的方法。 */
    public Collection<EventListener> register(Object target) {
        EventBuses.FORGE.register(target);
        CoverageReport.GLOBAL.stub("EventBusMigrationHelper.register(Object)",
                "注册生效，但返回空句柄（不支持 unregister）");
        return Collections.emptyList();
    }

    /** 注册一个类上的静态监听方法。 */
    public Collection<EventListener> register(Class<?> type) {
        CoverageReport.GLOBAL.stub("EventBusMigrationHelper.register(Class)",
                "静态监听方法尚未支持（只支持实例方法）");
        return Collections.emptyList();
    }

    public Collection<EventListener> register(MethodHandles.Lookup lookup, Object target) {
        return register(target);
    }

    public Collection<EventListener> register(MethodHandles.Lookup lookup, Class<?> type) {
        return register(type);
    }

    /** 反注册。没有句柄，所以是空操作。 */
    public void unregister(Collection<EventListener> listeners) {
        CoverageReport.GLOBAL.stub("EventBusMigrationHelper.unregister",
                "没有句柄，空操作");
    }

    /** 总线名。 */
    public String name() {
        return group == null ? "forge" : group.name();
    }
}
