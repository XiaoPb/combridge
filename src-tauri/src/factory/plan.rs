//! 产测步骤编排（本轮 S3，从 `gh3036::types::FactoryTestStep` 上提）。
//!
//! 两个芯片跑**同一套步骤序列**（用户要求流程与 GH3036 一致）：
//!
//! ```text
//! Idle → Prepare → ChipInit → Uuid → BaseNoise → PpgNoise → Lpctr
//!      → EnvironmentSwitch → Lplctr → Cleanup → Completed
//! ```
//!
//! `EnvironmentSwitch` 是**等待点**：噪声测试在暗环境完成，CTR 测试需要反射面，
//! 必须人工切换后由用户确认继续。

use serde::{Deserialize, Serialize};

/// 产测步骤
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FactoryStep {
    Idle,
    Prepare,
    ChipInit,
    Uuid,
    BaseNoise,
    PpgNoise,
    Lpctr,
    EnvironmentSwitch,
    Lplctr,
    Cleanup,
    Completed,
}

impl FactoryStep {
    /// 标准执行顺序（含等待点）
    pub const SEQUENCE: [FactoryStep; 10] = [
        FactoryStep::Prepare,
        FactoryStep::ChipInit,
        FactoryStep::Uuid,
        FactoryStep::BaseNoise,
        FactoryStep::PpgNoise,
        FactoryStep::Lpctr,
        FactoryStep::EnvironmentSwitch,
        FactoryStep::Lplctr,
        FactoryStep::Cleanup,
        FactoryStep::Completed,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Prepare => "prepare",
            Self::ChipInit => "chip_init",
            Self::Uuid => "uuid",
            Self::BaseNoise => "base_noise",
            Self::PpgNoise => "ppg_noise",
            Self::Lpctr => "lpctr",
            Self::EnvironmentSwitch => "environment_switch",
            Self::Lplctr => "lplctr",
            Self::Cleanup => "cleanup",
            Self::Completed => "completed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "idle" => Some(Self::Idle),
            "prepare" => Some(Self::Prepare),
            "chip_init" => Some(Self::ChipInit),
            "uuid" => Some(Self::Uuid),
            "base_noise" => Some(Self::BaseNoise),
            "ppg_noise" => Some(Self::PpgNoise),
            "lpctr" => Some(Self::Lpctr),
            "environment_switch" => Some(Self::EnvironmentSwitch),
            "lplctr" => Some(Self::Lplctr),
            "cleanup" => Some(Self::Cleanup),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }

    /// 该步骤对应的阈值配置测项名（`None` = 不是测量类步骤）
    pub fn test_name(&self) -> Option<&'static str> {
        match self {
            Self::BaseNoise => Some("base_noise"),
            Self::PpgNoise => Some("ppg_noise"),
            Self::Lpctr => Some("lpctr"),
            Self::Lplctr => Some("lplctr"),
            _ => None,
        }
    }

    /// 是否是测量类步骤（需要采集窗口）
    pub fn is_measurement(&self) -> bool {
        self.test_name().is_some()
    }

    /// 是否是等待用户操作的步骤
    pub fn is_waiting_point(&self) -> bool {
        matches!(self, Self::EnvironmentSwitch)
    }
}

/// 六个固定测项（与 GH3036 完全一致）
pub const FACTORY_TEST_ITEMS: [&str; 6] = [
    "chip_init",
    "chip_uid",
    "base_noise",
    "ppg_noise",
    "lpctr",
    "lplctr",
];

