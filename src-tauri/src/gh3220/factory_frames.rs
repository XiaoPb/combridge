//! GH3220 产测原始帧采集（S5）。
//!
//! 把 `Gh3220Record` 累积成 `gh3036::factory_compute::CollectedFrames`，
//! 从而**直接复用 GH3036 的算法**（噪声 uV、CTR nA/mA、LED 电流解码），
//! 保证两个芯片的产测数值口径完全一致。
//!
//! 字段映射：
//!
//! | CollectedFrames | GH3220 来源 |
//! |---|---|
//! | `rawdata[ch]` | `record.raw[ch]`（u32 → i32）|
//! | `ipd_pa[ch]` | `record.algo` 里的 IPD 项（若有），否则留空走 raw 回退 |
//! | `led_drv0[ch]` / `led_drv1[ch]` | `record.agc[ch]` 的 `[15:8]` / `[23:16]` |
//! | `led_drv_fs[ch]` | 满量程编码，见 `DRV_FULL_SCALE_MA` |
//! | `frame_cnts` | `record.frame_id` |
//! | `timestamps` | `record.ts_ms` |
//!
//! ### 关于 `led_drv_fs` 的编码
//!
//! `gh3036::factory_compute::led_current_sum_ma` 的算法是：
//!
//! ```text
//! (10 * drv * fs / 255) / 10
//! ```
//!
//! `fs` 是驱动上报的**满量程编码**（`u8`）。GH3036 由固件在
//! `GhFuncFrame.led_drv_fs` 里上报；GH3220 的 UProtocol **不携带**该字段，
//! 只能填编码满量程 `255`。详见 [`DRV_FULL_SCALE_CODE`] 的说明 ——
//! GH3220 的产测电流判定依赖 YAML 里显式配置的 `led_current_ma`。
//!
//! 只采集**指定功能**的记录，其它功能的混入会让通道数跳变。

use gh_uprotocol::agc::AgcInfo;

use crate::gh3036::factory_compute::CollectedFrames;

use super::types::Gh3220Record;

/// GH3220 驱动满量程编码（传给 `gh3036::factory_compute` 的 `led_drv_fs`）
///
/// `led_current_sum_ma(drv0, drv1, fs)` 的公式是 `(10*drv*fs/255)/10`，
/// `fs` 是驱动上报的**满量程编码**（`u8`），不是物理 mA 值：
///
/// - GH3036 固件在 `GhFuncFrame.led_drv_fs` 里上报该编码，`255` 表示满量程。
/// - GH3220 的协议（`gh_uprotocol`）**不携带**这个字段，只能按厂商定义的
///   满量程推算：`agc::DRV_FULL_SCALE_MA = 200`，`drv=255` 即 200 mA。
///
/// 要让 `(10*255*fs/255)/10 == 200`，`fs` 必须为 **2000**。但 `fs` 是 `u8`
/// 装不下，这也说明 GH3036 的 `fs` 编码与其物理满量程之间存在芯片差异。
///
/// **处置**：GH3220 无法从协议里拿到真实 `fs`，因此这里填 `255`（编码满量程），
/// 让 `led_current_sum_ma` 退化为 `drv mA` 的**相对值**：`drv=255` → 255，
/// 即 "满刻度的 1/1000"，不代表物理 mA。
///
/// 这不影响产测判定：
/// - `lpctr/lplctr` 的 `choose_led_current` 对 GH3220 是 `configured.or(decoded)`，
///   即**优先用 YAML 里配置的 `led_current_ma`**，本常量算出的值只在未配置时兜底。
/// - 产测配置里 `led_current_ma: 20.0` 已显式给出。
///
/// 若要得到真实 mA，需要从固件侧补上 `led_drv_fs` 上报（协议侧改动），
/// 或在 YAML 里始终给出 `led_current_ma`（当前已这样做）。
pub const DRV_FULL_SCALE_CODE: u8 = 255;

/// 一次采集窗口的原始帧收集器
#[derive(Debug)]
pub struct FrameCollector {
    function_id: Option<u8>,
    frames: CollectedFrames,
    records: usize,
}

impl FrameCollector {
    /// `function_id = None` 表示收所有功能的记录
    pub fn new(function_id: Option<u8>) -> Self {
        Self {
            function_id,
            frames: CollectedFrames::default(),
            records: 0,
        }
    }

    pub fn record_count(&self) -> usize {
        self.records
    }

    /// 喂一条记录
    pub fn feed(&mut self, rec: &Gh3220Record) {
        if let Some(expected) = self.function_id {
            if rec.function_id != expected {
                return;
            }
        }

        let channels = rec.raw.len().max(rec.agc.len()).max(rec.algo.len());
        if channels == 0 {
            return;
        }

        while self.frames.rawdata.len() < channels {
            self.frames.rawdata.push(Vec::new());
            self.frames.ipd_pa.push(Vec::new());
            self.frames.led_drv0.push(Vec::new());
            self.frames.led_drv1.push(Vec::new());
            self.frames.led_drv_fs.push(Vec::new());
        }
        self.frames.channel_count = self.frames.channel_count.max(channels);

        for ch in 0..channels {
            if let Some(raw) = rec.raw.get(ch) {
                // GH3220 原始数据是 u32，算法按 i32 处理（与 GH3036 的 rawdata 一致）
                self.frames.rawdata[ch].push(*raw as i32);
            }

            if let Some(agc) = rec.agc.get(ch) {
                let info = AgcInfo::parse(*agc);
                self.frames.led_drv0[ch].push(info.drv0_raw);
                self.frames.led_drv1[ch].push(info.drv1_raw);
                // UProtocol 不携带 led_drv_fs，填编码满量程（详见 DRV_FULL_SCALE_CODE）
                self.frames.led_drv_fs[ch].push(DRV_FULL_SCALE_CODE);
            }

            // ALGO 里的 IPD（若芯片上报）：按通道索引取，缺失留空，
            // `calculate_ipd_na` 会在 ipd_pa 不足时自动回退到 raw
            if let Some(ipd) = rec.algo.iter().find(|(idx, _)| *idx as usize == ch) {
                self.frames.ipd_pa[ch].push(ipd.1);
            }
        }

        self.frames.frame_cnts.push(rec.frame_id as u32);
        self.frames.timestamps.push(rec.ts_ms);
        self.records += 1;
    }

