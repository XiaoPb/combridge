//! 芯片无关的产测通用层。
//!
//! 本模块只承载**纯逻辑**：阈值判定、配置模型、结果模型与路径、编排骨架、
//! 以及 GH3220 的芯片配置 ini 解析。**不承载**任何链路访问方式 ——
//! GH3036 用字符串 RPC、GH3220 用类型化命令，由各自的 driver 实现负责。
//!
//! 设计约束（见 `docs/superpowers/plans/2026-12-02-gh3220-factory/`）：
//! 1. GH3036 的既有行为必须逐位不变；`gh3036/threshold_config.rs` 保留
//!    `pub use` 兼容层，先绿后删。
//! 2. 结果 CSV 表头只追加不改序，避免破坏产线下游脚本。
//! 3. 所有解析与校验一律返回结构化错误，不 panic。

pub mod config_fetch;
pub mod ini;
pub mod ini_dir;
pub mod measurement;
pub mod plan;
pub mod result_csv;
pub mod threshold;

pub use config_fetch::{
    is_config_available, local_config_path, FactoryConfigFetcher, DOWNLOADABLE_CONFIGS,
};

pub use ini_dir::{resolve_test_config, IniDirError};
pub use measurement::{ChannelMeasurement, FactoryComputeMode};
pub use plan::{plan_steps, FactoryStep, FACTORY_TEST_ITEMS};
pub use result_csv::{build_row as build_result_row, headers as result_headers, FactoryResultColumns};
pub use threshold::{
    ChannelEvaluationResult, ChannelRule, TestEvaluationResult, ThresholdConfig, ThresholdOperator,
};
