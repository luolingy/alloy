//! 监听器句柄（兼容层实现）。
//!
//! 26.2 的 `EventBusMigrationHelper.register(...)` 返回 `Collection<EventListener>`，
//! 拿到句柄之后可以用 `unregister` 撤销。兼容层的注册是「一次性挂上去」，
//! 没有句柄概念，所以这里只作为返回值的元素类型存在。
package net.minecraftforge.eventbus.api.listener;

/** 一个已注册监听器的句柄。 */
public interface EventListener {

    /** 监听器所属的事件总线。 */
    String busName();
}