    /// 取出累积的帧（消费）
    pub fn finish(self) -> CollectedFrames {
        self.frames
    }

    /// 预览（不消费）
    pub fn snapshot(&self) -> CollectedFrames {
        self.frames.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agc_word(gain: u8, drv0: u8, drv1: u8) -> u32 {
        (drv1 as u32) << 16 | (drv0 as u32) << 8 | gain as u32
    }

    fn record(function_id: u8, frame_id: u8, raw: Vec<u32>, agc: Vec<u32>, algo: Vec<(u8, i32)>) -> Gh3220Record {
        Gh3220Record {
            function_id,
            frame_id,
            raw,
            agc,
            gs: None,
            gyro: None,
            cap: None,
            temp: None,
            flags: [0; 5],
            algo,
            ts_ms: u64::from(frame_id) * 10,
        }
    }

    #[test]
    fn collects_raw_per_channel() {
        let mut collector = FrameCollector::new(Some(1));
        collector.feed(&record(1, 1, vec![100, 200], vec![], vec![]));
        collector.feed(&record(1, 2, vec![110, 210], vec![], vec![]));

        let frames = collector.finish();
        assert_eq!(frames.channel_count, 2);
        assert_eq!(frames.rawdata[0], vec![100, 110]);
        assert_eq!(frames.rawdata[1], vec![200, 210]);
        assert_eq!(frames.frame_cnts, vec![1, 2]);
    }

    #[test]
    fn filters_other_functions() {
        let mut collector = FrameCollector::new(Some(1));
        collector.feed(&record(1, 1, vec![10], vec![], vec![]));
        collector.feed(&record(2, 2, vec![99], vec![], vec![]));
        collector.feed(&record(1, 3, vec![11], vec![], vec![]));

        let frames = collector.finish();
        assert_eq!(frames.rawdata[0], vec![10, 11], "其它功能的记录必须被忽略");
        assert_eq!(collector_records(&frames), 2);
    }

    fn collector_records(frames: &CollectedFrames) -> usize {
        frames.frame_cnts.len()
    }

    #[test]
    fn decodes_agc_into_led_drivers() {
        let mut collector = FrameCollector::new(Some(1));
        collector.feed(&record(1, 1, vec![1], vec![agc_word(8, 10, 20)], vec![]));

        let frames = collector.finish();
        assert_eq!(frames.led_drv0[0], vec![10]);
        assert_eq!(frames.led_drv1[0], vec![20]);
        assert_eq!(frames.led_drv_fs[0], vec![255], "满量程固定 255");
    }

    #[test]
    fn algo_ipd_is_captured_per_channel() {
        let mut collector = FrameCollector::new(Some(1));
        collector.feed(&record(1, 1, vec![1, 2], vec![], vec![(0, 500), (1, 600)]));

        let frames = collector.finish();
        assert_eq!(frames.ipd_pa[0], vec![500]);
        assert_eq!(frames.ipd_pa[1], vec![600]);
    }

    #[test]
    fn missing_algo_leaves_ipd_empty_for_raw_fallback() {
        let mut collector = FrameCollector::new(Some(1));
        collector.feed(&record(1, 1, vec![7], vec![], vec![]));

        let frames = collector.finish();
        assert!(frames.ipd_pa[0].is_empty(), "缺 IPD 时应留空，由算法回退到 raw");
        assert_eq!(frames.rawdata[0], vec![7]);
    }

    #[test]
    fn none_function_id_accepts_everything() {
        let mut collector = FrameCollector::new(None);
        collector.feed(&record(1, 1, vec![1], vec![], vec![]));
        collector.feed(&record(2, 2, vec![2], vec![], vec![]));
        assert_eq!(collector.record_count(), 2);
    }

    #[test]
    fn empty_records_are_ignored() {
        let mut collector = FrameCollector::new(None);
        collector.feed(&record(1, 1, vec![], vec![], vec![]));
        assert_eq!(collector.record_count(), 0);
        let frames = collector.finish();
        assert_eq!(frames.channel_count, 0);
    }

    #[test]
    fn channel_count_grows_to_widest_record() {
        let mut collector = FrameCollector::new(None);
        collector.feed(&record(1, 1, vec![1], vec![], vec![]));
        collector.feed(&record(1, 2, vec![1, 2, 3], vec![], vec![]));
        let frames = collector.finish();
        assert_eq!(frames.channel_count, 3);
        // 早期窄记录对应通道不会凭空补值
        assert_eq!(frames.rawdata[2].len(), 1);
    }
}
