//! 事件扇出：把引擎侧的一个动作，广播给三套加载器的事件 API。
//!
//! 这是整个兼容层的「汇流排」：引擎只调用 `fireServerStarting(server)`，
//! 三套 API 各自的通知方式由这里负责。
package dev.alloy.compat.event;

import dev.alloy.mc.server.MinecraftServer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;

/** 引擎事件 → 加载器事件的桥。 */
public final class EventBridge {

    private EventBridge() {
    }

    /** 服务端正在启动。 */
    public static void fireServerStarting(MinecraftServer server) {
        EventBuses.FORGE.post(new net.minecraftforge.event.server.ServerStartingEvent(server));
        EventBuses.NEOFORGE.post(new net.neoforged.neoforge.event.server.ServerStartingEvent(server));
        ServerLifecycleEvents.SERVER_STARTING.invoker().onServerStarting(server);
    }

    /** 服务端启动完成。 */
    public static void fireServerStarted(MinecraftServer server) {
        EventBuses.FORGE.post(new net.minecraftforge.event.server.ServerStartedEvent(server));
        EventBuses.NEOFORGE.post(new net.neoforged.neoforge.event.server.ServerStartedEvent(server));
        ServerLifecycleEvents.SERVER_STARTED.invoker().onServerStarted(server);
    }

    /** 三条通道合计的监听器数量（用来验证「三套 API 都真的注册上了」）。 */
    public static int countListeners() {
        return EventBuses.FORGE.totalListeners()
                + EventBuses.NEOFORGE.totalListeners()
                + ServerLifecycleEvents.SERVER_STARTING.size()
                + ServerLifecycleEvents.SERVER_STARTED.size();
    }

    /** 各通道的监听器明细（调试用）。 */
    public static String describe() {
        StringBuilder sb = new StringBuilder();
        sb.append("forge    : ").append(EventBuses.FORGE.totalListeners()).append('\n');
        for (String s : EventBuses.FORGE.describeListeners()) {
            sb.append("           - ").append(s).append('\n');
        }
        sb.append("neoforge : ").append(EventBuses.NEOFORGE.totalListeners()).append('\n');
        for (String s : EventBuses.NEOFORGE.describeListeners()) {
            sb.append("           - ").append(s).append('\n');
        }
        sb.append("fabric   : ")
                .append(ServerLifecycleEvents.SERVER_STARTING.size()
                        + ServerLifecycleEvents.SERVER_STARTED.size())
                .append('\n');
        return sb.toString();
    }
}
