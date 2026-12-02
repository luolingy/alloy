//! Fabric 的函数式事件（兼容层实现）。
//!
//! Fabric 不用注解，而是「一个接口 + 一个注册表」：
//! `SERVER_STARTING.register(server -> ...)`。
//! 兼容层的做法是用 `java.lang.reflect.Proxy` 把「一组回调」聚合成一个实现对象，
//! 这样 `invoker()` 的返回值和真实 Fabric 完全一致。
package net.fabricmc.fabric.api.event;

import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;

/** 一组同类型回调。 */
public class Event<T> {

    private final Class<T> type;
    private final List<T> listeners = new CopyOnWriteArrayList<>();
    private final T invoker;

    public Event(Class<T> type) {
        this.type = type;
        this.invoker = type.cast(Proxy.newProxyInstance(
                type.getClassLoader(),
                new Class<?>[] {type},
                new FanOut()));
    }

    /** 聚合后的调用入口。 */
    public T invoker() {
        return invoker;
    }

    /** 注册一个回调。 */
    public void register(T listener) {
        if (listener == null) {
            throw new IllegalArgumentException("register(null)");
        }
        listeners.add(listener);
    }

    /** 已注册的回调数量。 */
    public int size() {
        return listeners.size();
    }

    /** 回调接口类型。 */
    public Class<T> type() {
        return type;
    }

    private final class FanOut implements InvocationHandler {
        @Override
        public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
            Object last = null;
            for (T listener : listeners) {
                last = method.invoke(listener, args);
            }
            // 非 void 方法返回最后一个回调的结果（对齐 Fabric 的数组聚合语义）
            return method.getReturnType() == void.class ? null : last;
        }
    }
}
