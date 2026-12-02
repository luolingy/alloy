//! Fabric 的模组初始化接口（兼容层实现）。
package net.fabricmc.api;

/** 模组初始化入口。 */
public interface ModInitializer {

    /** 模组加载时调用一次。 */
    void onInitialize();
}
