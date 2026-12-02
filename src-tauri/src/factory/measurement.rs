//! 芯片无关的产测度量模型（本轮 S1 从 `gh3036::types` 上提）。
//!
//! GH3036 与 GH3220 的产测结果结构必须**完全一致**（用户要求「内容和格式都
//! 和 GH3036 保持一致」），因此把两侧共用的类型收敛到这一处。

use serde::{Deserialize, Serialize};

/// 产测计算模式
///
/// - `Mcu`：芯片侧算好结果，宿主只读取
/// - `App`：宿主侧从采样数据计算
///
/// GH3036 两者都支持（Mcu 走 `FS/FG` 硬件测试模式）；GH3220 的 Mcu 目前**占位**
/// （见重构计划 E2），选择 Mcu 会明确失败而不是伪造数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FactoryComputeMode {
    Mcu,
    App,
}

impl Default for FactoryComputeMode {
    fn default() -> Self {
        Self::App
    }
}

impl FactoryComputeMode {
    /// CSV / 日志里的小写标识
    pub fn as_str(&self) -> &'static str {        match self {
            Self::Mcu => "mcu",
            Self::App => "app",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "mcu" => Some(Self::Mcu),
            "app" => Some(Self::App),
            _ => None,
        }
    }
}

/// 单通道测量结果
///
/// 两种取值来源：
/// - `computed_value`：宿主侧计算出的物理量（uV / nA/mA 等）
/// - `device_value`：芯片侧直接给出的原始值
///
/// 判定时优先用 `computed_value`，没有才退回 `device_value`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChannelMeasurement {
    pub computed_value: Option<f64>,
    pub device_value: Option<u16>,
}

impl ChannelMeasurement {
    pub fn failed() -> Self {
        Self {
            computed_value: None,
            device_value: None,
        }
    }

    pub fn from_computed(value: f64) -> Self {
        Self {
            computed_value: Some(value),
            device_value: None,
        }
    }

    pub fn from_device(value: u16) -> Self {
        Self {
            computed_value: None,
            device_value: Some(value),
        }
    }

    pub fn evaluation_value(&self) -> Option<f64> {
        self.computed_value.or(self.device_value.map(f64::from))
    }

    pub fn is_missing(&self) -> bool {
        self.computed_value.is_none() && self.device_value.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_mode_round_trips() {
        assert_eq!(FactoryComputeMode::parse("mcu"), Some(FactoryComputeMode::Mcu));
        assert_eq!(FactoryComputeMode::parse("APP"), Some(FactoryComputeMode::App));
        assert_eq!(FactoryComputeMode::parse("nope"), None);
        assert_eq!(FactoryComputeMode::Mcu.as_str(), "mcu");
        assert_eq!(FactoryComputeMode::App.as_str(), "app");
    }

    /// 序列化必须保持 GH3036 既有的小写形式，否则结果 CSV 与前端会变
    #[test]
    fn compute_mode_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&FactoryComputeMode::Mcu).unwrap(),
            "\"mcu\""
        );
        assert_eq!(
            serde_json::to_string(&FactoryComputeMode::App).unwrap(),
            "\"app\""
        );
    }

    #[test]
    fn evaluation_prefers_computed_value() {
        let computed = ChannelMeasurement {
            computed_value: Some(12.5),
            device_value: Some(7),
        };
        assert_eq!(computed.evaluation_value(), Some(12.5));

        let device = ChannelMeasurement::from_device(7);
        assert_eq!(device.evaluation_value(), Some(7.0));

        assert_eq!(ChannelMeasurement::failed().evaluation_value(), None);
        assert!(ChannelMeasurement::failed().is_missing());
        assert!(!device.is_missing());
    }
}
