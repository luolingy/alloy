//! 覆盖度报告。
//!
//! 设计约束（TASK.md §3 第 1 条）：不追求全量 API 仿真。
//! 未实现的 API 必须抛 {@link UnsupportedApiException} 并登记到这里，
//! **不许静默返回 null / 0** —— 静默失败会让模组作者查一整天。
package dev.alloy.compat;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;

/** 全局覆盖度统计。 */
public final class CoverageReport {

    /** 全局单例。 */
    public static final CoverageReport GLOBAL = new CoverageReport();

    private final Map<String, AtomicLong> hits = new ConcurrentHashMap<>();
    private final Map<String, String> stubs = new ConcurrentHashMap<>();

    private CoverageReport() {
    }

    /** 记一次「被调用但没实现」。 */
    public void record(String api) {
        hits.computeIfAbsent(api, k -> new AtomicLong()).incrementAndGet();
    }

    /** 登记一个已实现但只做了最小行为的桩（例如只存值、不触发副作用）。 */
    public void stub(String api, String note) {
        stubs.put(api, note);
    }

    /** 是否一切都在已实现范围内。 */
    public boolean isClean() {
        return hits.isEmpty();
    }

    /** 未实现调用总数。 */
    public long totalMisses() {
        long sum = 0;
        for (AtomicLong v : hits.values()) {
            sum += v.get();
        }
        return sum;
    }

    /** 渲染成人类可读的报告。 */
    public String render() {
        StringBuilder sb = new StringBuilder();
        sb.append("覆盖度报告：未实现 API ").append(hits.size())
                .append(" 个，累计命中 ").append(totalMisses()).append(" 次\n");
        List<Map.Entry<String, AtomicLong>> list = new ArrayList<>(hits.entrySet());
        list.sort(Comparator.comparingLong((Map.Entry<String, AtomicLong> e) -> -e.getValue().get())
                .thenComparing(Map.Entry::getKey));
        for (Map.Entry<String, AtomicLong> e : list) {
            sb.append("  ! ").append(e.getKey()).append(" × ").append(e.getValue().get()).append('\n');
        }
        if (!stubs.isEmpty()) {
            sb.append("最小实现（stub）：").append(stubs.size()).append(" 个\n");
            List<String> keys = new ArrayList<>(stubs.keySet());
            keys.sort(String::compareTo);
            for (String k : keys) {
                sb.append("  ~ ").append(k).append("：").append(stubs.get(k)).append('\n');
            }
        }
        return sb.toString();
    }

    /** 清空（测试用）。 */
    public void reset() {
        hits.clear();
        stubs.clear();
    }
}
