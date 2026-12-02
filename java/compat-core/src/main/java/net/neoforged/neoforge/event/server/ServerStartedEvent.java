//! 服务端启动完成事件（NeoForge）。
package net.neoforged.neoforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端启动完成。 */
public class ServerStartedEvent {

    private final MinecraftServer server;

    public ServerStartedEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
