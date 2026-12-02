//! GH3220 产测采集器（计划 G4-S2）。
//!
//! 在给定的时间窗口内收集某个功能的记录，并按「通道/字段」聚合出用于判定的
//! 统计量。与 GH3036 的 `factory_compute` 语义对齐（宿主侧统计），但数据源是
//! GH3220 的 `Gh3220Record`。
//!
//! 设计要点：
//! - `skip_ms` 丢弃启动瞬态（调光/AGC 收敛阶段）
//! - `min_samples` 不足时**不判合格**（由上层报 `INSUFFICIENT_SAMPLES`）
//! - AGC 字段用 `gh_uprotocol::agc::AgcInfo` 解码，单位直接给到 mA / kΩ

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gh_uprotocol::agc::AgcInfo;

use super::types::Gh3220Record;

/// 统计方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Statistic {
    Mean,
    Std,
    Rms,
    /// 峰峰值的一半（与 GH3036 底噪统计的 p2p_mean 对齐）
    P2pMean,
}

impl Statistic {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "mean" => Some(Self::Mean),
            "std" => Some(Self::Std),
            "rms" => Some(Self::Rms),
            "p2p_mean" | "p2p" => Some(Self::P2pMean),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mean => "mean",
            Self::Std => "std",
            Self::Rms => "rms",
            Self::P2pMean => "p2p_mean",
        }
    }

    pub fn compute(&self, samples: &[f64]) -> Option<f64> {
        if samples.is_empty() {
            return None;
        }
        let n = samples.len() as f64;
        let mean = samples.iter().sum::<f64>() / n;
        match self {
            Self::Mean => Some(mean),
            Self::Std => {
                let var = samples.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
                Some(var.sqrt())
            }
            Self::Rms => Some((samples.iter().map(|v| v * v).sum::<f64>() / n).sqrt()),
            Self::P2pMean => {
                let min = samples.iter().cloned().fold(f64::INFINITY, f64::min);
                let max = samples.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                Some((max - min) / 2.0)
            }
        }
    }
}

/// 采集目标：从记录里取哪一路数据
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectSource {
    /// `record.algo[index]`
    Algo { index: u8 },
    /// `record.raw[i]`
    Raw,
    /// `record.agc[i]` 的 Drv0 电流（mA）
    AgcDrv0Ma,
    /// `record.agc[i]` 的 Drv1 电流（mA）
    AgcDrv1Ma,
    /// `record.agc[i]` 的 Drv0 + Drv1 电流（mA）
    AgcDrvSumMa,
    /// `record.agc[i]` 的 TIA 增益电阻（kΩ）
    AgcGainKohm,
    /// `record.cap[i]`
    Cap,
    /// `record.temp[i]`
    Temp,
}

impl CollectSource {
    /// 是否按「单一值」采集（algo_direct 只有一个通道）
    pub fn is_single_value(&self) -> bool {
        matches!(self, CollectSource::Algo { .. })
    }
}

/// 采集规格
#[derive(Debug, Clone)]
pub struct CollectSpec {
    pub function_id: u8,
    pub source: CollectSource,
    pub statistic: Statistic,
    /// 窗口时长（从开始采集算起）
    pub window_ms: u64,
    /// 跳过窗口开头（启动瞬态）
    pub skip_ms: u64,
    /// 最少采样数
    pub min_samples: usize,
}

impl CollectSpec {
    pub fn new(function_id: u8, source: CollectSource) -> Self {
        Self {
            function_id,
            source,
            statistic: Statistic::Mean,
            window_ms: 5_000,
            skip_ms: 0,
            min_samples: 1,
        }
    }
}

/// 采集结果
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CollectOutcome {
    /// 每个通道/字段的统计值；缺失通道为 None
    pub values: Vec<Option<f64>>,
    /// 实际参与统计的采样数
    pub samples: usize,
    /// 窗口是否正常结束（false = 超时或采样不足）
    pub complete: bool,
    /// AGC 增益切换次数（仅 `AgcGainKohm` 有意义）
    pub gain_switches: u32,
    /// 备注（如「采样不足」）
    pub note: Option<String>,
}

/// 窗口采集器
pub struct StepCollector {
    spec: CollectSpec,
    started: Instant,
    per_channel: BTreeMap<usize, Vec<f64>>,
    samples: usize,
    last_gain: Option<u8>,
    gain_switches: u32,
}

impl StepCollector {
    pub fn new(spec: CollectSpec) -> Self {
        Self {
            spec,
            started: Instant::now(),
            per_channel: BTreeMap::new(),
            samples: 0,
            last_gain: None,
            gain_switches: 0,
        }
    }

    pub fn spec(&self) -> &CollectSpec {
        &self.spec
    }

    pub fn samples(&self) -> usize {
        self.samples
    }

    /// 是否该结束了：窗口时间到，或已凑够明显超额的采样
    pub fn window_elapsed(&self) -> bool {
        self.started.elapsed() >= Duration::from_millis(self.spec.window_ms)
    }

