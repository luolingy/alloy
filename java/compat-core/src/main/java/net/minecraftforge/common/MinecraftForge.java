//! Forge 的全局入口（兼容层实现）。
package net.minecraftforge.common;

import dev.alloy.compat.event.EventBuses;
import net.minecraftforge.eventbus.api.IEventBus;

/** 对齐 `MinecraftForge.EVENT_BUS`。 */
public final class MinecraftForge {

    /** 全局事件总线。 */
    public static final IEventBus EVENT_BUS = EventBuses.FORGE;

    private MinecraftForge() {
    }
}