/// 根据门槛配置决定实际执行哪些步骤
///
/// 与 GH3036 的 `should_execute_step` 语义一致：某个测量测项被禁用时跳过其
/// 测量步骤；若 `ppg_noise` 与 `lpctr` 都禁用，中间那次环境切换也一并跳过
/// （换了也没用）。
pub fn plan_steps(is_enabled: impl Fn(&str) -> bool) -> Vec<FactoryStep> {
    let base = is_enabled("base_noise");
    let ppg = is_enabled("ppg_noise");
    let lpctr = is_enabled("lpctr");
    let lplctr = is_enabled("lplctr");

    let mut steps = Vec::new();
    steps.push(FactoryStep::Prepare);
    steps.push(FactoryStep::ChipInit);
    steps.push(FactoryStep::Uuid);
    if base {
        steps.push(FactoryStep::BaseNoise);
    }
    if ppg {
        steps.push(FactoryStep::PpgNoise);
    }
    if lpctr {
        steps.push(FactoryStep::Lpctr);
    }
    // 环境切换：只有在「噪声阶段」与「CTR 阶段」都还有测试要做时才需要
    let needs_switch = lplctr && (base || ppg || lpctr);
    if needs_switch {
        steps.push(FactoryStep::EnvironmentSwitch);
    }
    if lplctr {
        steps.push(FactoryStep::Lplctr);
    }
    steps.push(FactoryStep::Cleanup);
    steps.push(FactoryStep::Completed);
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_enabled(_: &str) -> bool {
        true
    }
    fn none_enabled(_: &str) -> bool {
        false
    }

    #[test]
    fn step_round_trips() {
        for step in FactoryStep::SEQUENCE {
            assert_eq!(FactoryStep::parse(step.as_str()), Some(step), "{step:?}");
        }
        assert_eq!(FactoryStep::parse("nope"), None);
    }

    /// 顺序必须与 GH3036 一致（环境切换在 lpctr 与 lplctr 之间）
    #[test]
    fn full_plan_matches_gh3036_order() {
        let steps = plan_steps(all_enabled);
        assert_eq!(steps, FactoryStep::SEQUENCE.to_vec());

        let names: Vec<&str> = steps.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            names,
            [
                "prepare",
                "chip_init",
                "uuid",
                "base_noise",
                "ppg_noise",
                "lpctr",
                "environment_switch",
                "lplctr",
                "cleanup",
                "completed"
            ]
        );
    }

    #[test]
    fn environment_switch_sits_between_lpctr_and_lplctr() {
        let steps = plan_steps(all_enabled);
        let switch = steps
            .iter()
            .position(|s| *s == FactoryStep::EnvironmentSwitch)
            .expect("应有环境切换");
        assert_eq!(steps[switch - 1], FactoryStep::Lpctr);
        assert_eq!(steps[switch + 1], FactoryStep::Lplctr);
    }

    #[test]
    fn disabled_measurements_are_skipped() {
        let steps = plan_steps(|name| name != "ppg_noise");
        assert!(!steps.contains(&FactoryStep::PpgNoise));
        assert!(steps.contains(&FactoryStep::BaseNoise));
        assert!(steps.contains(&FactoryStep::Lplctr));
    }

    #[test]
    fn no_switch_when_nothing_before_it_runs() {
        // 只开 lplctr：前面没有噪声/CTR 测试，不需要切换环境
        let steps = plan_steps(|name| name == "lplctr");
        assert!(!steps.contains(&FactoryStep::EnvironmentSwitch));
        assert!(steps.contains(&FactoryStep::Lplctr));
    }

    #[test]
    fn no_switch_when_lplctr_disabled() {
        let steps = plan_steps(|name| name != "lplctr");
        assert!(!steps.contains(&FactoryStep::EnvironmentSwitch));
        assert!(!steps.contains(&FactoryStep::Lplctr));
        assert!(steps.contains(&FactoryStep::Lpctr));
    }

    #[test]
    fn minimal_plan_still_prepares_and_cleans_up() {
        let steps = plan_steps(none_enabled);
        assert_eq!(
            steps,
            vec![
                FactoryStep::Prepare,
                FactoryStep::ChipInit,
                FactoryStep::Uuid,
                FactoryStep::Cleanup,
                FactoryStep::Completed
            ]
        );
    }

    #[test]
    fn measurement_and_waiting_flags() {
        assert!(FactoryStep::BaseNoise.is_measurement());
        assert_eq!(FactoryStep::Lplctr.test_name(), Some("lplctr"));
        assert!(!FactoryStep::ChipInit.is_measurement());
        assert!(FactoryStep::EnvironmentSwitch.is_waiting_point());
        assert!(!FactoryStep::Prepare.is_waiting_point());
    }

    #[test]
    fn six_test_items_match_gh3036() {
        assert_eq!(
            FACTORY_TEST_ITEMS,
            [
                "chip_init",
                "chip_uid",
                "base_noise",
                "ppg_noise",
                "lpctr",
                "lplctr"
            ]
        );
    }
}
