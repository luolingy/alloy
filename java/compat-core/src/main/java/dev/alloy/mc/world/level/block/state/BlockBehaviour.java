//! 方块行为基类。
//!
//! 对应 `net.minecraft.world.level.block.state.BlockBehaviour`。
//! 原版里 `Block extends BlockBehaviour`，`Properties` 是它的嵌套类 —— 这里保持一致，
//! 因为模组写的是 `BlockBehaviour.Properties.of()`，嵌套层级错了就 `NoClassDefFoundError`。
package dev.alloy.mc.world.level.block.state;

/** 方块行为。 */
public class BlockBehaviour {

    /** 构造参数。 */
    public static class Properties {
        private float destroyTime = 1.0F;
        private float explosionResistance = 1.0F;
        private boolean noCollision;

        public static Properties of() {
            return new Properties();
        }

        public Properties strength(float hardness, float resistance) {
            this.destroyTime = hardness;
            this.explosionResistance = resistance;
            return this;
        }

        public Properties destroyTime(float v) {
            this.destroyTime = v;
            return this;
        }

        public Properties explosionResistance(float v) {
            this.explosionResistance = v;
            return this;
        }

        /** 原版拼写就是 `noCollission`（少一个 i），照抄，避免模组调用不到。 */
        public Properties noCollission() {
            this.noCollision = true;
            return this;
        }

        public Properties noOcclusion() {
            return this;
        }
    }

    private final Properties properties;

    public BlockBehaviour(Properties properties) {
        this.properties = properties;
    }

    /** 破坏耗时。 */
    public float getDestroyTime() {
        return properties.destroyTime;
    }

    /** 爆炸抗性。 */
    public float getExplosionResistance() {
        return properties.explosionResistance;
    }

    /** 是否有碰撞体积。 */
    public boolean hasCollision() {
        return !properties.noCollision;
    }
}
