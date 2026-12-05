//! 服务端正在停止事件（Forge）。
package net.minecraftforge.event.server;

import dev.alloy.mc.server.MinecraftServer;

/** 服务端正在停止（还有机会做收尾）。 */
public class ServerStoppingEvent {

    private final MinecraftServer server;

    public ServerStoppingEvent(MinecraftServer server) {
        this.server = server;
    }

    public MinecraftServer getServer() {
        return server;
    }
}
