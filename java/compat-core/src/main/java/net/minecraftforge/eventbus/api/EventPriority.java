//! 监听器优先级（Forge）。
package net.minecraftforge.eventbus.api;

/** 顺序即优先级：ordinal 越小越先执行。 */
public enum EventPriority {
    LOWEST,
    LOW,
    NORMAL,
    HIGH,
    HIGHEST
}
