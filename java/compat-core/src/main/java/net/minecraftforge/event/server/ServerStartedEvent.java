//! 服务端启动完成事件（Forge）。
package net.minecraftforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端启动完成（已经可以接受连接）。 */
public class ServerStartedEvent {

    private final MinecraftServer server;

    public ServerStartedEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
