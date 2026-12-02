//! Fabric 示例模组。
//!
//! 这份源码是**按原版包名**写的（`net.minecraft.*` / `net.fabricmc.*`），
//! 编译期用的是「从引擎反推出的桩 jar」，运行期由兼容层把 `net/minecraft/**`
//! 重映射成 `dev/alloy/mc/**`。整个链路和真实 Fabric 模组一致。
package com.example.fabric;

import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.event.lifecycle.v1.ServerLifecycleEvents;
import net.minecraft.core.BuiltInRegistries;
import net.minecraft.core.Registry;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.MinecraftServer;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockBehaviour;

/** 演示：注册一个方块 + 监听两个生命周期事件。 */
public class DemoFabric implements ModInitializer {

    /** 模组运行日志（TestMain 通过反射读取，验证回调真的跑了）。 */
    public static final StringBuilder LOG = new StringBuilder();

    @Override
    public void onInitialize() {
        Block ruby = new Block(BlockBehaviour.Properties.of().strength(3.0F, 6.0F));
        Registry.register(BuiltInRegistries.BLOCK, new ResourceLocation("demo_fabric", "ruby_block"), ruby);
        LOG.append("fabric:block=").append(ruby.defaultStateId()).append(';');

        ServerLifecycleEvents.SERVER_STARTING.register(server -> onStarting(server));
        ServerLifecycleEvents.SERVER_STARTED.register(server -> LOG.append("fabric:started;"));
    }

    private void onStarting(MinecraftServer server) {
        LOG.append("fabric:starting:").append(server.getVersion()).append(';');
    }
}
