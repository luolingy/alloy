//! 引擎侧的方块基类。
//!
//! 对应 `net.minecraft.world.level.block.Block`（模组引用会在加载时被重映射到这里）。
//!
//! 语义按「子集仿真」处理：真正参与世界生成的只有状态 id 和不透光度，
//! 其余行为（放置回调、红石、掉落物）走 {@link dev.alloy.compat.UnsupportedApiException}。
package dev.alloy.mc.world.level.block;

import dev.alloy.compat.UnsupportedApiException;
import dev.alloy.mc.resources.ResourceLocation;
import dev.alloy.mc.world.level.block.state.BlockBehaviour;

/** 一种方块。 */
public class Block extends BlockBehaviour {

    private ResourceLocation id;
    /** 方块状态 id（默认状态的注册表下标）。 */
    private int defaultStateId = -1;

    public Block(BlockBehaviour.Properties properties) {
        super(properties);
    }

    /** 注册表名（注册后才有值）。 */
    public ResourceLocation id() {
        return id;
    }

    /** 默认方块状态 id（注册后才有值）。 */
    public int defaultStateId() {
        return defaultStateId;
    }

    /** 引擎内部用：注册时回填名字与状态 id。 */
    public void bind(ResourceLocation id, int stateId) {
        this.id = id;
        this.defaultStateId = stateId;
    }

    /** 方块的不透光度（0 = 透明）。光照引擎用。 */
    public int getLightBlock() {
        return hasCollision() ? 15 : 0;
    }

    /**
     * 方块被放置时的回调。
     *
     * <p>26.2 里签名带 `BlockPlaceContext`，兼容层还没接这个事件，
     * 按约束**显式抛出**而不是静默返回。
     */
    public void onPlace(Object context) {
        throw new UnsupportedApiException("Block#onPlace(BlockPlaceContext)",
                "方块放置回调尚未接入引擎事件");
    }

    @Override
    public String toString() {
        return "Block[" + (id == null ? "<未注册>" : id.toString()) + ", state=" + defaultStateId + "]";
    }
}
