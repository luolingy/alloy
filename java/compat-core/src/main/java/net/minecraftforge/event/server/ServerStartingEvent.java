//! 服务端启动中事件（Forge）。
package net.minecraftforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端正在启动（世界还没加载完）。 */
public class ServerStartingEvent {

    private final MinecraftServer server;

    public ServerStartingEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
