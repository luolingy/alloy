//! Fabric 的服务端生命周期事件（兼容层实现）。
package net.fabricmc.fabric.api.event.lifecycle.v1;

import dev.alloy.mc.server.MinecraftServer;
import net.fabricmc.fabric.api.event.Event;

/** 对齐 `ServerLifecycleEvents`。 */
public final class ServerLifecycleEvents {

    /** 服务端正在启动。 */
    public static final Event<ServerStarting> SERVER_STARTING = new Event<>(ServerStarting.class);
    /** 服务端启动完成。 */
    public static final Event<ServerStarted> SERVER_STARTED = new Event<>(ServerStarted.class);

    private ServerLifecycleEvents() {
    }

    /** 启动中回调。 */
    @FunctionalInterface
    public interface ServerStarting {
        void onServerStarting(MinecraftServer server);
    }

    /** 启动完成回调。 */
    @FunctionalInterface
    public interface ServerStarted {
        void onServerStarted(MinecraftServer server);
    }
}
