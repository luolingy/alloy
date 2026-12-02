//! NeoForge 的事件总线接口（兼容层实现）。
//!
//! 和 Forge 是**两个不同的类型**，但形状一致 —— 同一个实现类可以同时实现两者，
//! 这样引擎只需要维护一个分发器，两套 API 各自注册即可。
package net.neoforged.bus.api;

/** 事件总线。 */
public interface IEventBus {

    void register(Object target);

    void unregister(Object target);

    <T> T post(T event);

    int listenerCount(Class<?> eventType);
}
