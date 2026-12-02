//! 引擎侧的服务端对象。
//!
//! 对应 `net.minecraft.server.MinecraftServer`。模组从事件里拿到的就是这个。
package dev.alloy.mc.server;

import java.util.Collections;
import java.util.List;

/** 服务端实例。 */
public class MinecraftServer {

    private final String version;
    private final List<String> modIds;
    private volatile boolean running;

    public MinecraftServer(String version, List<String> modIds) {
        this.version = version;
        this.modIds = Collections.unmodifiableList(modIds);
    }

    /** 游戏版本（对齐 `SharedConstants.getCurrentVersion().getName()`）。 */
    public String getVersion() {
        return version;
    }

    /** 同 {@link #getVersion()}，某些模组用这个名字。 */
    public String getServerVersion() {
        return version;
    }

    /** 已加载的模组 id。 */
    public List<String> getModIds() {
        return modIds;
    }

    /** 是否正在运行。 */
    public boolean isRunning() {
        return running;
    }

    /** 引擎内部用。 */
    public void setRunning(boolean running) {
        this.running = running;
    }

    @Override
    public String toString() {
        return "MinecraftServer[" + version + ", mods=" + modIds + "]";
    }
}
