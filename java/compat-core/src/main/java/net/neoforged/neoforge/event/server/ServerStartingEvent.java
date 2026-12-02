//! 服务端启动中事件（NeoForge）。
package net.neoforged.neoforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端正在启动。 */
public class ServerStartingEvent {

    private final MinecraftServer server;

    public ServerStartingEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
