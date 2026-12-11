//! 阈值判定通用层（计划 G3-S1）。
//!
//! 从 `gh3036/threshold_config.rs` 原样抽取：`ThresholdOperator` / `ThresholdConfig` /
//! `ChannelRule` / `ChannelEvaluationResult`。这些是**纯数据 + 纯计算**，
//! 两个芯片的测项判定语义完全一致（GH3220 的「通道」是 `raw[i]`/`algo[i]`/`agc[i]`）。
//!
//! 迁移原则：**逐行搬、不加戏**。任何行为变化都必须由上层（runner / driver）决定，
//! 不能在通用层里引入新语义，否则 GH3036 的产测结果会跟着变。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThresholdOperator {
    #[default]
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Range,
    /// 仅要求读到有效值，不比对数值大小。
    /// 用于量纲尚未标定或测试环境受限的测试项（如 MCU 模式下的 LPCTR），
    /// 待标定完成后应改回 `range` 恢复严格卡控。
    Present,
}

impl ThresholdOperator {
    pub fn display_symbol(&self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "≤",
            Self::Gt => ">",
            Self::Ge => "≥",
            Self::Eq => "=",
            Self::Ne => "≠",
            Self::Range => "∈",
            Self::Present => "present",
        }
    }

    pub fn evaluate(&self, value: f64, threshold: &ThresholdConfig) -> bool {
        match self {
            Self::Lt => threshold.value.is_some_and(|t| value < t),
            Self::Le => threshold.value.is_some_and(|t| value <= t),
            Self::Gt => threshold.value.is_some_and(|t| value > t),
            Self::Ge => threshold.value.is_some_and(|t| value >= t),
            Self::Eq => threshold.value == Some(value),
            Self::Ne => threshold.value.is_some_and(|t| value != t),
            Self::Range => threshold
                .range
                .is_some_and(|r| value >= r[0] && value <= r[1]),
            // 调用方用 `value.is_some_and(...)` 兜底，缺测仍判失败，
            // 这里只需放行任何已读到的数值。
            Self::Present => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThresholdConfig {
    pub operator: ThresholdOperator,
    pub value: Option<f64>,
    pub range: Option<[f64; 2]>,
    pub description: Option<String>,
}

impl ThresholdConfig {
    pub fn to_display_text(&self, unit: &str) -> String {
        match self.operator {
            ThresholdOperator::Present => "requires a reading".to_string(),
            ThresholdOperator::Range => {
                if let Some(range) = self.range {
                    format!("{} ≤ value ≤ {} {}", range[0], range[1], unit)
                } else {
                    String::new()
                }
            }
            _ => {
                if let Some(v) = self.value {
                    format!("value {} {} {}", self.operator.display_symbol(), v, unit)
                } else {
                    String::new()
                }
            }
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self.operator {
            // Present 不使用 value/range，无需额外字段。
            ThresholdOperator::Present => {}
            ThresholdOperator::Range => {
                if self.range.is_none() {
                    return Err("Range operator requires range field".to_string());
                }
                if let Some(r) = self.range {
                    if r[0] > r[1] {
                        return Err(format!("Invalid range: min({}) > max({})", r[0], r[1]));
                    }
                }
            }
            _ => {
                if self.value.is_none() {
                    return Err(format!("{:?} operator requires value field", self.operator));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelRule {
    pub channels: Vec<usize>,
    #[serde(flatten)]
    pub threshold: ThresholdConfig,
}

impl ChannelRule {
    pub fn validate(&self) -> Result<(), String> {
        if self.channels.is_empty() {
            return Err("channels list cannot be empty".to_string());
        }
        self.threshold.validate()
    }

    pub fn applies_to(&self, channel: usize) -> bool {
        self.channels.contains(&channel)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChannelEvaluationResult {
    pub channel_index: usize,
    pub value: Option<f64>,
    pub pass: bool,
    pub threshold_display: String,
    pub operator: String,
    pub threshold_value: Option<f64>,
    pub threshold_range: Option<[f64; 2]>,
    pub description: Option<String>,
}

/// 单个测项的判定结果（芯片无关）。
///
/// 与 GH3036 的同名结构保持字段一致，便于前端复用同一套结果面板；
/// GH3220 的 driver 自行构造（不依赖 `TestItemConfig`）。
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TestEvaluationResult {
    pub test_name: String,
    pub enabled: bool,
    pub pass: bool,
    pub channel_results: Vec<ChannelEvaluationResult>,
    pub message: String,
    pub description: Option<String>,
    pub unit: Option<String>,
}

impl TestEvaluationResult {
    pub fn new(test_name: &str) -> Self {
        Self {
            test_name: test_name.to_string(),
            enabled: true,
            pass: true,
            channel_results: Vec::new(),
            message: String::new(),
            description: None,
            unit: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(operator: ThresholdOperator, value: Option<f64>, range: Option<[f64; 2]>) -> ThresholdConfig {
        ThresholdConfig {
            operator,
            value,
            range,
            description: None,
        }
    }

    #[test]
    fn operators_evaluate_consistently() {
        let lt = cfg(ThresholdOperator::Lt, Some(100.0), None);
        assert!(ThresholdOperator::Lt.evaluate(99.9, &lt));
        assert!(!ThresholdOperator::Lt.evaluate(100.0, &lt));

        let ge = cfg(ThresholdOperator::Ge, Some(50.0), None);
        assert!(ThresholdOperator::Ge.evaluate(50.0, &ge));
        assert!(!ThresholdOperator::Ge.evaluate(49.9, &ge));

        let range = cfg(ThresholdOperator::Range, None, Some([100.0, 200.0]));
        assert!(ThresholdOperator::Range.evaluate(100.0, &range));
        assert!(ThresholdOperator::Range.evaluate(200.0, &range));
        assert!(!ThresholdOperator::Range.evaluate(200.1, &range));

        // Present 只要求读到值（调用方用 is_some_and 兜底）
        let present = cfg(ThresholdOperator::Present, None, None);
        assert!(ThresholdOperator::Present.evaluate(f64::MAX, &present));
    }

    #[test]
    fn validate_requires_value_or_range() {
        assert!(cfg(ThresholdOperator::Lt, None, None).validate().is_err());
        assert!(cfg(ThresholdOperator::Range, None, None).validate().is_err());
        assert!(cfg(ThresholdOperator::Present, None, None).validate().is_ok());
        assert!(cfg(ThresholdOperator::Range, None, Some([5.0, 1.0]))
            .validate()
            .is_err());
    }

    #[test]
    fn channel_rule_matches_declared_channels_only() {
        let rule = ChannelRule {
            channels: vec![0, 2],
            threshold: cfg(ThresholdOperator::Lt, Some(50.0), None),
        };
        assert!(rule.applies_to(0));
        assert!(!rule.applies_to(1));
        assert!(rule.applies_to(2));
        rule.validate().unwrap();
    }

    #[test]
    fn display_text_matches_documented_format() {
        let lt = cfg(ThresholdOperator::Lt, Some(100.0), None);
        assert_eq!(lt.to_display_text("LSB"), "value < 100 LSB");
        let range = cfg(ThresholdOperator::Range, None, Some([0.0, 80.0]));
        assert_eq!(range.to_display_text("LSB"), "0 ≤ value ≤ 80 LSB");
        let present = cfg(ThresholdOperator::Present, None, None);
        assert_eq!(present.to_display_text(""), "requires a reading");
    }
}
