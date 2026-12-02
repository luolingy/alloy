//! 事件总线（三套加载器共用一套实现）。
//!
//! `net.minecraftforge.eventbus.api.IEventBus` / `net.neoforged.bus.api.IEventBus`
//! 都声明成 **interface** —— 这一点不能错：模组字节码里是 `INVOKEINTERFACE`，
//! 如果引擎侧把它写成 class，加载时直接 `VerifyError`（TASK.md §9 踩过的坑）。
package dev.alloy.compat.event;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * 一个按事件类型分发的同步事件总线。
 *
 * <p>监听器发现规则对齐 Forge/NeoForge：扫描目标对象的**整条继承链**，
 * 找带 `@SubscribeEvent` 注解的方法（按注解的**简单名**识别，
 * 因为两个加载器的注解是不同的类型）。
 */
public final class SimpleEventBus
        implements net.minecraftforge.eventbus.api.IEventBus,
                   net.neoforged.bus.api.IEventBus {

    /** 一个已注册的监听器。 */
    static final class Listener {
        final Object target;
        final Method method;
        final Class<?> eventType;
        final int priority;

        Listener(Object target, Method method, Class<?> eventType, int priority) {
            this.target = target;
            this.method = method;
            this.eventType = eventType;
            this.priority = priority;
        }
    }

    private final String name;
    private final Map<Class<?>, List<Listener>> byType = new ConcurrentHashMap<>();
    private final Map<Object, List<Listener>> byTarget = new IdentityHashMap<>();
    private long posted;

    public SimpleEventBus(String name) {
        this.name = name;
    }

    public String name() {
        return name;
    }

    @Override
    public void register(Object target) {
        if (target == null) {
            throw new IllegalArgumentException("register(null)");
        }
        List<Listener> found = new ArrayList<>();
        for (Class<?> c = target.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            for (Method m : c.getDeclaredMethods()) {
                if (!isSubscriber(m)) {
                    continue;
                }
                if (m.getParameterCount() != 1) {
                    throw new IllegalArgumentException(
                            "@SubscribeEvent 方法必须只有一个参数：" + c.getName() + "#" + m.getName());
                }
                m.setAccessible(true);
                found.add(new Listener(target, m, m.getParameterTypes()[0], priorityOf(m)));
            }
        }
        if (found.isEmpty()) {
            // 对齐 Forge：注册一个没有任何监听器的对象不报错，只是什么都没发生。
            return;
        }
        synchronized (byTarget) {
            byTarget.put(target, found);
        }
        for (Listener l : found) {
            byType.computeIfAbsent(l.eventType, k -> new CopyOnWriteArrayList<>()).add(l);
        }
    }

    @Override
    public void unregister(Object target) {
        List<Listener> removed;
        synchronized (byTarget) {
            removed = byTarget.remove(target);
        }
        if (removed == null) {
            return;
        }
        for (Listener l : removed) {
            List<Listener> list = byType.get(l.eventType);
            if (list != null) {
                list.remove(l);
            }
        }
    }

    @Override
    public <T> T post(T event) {
        if (event == null) {
            throw new IllegalArgumentException("post(null)");
        }
        posted++;
        List<Listener> matched = new ArrayList<>();
        for (Map.Entry<Class<?>, List<Listener>> e : byType.entrySet()) {
            if (e.getKey().isAssignableFrom(event.getClass())) {
                matched.addAll(e.getValue());
            }
        }
        if (matched.isEmpty()) {
            return event;
        }
        // 优先级数值小的先跑（LOWEST = 0 … HIGHEST = 4），同级保持注册顺序
        matched.sort((a, b) -> Integer.compare(a.priority, b.priority));
        for (Listener l : matched) {
            try {
                l.method.invoke(l.target, event);
            } catch (java.lang.reflect.InvocationTargetException ex) {
                Throwable cause = ex.getCause() == null ? ex : ex.getCause();
                if (cause instanceof RuntimeException) {
                    throw (RuntimeException) cause;
                }
                if (cause instanceof Error) {
                    throw (Error) cause;
                }
                throw new RuntimeException("监听器抛异常：" + l.target.getClass().getName()
                        + "#" + l.method.getName(), cause);
            } catch (IllegalAccessException ex) {
                throw new IllegalStateException("监听器不可访问：" + l.method, ex);
            }
        }
        return event;
    }

    @Override
    public int listenerCount(Class<?> eventType) {
        int n = 0;
        for (Map.Entry<Class<?>, List<Listener>> e : byType.entrySet()) {
            if (eventType.isAssignableFrom(e.getKey()) || e.getKey().isAssignableFrom(eventType)) {
                n += e.getValue().size();
            }
        }
        return n;
    }

    /** 注册过的监听器总数。 */
    public int totalListeners() {
        int n = 0;
        for (List<Listener> l : byType.values()) {
            n += l.size();
        }
        return n;
    }

    /** 已 post 的事件数。 */
    public long postedCount() {
        return posted;
    }

    /** 清空所有监听器（测试用）。 */
    public void clear() {
        byType.clear();
        synchronized (byTarget) {
            byTarget.clear();
        }
        posted = 0;
    }

    /** 所有已注册的监听器（只读视图，调试用）。 */
    public List<String> describeListeners() {
        List<String> out = new ArrayList<>();
        for (List<Listener> list : byType.values()) {
            for (Listener l : list) {
                out.add(l.target.getClass().getSimpleName() + "#" + l.method.getName()
                        + "(" + l.eventType.getSimpleName() + ")");
            }
        }
        Collections.sort(out);
        return out;
    }

    private static boolean isSubscriber(Method m) {
        for (java.lang.annotation.Annotation a : m.getAnnotations()) {
            if (a.annotationType().getSimpleName().equals("SubscribeEvent")) {
                return true;
            }
        }
        return false;
    }

    private static int priorityOf(Method m) {
        for (java.lang.annotation.Annotation a : m.getAnnotations()) {
            if (!a.annotationType().getSimpleName().equals("SubscribeEvent")) {
                continue;
            }
            try {
                Method p = a.annotationType().getMethod("priority");
                Object v = p.invoke(a);
                if (v instanceof Enum) {
                    return ((Enum<?>) v).ordinal();
                }
                if (v instanceof Integer) {
                    return (Integer) v;
                }
            } catch (ReflectiveOperationException ignored) {
                // 没有 priority 属性 → 默认 NORMAL
            }
        }
        return 2; // NORMAL
    }
}
