//! `@SubscribeEvent`（Forge）。
//!
//! 保留策略必须是 **RUNTIME**，否则事件总线扫不到，监听器会静默失效。
package net.minecraftforge.eventbus.api;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

/** 标记一个事件监听方法。 */
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.METHOD)
public @interface SubscribeEvent {

    /** 优先级，数值小的先执行。 */
    EventPriority priority() default EventPriority.NORMAL;

    /** 收到事件后是否取消（对齐 Forge 语义，兼容层暂不实现）。 */
    boolean receiveCanceled() default false;
}
