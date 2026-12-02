//! 三条事件通道。
//!
//! 三套加载器的事件 API 形态完全不同（Forge/NeoForge 用注解 + 总线，Fabric 用函数式回调），
//! 但引擎侧只关心「发生了什么」，所以做法是：**各自注册、统一扇出**。
package dev.alloy.compat.event;

/** 全局事件总线单例。 */
public final class EventBuses {

    /** Forge 通道（`MinecraftForge.EVENT_BUS`）。 */
    public static final SimpleEventBus FORGE = new SimpleEventBus("forge");
    /** NeoForge 通道（`NeoForge.EVENT_BUS`）。 */
    public static final SimpleEventBus NEOFORGE = new SimpleEventBus("neoforge");

    private EventBuses() {
    }

    /** 清空两条通道（测试用）。 */
    public static void reset() {
        FORGE.clear();
        NEOFORGE.clear();
    }
}
