//! 未实现的 API 异常。
//!
//! 兼容层刻意**不**做「返回默认值」的兜底：那样模组看起来跑通了，
//! 实际行为是错的，排查成本远高于直接炸。
package dev.alloy.compat;

/** 调用到未实现的 Minecraft API 时抛出。 */
public class UnsupportedApiException extends UnsupportedOperationException {

    private static final long serialVersionUID = 1L;

    private final String api;

    public UnsupportedApiException(String api) {
        super("Alloy 兼容层尚未实现：" + api
                + "（已登记到覆盖度报告，见 CoverageReport.GLOBAL）");
        this.api = api;
        CoverageReport.GLOBAL.record(api);
    }

    public UnsupportedApiException(String api, String hint) {
        super("Alloy 兼容层尚未实现：" + api + "（" + hint + "）");
        this.api = api;
        CoverageReport.GLOBAL.record(api);
    }

    /** 未实现的 API 标识（形如 `Block#getExplosionResistance`）。 */
    public String api() {
        return api;
    }
}
