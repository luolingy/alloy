//! Forge 的事件总线接口（兼容层实现）。
//!
//! 必须是 **interface**：模组字节码里是 `INVOKEINTERFACE`，写成 class 会 `VerifyError`。
package net.minecraftforge.eventbus.api;

/** 事件总线。 */
public interface IEventBus {

    /** 注册一个监听器宿主对象（扫描其 `@SubscribeEvent` 方法）。 */
    void register(Object target);

    /** 注销。 */
    void unregister(Object target);

    /** 投递事件，返回同一个事件对象。 */
    <T> T post(T event);

    /** 某个事件类型的监听器数量。 */
    int listenerCount(Class<?> eventType);
}
