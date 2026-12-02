//! NeoForge 示例模组。
//!
//! 和 Forge 版本几乎一样，但注解和总线来自 `net.neoforged.*` ——
//! 两个加载器的 `IEventBus` 是**不同的类型**，兼容层用同一个实现类同时实现两者，
//! 这样引擎只维护一个分发器。
package com.example.neoforge;

import net.minecraft.core.BuiltInRegistries;
import net.minecraft.core.Registry;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.neoforged.bus.api.SubscribeEvent;
import net.neoforged.fml.common.Mod;
import net.neoforged.neoforge.common.NeoForge;
import net.neoforged.neoforge.event.server.ServerStartedEvent;
import net.neoforged.neoforge.event.server.ServerStartingEvent;

/** 演示：注册一个方块 + 用注解监听两个生命周期事件。 */
@Mod("neoforge_demo")
public class NeoForgeDemo {

    /** 模组运行日志。 */
    public static final StringBuilder LOG = new StringBuilder();

    public NeoForgeDemo() {
        Block ruby = new Block(BlockBehaviour.Properties.of().strength(3.0F, 6.0F));
        Registry.register(BuiltInRegistries.BLOCK, new ResourceLocation("neoforge_demo", "ruby_block"), ruby);
        LOG.append("neoforge:block=").append(ruby.defaultStateId()).append(';');
        NeoForge.EVENT_BUS.register(this);
    }

    @SubscribeEvent
    public void onServerStarting(ServerStartingEvent event) {
        LOG.append("neoforge:starting:").append(event.getServer().getVersion()).append(';');
    }

    @SubscribeEvent
    public void onServerStarted(ServerStartedEvent event) {
        LOG.append("neoforge:started;");
    }
}
