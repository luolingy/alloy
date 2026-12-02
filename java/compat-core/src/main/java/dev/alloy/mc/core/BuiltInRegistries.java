//! 内置注册表。
//!
//! 方块注册表的数字 id 必须与 Rust 侧一致：官方 26.2 有 32366 个方块状态（`0..32365`），
//! 模组方块从 32366 起。这个下界来自 {@code GeneratedBlocks.STATE_COUNT}，
//! 而 `GeneratedBlocks` 又是由 `tools/mcdata/gen-blocks.mjs` 从 Rust 侧派生的 —— 三方同源。
package dev.alloy.mc.core;

import dev.alloy.compat.NativeBridge;
import dev.alloy.mc.blocks.GeneratedBlocks;
import dev.alloy.mc.resources.ResourceLocation;
import dev.alloy.mc.world.level.block.Block;

/** 对齐 `BuiltInRegistries`。 */
public final class BuiltInRegistries {

    /** 方块注册表（id 从官方状态数之后开始）。 */
    public static final Registry<Block> BLOCK = new BlockRegistry();

    private BuiltInRegistries() {
    }

    /** 方块注册表：id 交给 Rust 侧分配，保证两端一致。 */
    private static final class BlockRegistry extends Registry<Block> {
        BlockRegistry() {
            super("block");
        }

        @Override
        protected int allocateId(ResourceLocation id, Block value) {
            int stateId = NativeBridge.registerBlock(id.getNamespace(), id.getPath());
            value.bind(id, stateId);
            return stateId;
        }
    }

    /** 官方状态数的便捷访问。 */
    public static int officialStateCount() {
        return GeneratedBlocks.STATE_COUNT;
    }
}
