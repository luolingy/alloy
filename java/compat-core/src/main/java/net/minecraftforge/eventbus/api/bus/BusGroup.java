//! Forge 6.x 事件总线分组（兼容层实现）。
//!
//! 26.2 的 Forge 把 `EVENT_BUS` 从 `IEventBus` 换成了 `EventBusMigrationHelper`，
//! 后者的构造器吃一个 `BusGroup`。真实实现里 group 管着一批监听器，
//! 兼容层只有一条全局通道，所以这里只保留类型和名字，不做分组隔离。
package net.minecraftforge.eventbus.api.bus;

/** 事件总线分组。 */
public interface BusGroup {

    /** 分组名。 */
    String name();
}
