//! 服务端已停止事件（Forge）。
package net.minecraftforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端已停止。 */
public class ServerStoppedEvent {

    private final MinecraftServer server;

    public ServerStoppedEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
