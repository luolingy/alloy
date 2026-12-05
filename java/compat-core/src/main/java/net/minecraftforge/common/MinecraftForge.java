//! Forge 的全局入口（兼容层实现）。
package net.minecraftforge.common;

import dev.alloy.compat.event.EventBuses;
import net.minecraftforge.eventbus.api.bus.BusGroup;

/** 对齐 `MinecraftForge.EVENT_BUS`。 */
public final class MinecraftForge {

    /**
     * 全局事件总线。
     *
     * <p>26.2 起类型是 {@link EventBusMigrationHelper}，不再是 `IEventBus`。
     * 字段类型必须跟着改：模组字节码里的 `getstatic` 带完整描述符，
     * 类型对不上直接 `NoSuchFieldError`（Chunky 就是这样暴露的）。
     */
    public static final EventBusMigrationHelper EVENT_BUS =
            new EventBusMigrationHelper(new BusGroup() {
                @Override
                public String name() {
                    return EventBuses.FORGE.name();
                }
            });

    private MinecraftForge() {
    }
}
