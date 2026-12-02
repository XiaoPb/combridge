//! GH3220 UProtocol 领域模块。
//!
//! - `types`：对外 DTO、配置与错误
//! - `link`：BLE / TCP 调试链路
//! - `session`：命令串行化与响应关联
//! - `manager`：生命周期、解码、事件 ACK、采集与 CSV
//! - `csv_writer`：按功能分文件的 CSV 落盘
//! - `factory_collector`：产测窗口采集与统计（G4-S2，保留供非产测统计使用）
//! - `factory_frames`：产测原始帧采集，喂给 GH3036 同一套算法（S5）
//! - `factory`：产测驱动，步骤与结果格式对齐 GH3036（S5）

pub mod csv_writer;
pub mod factory;
pub mod factory_collector;
pub mod factory_frames;
pub mod link;
pub mod manager;
pub mod session;
pub mod types;

pub use factory::{
    Gh3220FactoryDriver, Gh3220FactoryProgress, Gh3220FactoryResult, Gh3220FactoryStatus,
    Gh3220StepResult, Gh3220ValidateReport,
};
pub use factory_collector::{CollectOutcome, CollectSource, CollectSpec, Statistic, StepCollector};
pub use factory_frames::FrameCollector;
pub use manager::Gh3220Manager;
pub use types::{
    Gh3220CaptureConfig, Gh3220CaptureStatus, Gh3220CsvConfig, Gh3220DataEvent, Gh3220DebugStatus,
    Gh3220DeviceInfo, Gh3220Error, Gh3220EventPayload, Gh3220LinkConfig, Gh3220LinkKind,
    Gh3220Record, Gh3220State, Gh3220Stats, Gh3220Status, DEFAULT_CSV_IDLE_CLOSE_SECS,
};

pub type Gh3220ManagerRef = std::sync::Arc<Gh3220Manager>;
