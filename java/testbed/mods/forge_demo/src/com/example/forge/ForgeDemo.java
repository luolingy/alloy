//! Forge 示例模组。
//!
//! 走的是 Forge 的经典形态：`@Mod` 入口 + `MinecraftForge.EVENT_BUS.register(this)`
//! + `@SubscribeEvent` 方法。注解能否被扫描到，是这个模组存在的意义 ——
//! 早期版本注解没重映射，JVM 静默丢弃，事件永远不触发。
package com.example.forge;

import net.minecraft.core.BuiltInRegistries;
import net.minecraft.core.Registry;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraftforge.common.MinecraftForge;
import net.minecraftforge.event.server.ServerStartedEvent;
import net.minecraftforge.event.server.ServerStartingEvent;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import net.minecraftforge.fml.common.Mod;

/** 演示：注册一个方块 + 用注解监听两个生命周期事件。 */
@Mod("forge_demo")
public class ForgeDemo {

    /** 模组运行日志。 */
    public static final StringBuilder LOG = new StringBuilder();

    public ForgeDemo() {
        Block ruby = new Block(BlockBehaviour.Properties.of().strength(3.0F, 6.0F));
        Registry.register(BuiltInRegistries.BLOCK, new ResourceLocation("forge_demo", "ruby_block"), ruby);
        LOG.append("forge:block=").append(ruby.defaultStateId()).append(';');
        MinecraftForge.EVENT_BUS.register(this);
    }

    @SubscribeEvent
    public void onServerStarting(ServerStartingEvent event) {
        LOG.append("forge:starting:").append(event.getServer().getVersion()).append(';');
    }

    @SubscribeEvent
    public void onServerStarted(ServerStartedEvent event) {
        LOG.append("forge:started;");
    }
}