    /// 已过时间（毫秒）
    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// 喂一条记录；功能不匹配的直接忽略
    pub fn feed(&mut self, rec: &Gh3220Record) {
        if rec.function_id != self.spec.function_id {
            return;
        }
        if (self.started.elapsed().as_millis() as u64) < self.spec.skip_ms {
            return;
        }

        match &self.spec.source {
            CollectSource::Algo { index } => {
                if let Some((_, value)) = rec.algo.iter().find(|(i, _)| *i == *index) {
                    self.per_channel.entry(0).or_default().push(*value as f64);
                    self.samples += 1;
                }
            }
            CollectSource::Raw => {
                for (channel, value) in rec.raw.iter().enumerate() {
                    self.per_channel.entry(channel).or_default().push(*value as f64);
                }
                self.samples += 1;
            }
            CollectSource::Cap => {
                for (channel, value) in rec.cap.unwrap_or([0; 4]).iter().enumerate() {
                    self.per_channel.entry(channel).or_default().push(*value as f64);
                }
                self.samples += 1;
            }
            CollectSource::Temp => {
                for (channel, value) in rec.temp.unwrap_or([0; 4]).iter().enumerate() {
                    self.per_channel.entry(channel).or_default().push(*value as f64);
                }
                self.samples += 1;
            }
            CollectSource::AgcDrv0Ma
            | CollectSource::AgcDrv1Ma
            | CollectSource::AgcDrvSumMa
            | CollectSource::AgcGainKohm => {
                for (channel, word) in rec.agc.iter().enumerate() {
                    let info = AgcInfo::parse(*word);
                    if matches!(self.spec.source, CollectSource::AgcGainKohm) {
                        if self.last_gain != Some(info.gain) {
                            if self.last_gain.is_some() {
                                self.gain_switches += 1;
                            }
                            self.last_gain = Some(info.gain);
                        }
                        // 未定义档位不参与统计（不猜 0，也不猜表值），但保留通道
                        self.per_channel.entry(channel).or_default();
                        if let Some(kohm) = info.tia_gain_kohm() {
                            self.per_channel.entry(channel).or_default().push(kohm as f64);
                        }
                    } else {
                        let value = match self.spec.source {
                            CollectSource::AgcDrv0Ma => info.drv0_ma() as f64,
                            CollectSource::AgcDrv1Ma => info.drv1_ma() as f64,
                            _ => info.drv_sum_ma() as f64,
                        };
                        self.per_channel.entry(channel).or_default().push(value);
                    }
                }
                self.samples += 1;
            }
        }
    }

    /// 结束并统计
    pub fn finish(self) -> CollectOutcome {
        let channel_count = self.per_channel.len();
        let mut values: Vec<Option<f64>> = Vec::with_capacity(channel_count);
        for channel in 0..channel_count {
            let stats = self.per_channel.get(&channel);
            values.push(stats.and_then(|samples| self.spec.statistic.compute(samples)));
        }

        let enough = self.samples >= self.spec.min_samples.max(1);
        let note = if !enough {
            Some(format!(
                "采样不足（{}/{}）",
                self.samples,
                self.spec.min_samples.max(1)
            ))
        } else {
            None
        };

        CollectOutcome {
            values,
            samples: self.samples,
            complete: enough,
            gain_switches: self.gain_switches,
            note,
        }
    }

