//! NeoForge 的全局入口（兼容层实现）。
package net.neoforged.neoforge.common;

import dev.alloy.compat.event.EventBuses;
import net.neoforged.bus.api.IEventBus;

/** 对齐 `NeoForge.EVENT_BUS`。 */
public final class NeoForge {

    /** 全局事件总线。 */
    public static final IEventBus EVENT_BUS = EventBuses.NEOFORGE;

    private NeoForge() {
    }
}