    /// 放弃采集（中止/失败），返回已完成部分
    pub fn abort(self) -> CollectOutcome {
        self.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(function_id: u8, raw: Vec<u32>, agc: Vec<u32>, algo: Vec<(u8, i32)>) -> Gh3220Record {
        Gh3220Record {
            function_id,
            frame_id: 0,
            raw,
            agc,
            gs: None,
            gyro: None,
            cap: None,
            temp: None,
            flags: [0; 5],
            algo,
            ts_ms: 0,
        }
    }

    fn agc_word(gain: u8, drv0: u8, drv1: u8) -> u32 {
        (drv1 as u32) << 16 | (drv0 as u32) << 8 | gain as u32
    }

    #[test]
    fn statistic_computes_expected_values() {
        let samples = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(Statistic::Mean.compute(&samples), Some(2.5));
        assert!((Statistic::P2pMean.compute(&samples).unwrap() - 1.5).abs() < 1e-9);
        assert!((Statistic::Std.compute(&samples).unwrap() - 1.1180339887).abs() < 1e-6);
        assert!((Statistic::Rms.compute(&samples).unwrap() - 2.7386127875).abs() < 1e-6);
        assert_eq!(Statistic::Mean.compute(&[]), None);
        assert_eq!(Statistic::parse("p2p_mean"), Some(Statistic::P2pMean));
        assert_eq!(Statistic::parse("nope"), None);
    }

    #[test]
    fn raw_collect_matches_per_channel_mean() {
        let mut spec = CollectSpec::new(1, CollectSource::Raw);
        spec.statistic = Statistic::Mean;
        spec.min_samples = 2;
        let mut collector = StepCollector::new(spec);

        collector.feed(&record(1, vec![10, 20], vec![], vec![]));
        collector.feed(&record(1, vec![30, 40], vec![], vec![]));
        // 其它功能的记录必须被忽略
        collector.feed(&record(2, vec![9999, 9999], vec![], vec![]));

        let outcome = collector.finish();
        assert!(outcome.complete);
        assert_eq!(outcome.samples, 2);
        assert_eq!(outcome.values, vec![Some(20.0), Some(30.0)]);
    }

    #[test]
    fn algo_collect_uses_requested_index() {
        let mut spec = CollectSpec::new(1, CollectSource::Algo { index: 1 });
        spec.min_samples = 1;
        let mut collector = StepCollector::new(spec);

        collector.feed(&record(1, vec![], vec![], vec![(0, 70), (1, 88)]));
        collector.feed(&record(1, vec![], vec![], vec![(0, 72), (1, 90)]));

        let outcome = collector.finish();
        assert_eq!(outcome.values, vec![Some(89.0)], "应只统计 index=1");
        assert_eq!(outcome.samples, 2);
    }

    #[test]
    fn missing_algo_index_counts_no_samples() {
        let spec = CollectSpec::new(1, CollectSource::Algo { index: 5 });
        let mut collector = StepCollector::new(spec);
        collector.feed(&record(1, vec![], vec![], vec![(0, 70)]));
        let outcome = collector.finish();
        assert!(!outcome.complete, "没有目标索引时不能判合格");
        assert_eq!(outcome.samples, 0);
        assert!(outcome.note.unwrap().contains("采样不足"));
    }

    #[test]
    fn agc_current_and_gain_decode() {
        let mut spec = CollectSpec::new(1, CollectSource::AgcDrv0Ma);
        spec.statistic = Statistic::Mean;
        spec.min_samples = 1;
        let mut collector = StepCollector::new(spec);
        collector.feed(&record(1, vec![], vec![agc_word(8, 255, 0)], vec![]));
        let outcome = collector.finish();
        assert!((outcome.values[0].unwrap() - 200.0).abs() < 1e-6);

        let mut gain_spec = CollectSpec::new(1, CollectSource::AgcGainKohm);
        gain_spec.statistic = Statistic::Mean;
        gain_spec.min_samples = 1;
        let mut gain_collector = StepCollector::new(gain_spec);
        gain_collector.feed(&record(1, vec![], vec![agc_word(8, 10, 0)], vec![]));
        gain_collector.feed(&record(1, vec![], vec![agc_word(8, 10, 0)], vec![]));
        let gained = gain_collector.finish();
        assert_eq!(gained.values[0], Some(1000.0), "gain=8 → 1000 kΩ");
    }

    #[test]
    fn gain_switches_are_counted() {
        let mut spec = CollectSpec::new(1, CollectSource::AgcGainKohm);
        spec.min_samples = 1;
        let mut collector = StepCollector::new(spec);
        collector.feed(&record(1, vec![], vec![agc_word(7, 10, 0)], vec![]));
        collector.feed(&record(1, vec![], vec![agc_word(7, 10, 0)], vec![]));
        collector.feed(&record(1, vec![], vec![agc_word(8, 10, 0)], vec![]));
        collector.feed(&record(1, vec![], vec![agc_word(6, 10, 0)], vec![]));
        let outcome = collector.finish();
        assert_eq!(outcome.gain_switches, 2, "7→8→6 共两次切换");
    }

    #[test]
    fn undefined_gain_is_excluded_from_statistics() {
        let mut spec = CollectSpec::new(1, CollectSource::AgcGainKohm);
        spec.statistic = Statistic::Mean;
        spec.min_samples = 1;
        let mut collector = StepCollector::new(spec);
        // gain=15 未定义：不参与统计，但通道要存在（否则会被当成「没有该通道」）
        collector.feed(&record(1, vec![], vec![agc_word(15, 10, 0)], vec![]));
        let outcome = collector.finish();
        assert_eq!(outcome.values, vec![None], "未定义档位不能给出猜测值");
        assert_eq!(outcome.samples, 1);
    }

    #[test]
    fn min_samples_guard_marks_incomplete() {
        let mut spec = CollectSpec::new(1, CollectSource::Raw);
        spec.min_samples = 5;
        let mut collector = StepCollector::new(spec);
        collector.feed(&record(1, vec![1], vec![], vec![]));
        let outcome = collector.finish();
        assert!(!outcome.complete);
        assert_eq!(outcome.samples, 1);
    }

    #[test]
    fn skip_window_discards_initial_samples() {
        let mut spec = CollectSpec::new(1, CollectSource::Raw);
        spec.skip_ms = 10_000; // 远大于测试耗时
        spec.min_samples = 1;
        let mut collector = StepCollector::new(spec);
        collector.feed(&record(1, vec![1, 2], vec![], vec![]));
        let outcome = collector.finish();
        assert_eq!(outcome.samples, 0, "skip 窗口内的数据应被丢弃");
    }
}
