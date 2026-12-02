//! GH3220 产测驱动（计划 G4-S3）。
//!
//! 把「设备配置下发 + 窗口采集 + 判定 + 结果落盘」串成一轮产测。执行顺序严格
//! 遵循设备约束（见 `docs/architecture/backend/gh3220-module.md`）：
//!
//! ```text
//! chip_ctrl(actions)        ← wakeup 会清 WORK_MODE，必须在最前
//! → ini → 寄存器表 → 分批 0xA1 LOAD_REG_LIST
//! → WORK_MODE
//! → START
//! → 逐测项采集 + 判定（测项之间不 STOP）
//! → STOP（仅一次）→ 关闭采集运行时 → 写结果 CSV
//! ```
//!
//! 测项类型（9 类，见 `docs/superpowers/plans/2026-12-02-gh3220-factory/`）：
//! `device_info` / `opened_func` / `algo_direct` / `raw_statistic` /
//! `agc_statistic` / `agc_gain_check` / `field_statistic` / `reg_probe` /
//! `package_test`。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::factory::ini::GhIniConfig;
use crate::factory::threshold::{
    ChannelEvaluationResult, ChannelRule, TestEvaluationResult, ThresholdConfig, ThresholdOperator,
};

use super::factory_collector::{CollectSpec, CollectSource, Statistic, StepCollector};
use super::manager::Gh3220Manager;
use super::types::function_name;

/// 一轮产测的状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Gh3220FactoryStatus {
    #[default]
    Idle,
    Running,
    Completed,
    Failed,
    Stopped,
}

/// 失败动作
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FailAction {
    #[default]
    Stop,
    Continue,
}

/// 测项类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestKind {
    DeviceInfo,
    OpenedFunc,
    AlgoDirect,
    RawStatistic,
    AgcStatistic,
    AgcGainCheck,
    FieldStatistic,
    RegProbe,
    PackageTest,
}

impl TestKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "device_info" => Some(Self::DeviceInfo),
            "opened_func" => Some(Self::OpenedFunc),
            "algo_direct" => Some(Self::AlgoDirect),
            "raw_statistic" => Some(Self::RawStatistic),
            "agc_statistic" => Some(Self::AgcStatistic),
            "agc_gain_check" => Some(Self::AgcGainCheck),
            "field_statistic" => Some(Self::FieldStatistic),
            "reg_probe" => Some(Self::RegProbe),
            "package_test" => Some(Self::PackageTest),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DeviceInfo => "device_info",
            Self::OpenedFunc => "opened_func",
            Self::AlgoDirect => "algo_direct",
            Self::RawStatistic => "raw_statistic",
            Self::AgcStatistic => "agc_statistic",
            Self::AgcGainCheck => "agc_gain_check",
            Self::FieldStatistic => "field_statistic",
            Self::RegProbe => "reg_probe",
            Self::PackageTest => "package_test",
        }
    }

    /// 是否需要在 `START` 之后按窗口采集
    pub fn needs_collection(&self) -> bool {
        matches!(
            self,
            Self::AlgoDirect
                | Self::RawStatistic
                | Self::AgcStatistic
                | Self::AgcGainCheck
                | Self::FieldStatistic
        )
    }
}

/// 单个测项配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220TestItem {
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub function_id: Option<u8>,
    /// `algo_direct`：ALGO_RESULT 索引
    #[serde(default)]
    pub index: Option<u8>,
    /// `raw_statistic` / `agc_*` / `field_statistic`：统计方式
    #[serde(default)]
    pub statistic: Option<String>,
    /// `agc_statistic`：`drv0_ma` / `drv1_ma` / `drv_sum_ma`
    #[serde(default)]
    pub field: Option<String>,
    /// `field_statistic`：`cap` / `temp`
    #[serde(default)]
    pub source_field: Option<String>,
    #[serde(default)]
    pub window_ms: Option<u64>,
    #[serde(default)]
    pub skip_ms: Option<u64>,
    #[serde(default)]
    pub min_samples: Option<usize>,
    /// `agc_gain_check`：允许的增益档
    #[serde(default)]
    pub expect_gain: Option<Vec<u8>>,
    #[serde(default)]
    pub max_switch: Option<u32>,
    /// `reg_probe`：回读校验项
    #[serde(default)]
    pub reads: Option<Vec<RegProbe>>,
    /// `package_test`：发送的 payload（hex）
    #[serde(default)]
    pub payload_hex: Option<String>,
    #[serde(default)]
    pub global_threshold: Option<ThresholdConfig>,
    #[serde(default)]
    pub channel_rules: Option<Vec<ChannelRule>>,
}

fn default_enabled() -> bool {
    true
}

/// 寄存器回读校验项
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegProbe {
    pub addr: u16,
    #[serde(default)]
    pub expected: Option<u16>,
    /// 掩码后再比较（缺省全 16 位）
    #[serde(default)]
    pub mask: Option<u16>,
}

/// 设备准备阶段
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220DeviceSetup {
    /// 芯片配置 ini 路径
    #[serde(default)]
    pub ini: Option<String>,
    /// 下发哪几节（缺省 = 所有 `*register-table`）
    #[serde(default)]
    pub ini_sections: Option<Vec<String>>,
    /// WORK_MODE 值（缺省 2：MCU 在线）
    #[serde(default)]
    pub work_mode: Option<u8>,
    /// 在 WORK_MODE 之前执行的芯片控制动作（`wakeup` / `sleep` / `soft-reset` …）
    #[serde(default)]
    pub chip_actions: Vec<String>,
}

/// 完整配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220FactoryConfig {
    pub project: String,
    #[serde(default = "default_chip")]
    pub chip: String,
    #[serde(default = "default_action")]
    pub fail_action: FailAction,
    #[serde(default)]
    pub device_setup: Gh3220DeviceSetup,
    pub tests: Vec<Gh3220TestItem>,
}

fn default_chip() -> String {
    "gh3220".to_string()
}

fn default_action() -> FailAction {
    FailAction::Stop
}

impl Gh3220FactoryConfig {
    pub fn from_yaml(text: &str) -> Result<Self, String> {
        let value: serde_yaml::Value =
            serde_yaml::from_str(text).map_err(|e| format!("YAML 解析失败: {e}"))?;
        // 测项是「名字 → 测项」的映射；按插入顺序展开成数组（YAML 映射保序）
        let tests_value = value
            .get("tests")
            .ok_or("缺少 tests 字段")?
            .clone();
        let mut items: Vec<Gh3220TestItem> = Vec::new();
        if let serde_yaml::Value::Mapping(map) = tests_value {
            for (key, mut item) in map {
                let name = key.as_str().unwrap_or("unnamed").to_string();
                if let serde_yaml::Value::Mapping(ref mut m) = item {
                    m.entry(serde_yaml::Value::String("name".to_string()))
                        .or_insert(serde_yaml::Value::String(name.clone()));
                }
                let parsed: Gh3220TestItem = serde_yaml::from_value(item)
                    .map_err(|e| format!("测项 `{name}` 解析失败: {e}"))?;
                if TestKind::parse(&parsed.kind).is_none() {
                    return Err(format!(
                        "测项 `{}` 的 type `{}` 不受支持",
                        parsed.name, parsed.kind
                    ));
                }
                items.push(parsed);
            }
        } else {
            return Err("tests 必须是映射".to_string());
        }

        let mut config: Gh3220FactoryConfig = {
            // `tests` 在 YAML 里是映射，但结构体里是数组（按顺序执行）：
            // 解析前先把它替换成空序列，再单独展开
            let mut normalized = value.clone();
            if let serde_yaml::Value::Mapping(ref mut root) = normalized {
                root.insert(
                    serde_yaml::Value::String("tests".to_string()),
                    serde_yaml::Value::Sequence(Vec::new()),
                );
            }
            serde_yaml::from_value(normalized).map_err(|e| format!("配置解析失败: {e}"))?
        };
        config.tests = items;
        Ok(config)
    }

    /// 启用的测项
    pub fn enabled_tests(&self) -> Vec<&Gh3220TestItem> {
        self.tests.iter().filter(|item| item.enabled).collect()
    }

    /// 所有测项涉及的功能位
    pub fn func_mask(&self) -> u32 {
        let mut mask = 0u32;
        for item in self.enabled_tests() {
            if let Some(function_id) = item.function_id {
                mask |= function_bit(function_id);
            }
        }
        mask
    }

    /// 校验（不触达设备）
    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if self.tests.is_empty() {
            errors.push("tests 为空".to_string());
        }
        for item in &self.tests {
            let Some(kind) = TestKind::parse(&item.kind) else {
                errors.push(format!("{}: 未知 type `{}`", item.name, item.kind));
                continue;
            };
            if !item.enabled {
                continue;
            }
            match kind {
                TestKind::AlgoDirect
                | TestKind::RawStatistic
                | TestKind::AgcStatistic
                | TestKind::AgcGainCheck
                | TestKind::FieldStatistic => {
                    if item.function_id.is_none() {
                        errors.push(format!("{}: 采集类测项必须指定 function_id", item.name));
                    }
                }
                _ => {}
            }
            if kind == TestKind::AlgoDirect && item.index.is_none() {
                errors.push(format!("{}: algo_direct 必须指定 index", item.name));
            }
            if kind == TestKind::AgcStatistic {
                let field = item.field.as_deref().unwrap_or("drv_sum_ma");
                if !matches!(field, "drv0_ma" | "drv1_ma" | "drv_sum_ma") {
                    errors.push(format!("{}: agc_statistic 的 field `{field}` 不支持", item.name));
                }
            }
            if kind == TestKind::FieldStatistic {
                let field = item.source_field.as_deref().unwrap_or("cap");
                if !matches!(field, "cap" | "temp") {
                    errors.push(format!("{}: field_statistic 的 source_field `{field}` 不支持", item.name));
                }
            }
            if kind == TestKind::RegProbe && item.reads.as_ref().is_none_or(|r| r.is_empty()) {
                errors.push(format!("{}: reg_probe 必须给出 reads", item.name));
            }
            if let Some(stat) = &item.statistic {
                if Statistic::parse(stat).is_none() {
                    errors.push(format!("{}: statistic `{stat}` 不支持", item.name));
                }
            }
            if let Some(threshold) = &item.global_threshold {
                if let Err(e) = threshold.validate() {
                    errors.push(format!("{}: global_threshold {e}", item.name));
                }
            }
            if let Some(rules) = &item.channel_rules {
                for rule in rules {
                    if let Err(e) = rule.validate() {
                        errors.push(format!("{}: channel_rules {e}", item.name));
                    }
                }
            }
        }
        errors
    }
}

/// 功能 id → 功能位
pub fn function_bit(function_id: u8) -> u32 {
    match function_id {
        0 => 0x0001,
        1 => 0x0002,
        2 => 0x0004,
        3 => 0x0008,
        4 => 0x0010,
        5 => 0x0020,
        6 => 0x0040,
        7 => 0x0080,
        8 => 0x0100,
        9 => 0x0200,
        10 => 0x0400,
        11 => 0x0800,
        12 => 0x1000,
        15 => 0x8000,
        19 => 0x0008_0000,
        other => 1u32 << (other % 32),
    }
}

/// 单个测项的执行结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220StepResult {
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub pass: bool,
    pub message: String,
    pub unit: Option<String>,
    pub samples: usize,
    pub channels: Vec<ChannelEvaluationResult>,
}

/// 一轮产测结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220FactoryResult {
    pub chip: String,
    pub project: String,
    pub overall: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub started_at_ms: u64,
    pub finished_at_ms: u64,
    pub device_info: String,
    pub fw_version: String,
    pub chip_version: String,
    pub opened_func: u32,
    /// 计划 D2：GH3220 暂无 UID 读取手段，占位空串（不参与判定）
    pub chip_uid: String,
    pub steps: Vec<Gh3220StepResult>,
    pub csv_path: Option<String>,
}

/// 进度事件（供前端订阅）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220FactoryProgress {
    pub status: Gh3220FactoryStatus,
    pub current: String,
    pub index: usize,
    pub total: usize,
    pub progress: f32,
    pub message: String,
}

/// 处于运行中的一轮
#[derive(Debug, Default)]
struct RunState {
    status: Gh3220FactoryStatus,
    current: String,
    index: usize,
    total: usize,
    message: String,
}

pub struct Gh3220FactoryDriver {
    manager: Arc<Gh3220Manager>,
    state: Mutex<RunState>,
    result: Mutex<Option<Gh3220FactoryResult>>,
    cancel: AtomicBool,
}

impl Gh3220FactoryDriver {
    pub fn new(manager: Arc<Gh3220Manager>) -> Self {
        Self {
            manager,
            state: Mutex::new(RunState::default()),
            result: Mutex::new(None),
            cancel: AtomicBool::new(false),
        }
    }

    pub fn status(&self) -> Gh3220FactoryProgress {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Gh3220FactoryProgress {
            status: state.status,
            current: state.current.clone(),
            index: state.index,
            total: state.total,
            progress: if state.total == 0 {
                0.0
            } else {
                state.index as f32 / state.total as f32
            },
            message: state.message.clone(),
        }
    }

    pub fn result(&self) -> Option<Gh3220FactoryResult> {
        self.result.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn request_stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// 校验配置文件（YAML + ini），不触达设备
    pub fn validate_files(config_path: &str, ini_path: Option<&str>) -> Gh3220ValidateReport {
        let mut report = Gh3220ValidateReport::default();

        let text = match std::fs::read_to_string(config_path) {
            Ok(text) => text,
            Err(e) => {
                report.errors.push(format!("读取配置失败: {e}"));
                return report;
            }
        };

        let config = match Gh3220FactoryConfig::from_yaml(&text) {
            Ok(config) => config,
            Err(e) => {
                report.errors.push(e);
                return report;
            }
        };

        report.project = Some(config.project.clone());
        report.total_tests = config.tests.len();
        report.enabled_tests = config.enabled_tests().len();
        report.errors.extend(config.validate());

        let ini_path = ini_path.map(|s| s.to_string()).or_else(|| config.device_setup.ini.clone());
        if let Some(path) = ini_path {
            match std::fs::read_to_string(&path) {
                Ok(text) => match GhIniConfig::parse(&text) {
                    Ok(ini) => {
                        report.ini_summary = Some(ini.product_summary());
                        report.ini_tables = ini
                            .tables
                            .iter()
                            .map(|t| format!("[{}] {} 条", t.name, t.regs.len()))
                            .collect();
                        report.ini_warnings = ini.warnings.clone();
                        report.errors.extend(ini.cross_check());
                        report.ini_path = Some(path);
                    }
                    Err(e) => report.errors.push(format!("ini 解析失败: {e}")),
                },
                Err(e) => report.errors.push(format!("读取 ini 失败: {e}")),
            }
        }

        report
    }

    /// 执行一轮产测
    pub async fn run(&self, config: Gh3220FactoryConfig) -> Gh3220FactoryResult {
        self.cancel.store(false, Ordering::SeqCst);
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            *state = RunState {
                status: Gh3220FactoryStatus::Running,
                current: String::new(),
                index: 0,
                total: config.enabled_tests().len(),
                message: "准备中".to_string(),
            };
        }

        let started_at_ms = now_ms();
        let mut steps: Vec<Gh3220StepResult> = Vec::new();
        let mut fatal: Option<String> = None;

        // 1. 设备准备（配置下发 + WORK_MODE + START）
        let snapshot = match self.prepare(&config).await {
            Ok(snapshot) => snapshot,
            Err(e) => {
                fatal = Some(e.clone());
                DeviceSnapshot::default()
            }
        };

        // 2. 逐测项
        if fatal.is_none() {
            let enabled = config.enabled_tests();
            for (index, item) in enabled.iter().enumerate() {
                if self.cancel.load(Ordering::SeqCst) {
                    self.set_message("已请求停止");
                    break;
                }
                self.set_current(&item.name, index, enabled.len(), "执行中");
                let step = self.run_item(item, &config).await;
                let failed = !step.pass;
                steps.push(step);
                if failed && config.fail_action == FailAction::Stop {
                    self.set_message("测项失败，按 fail_action=stop 中止");
                    break;
                }
            }
        }

        // 3. 收尾：只 READ STOP 一次
        if let Err(e) = self.teardown(config.func_mask()).await {
            if fatal.is_none() {
                fatal = Some(e);
            }
        }

        let finished_at_ms = now_ms();
        let cancelled = self.cancel.load(Ordering::SeqCst);
        let all_pass = fatal.is_none() && steps.iter().all(|s| s.pass) && !steps.is_empty();
        let overall = if all_pass { "PASS" } else { "FAIL" };

        let mut result = Gh3220FactoryResult {
            chip: "gh3220".to_string(),
            project: config.project.clone(),
            overall: overall.to_string(),
            error_code: fatal.as_ref().map(|_| "GH3220_FACTORY_RUN_FAILED".to_string()),
            error_message: fatal.clone(),
            started_at_ms,
            finished_at_ms,
            device_info: snapshot.summary(),
            fw_version: snapshot.fw_version.clone(),
            chip_version: snapshot.chip_version.clone(),
            opened_func: snapshot.opened_func,
            chip_uid: String::new(),
            steps,
            csv_path: None,
        };

        // 4. 结果落盘
        match write_result_csv(&result) {
            Ok(path) => result.csv_path = Some(path.to_string_lossy().to_string()),
            Err(e) => {
                result.error_message = Some(match result.error_message {
                    Some(existing) => format!("{existing}; 结果写盘失败: {e}"),
                    None => format!("结果写盘失败: {e}"),
                });
            }
        }

        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.status = if cancelled {
                Gh3220FactoryStatus::Stopped
            } else if all_pass {
                Gh3220FactoryStatus::Completed
            } else {
                Gh3220FactoryStatus::Failed
            };
            state.index = state.total;
            state.message = format!("产测结束: {overall}");
        }
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
        result
    }

    async fn prepare(&self, config: &Gh3220FactoryConfig) -> Result<DeviceSnapshot, String> {
        // 1) 芯片控制动作（wakeup 会清 WORK_MODE，必须最先执行）
        for action in &config.device_setup.chip_actions {
            let normalized = match action.as_str() {
                "wakeup" => "wakeup",
                "sleep" => "sleep",
                "soft-reset" | "soft_reset" => "soft-reset",
                "hard-reset" | "hard_reset" => "hard-reset",
                other => return Err(format!("未知芯片控制动作 `{other}`")),
            };
            let status = self
                .manager
                .chip_ctrl(normalized)
                .await
                .map_err(|e| format!("芯片控制 {action} 失败: {e}"))?;
            if status != 0 {
                return Err(format!("芯片控制 {action} 返回状态 {status}"));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        // 2) ini → 寄存器表 → 分批下发
        if let Some(ini_path) = &config.device_setup.ini {
            let text = std::fs::read_to_string(ini_path)
                .map_err(|e| format!("读取 ini 失败（{ini_path}）: {e}"))?;
            let ini = GhIniConfig::parse(&text).map_err(|e| format!("ini 解析失败: {e}"))?;
            let cross_errors = ini.cross_check();
            if !cross_errors.is_empty() {
                return Err(format!("ini 校验失败: {}", cross_errors.join("; ")));
            }
            let regs = ini
                .to_reg_list(&[crate::factory::ini::IniRegSource::RegisterTables])
                .map_err(|e| format!("生成寄存器下发列表失败: {e}"))?;
            self.set_message(&format!("下发 {} 条寄存器", regs.len()));
            let status = self
                .manager
                .load_reg_list_entries(regs)
                .await
                .map_err(|e| format!("下发寄存器表失败: {e}"))?;
            if status != 0 {
                return Err(format!("下发寄存器表返回状态 {status}"));
            }
        }

        let func_mask = config.func_mask();
        if func_mask != 0 {
            // 3) WORK_MODE（START 的前置条件）
            let mode = config.device_setup.work_mode.unwrap_or(2);
            self.set_message("设置 WORK_MODE");
            let status = self
                .manager
                .set_work_mode(mode, func_mask)
                .await
                .map_err(|e| format!("set_work_mode 失败: {e}"))?;
            if status != 0 {
                return Err(format!("set_work_mode 返回状态 {status}"));
            }

            // 4) START（成功后自动进入采集运行时，CSV 会照常写）
            self.set_message("启动采样");
            let status = self
                .manager
                .start(func_mask, 0)
                .await
                .map_err(|e| format!("start 失败: {e}"))?;
            if status != 0 {
                return Err(format!("start 返回状态 {status}"));
            }
        }

        // 5) 设备信息快照
        let snapshot = match self.manager.device_info().await {
            Ok(info) => DeviceSnapshot {
                fw_version: info.fw_version.clone(),
                protocol_version: info.protocol_version.clone(),
                chip_version: info.chip_version.clone(),
                driver_version: info.driver_version.clone(),
                opened_func: info.opened_func,
                max_len: info.max_len,
                link_ok: info.link_ok,
            },
            Err(e) => {
                return Err(format!("读取设备信息失败: {e}"));
            }
        };
        Ok(snapshot)
    }

    async fn teardown(&self, func_mask: u32) -> Result<(), String> {
        self.set_message("停止采样");
        if func_mask != 0 {
            // 真机 STOP 后需要复位才能再次 START，因此整轮只发一次 STOP
            if let Err(e) = self.manager.stop(func_mask).await {
                eprintln!("[gh3220 factory] stop 失败（忽略）: {e}");
            }
        }
        Ok(())
    }

    async fn run_item(&self, item: &Gh3220TestItem, _config: &Gh3220FactoryConfig) -> Gh3220StepResult {
        let kind = TestKind::parse(&item.kind).unwrap_or(TestKind::DeviceInfo);
        let unit = item.unit.clone();

        let (pass, message, samples, channels) = match kind {
            TestKind::DeviceInfo => match self.manager.device_info().await {
                Ok(info) => {
                    let pass = !info.fw_version.is_empty() && info.link_ok;
                    let message = format!(
                        "FW {} · Protocol {} · Chip {} · Drv {} · link_ok={}",
                        info.fw_version,
                        info.protocol_version,
                        info.chip_version,
                        info.driver_version,
                        info.link_ok
                    );
                    (pass, message, 1, Vec::new())
                }
                Err(e) => (false, format!("读取设备信息失败: {e}"), 0, Vec::new()),
            },
            TestKind::OpenedFunc => match self.manager.device_info().await {
                Ok(info) => {
                    let expect = item
                        .global_threshold
                        .as_ref()
                        .and_then(|t| t.value)
                        .map(|v| v as u32)
                        .or(item.function_id.map(function_bit))
                        .unwrap_or(0);
                    let ok = expect == 0 || (info.opened_func & expect) == expect;
                    let mut names = Vec::new();
                    for id in 0..32u8 {
                        if function_bit(id) & info.opened_func != 0 {
                            names.push(function_name(id));
                        }
                    }
                    (
                        ok,
                        format!("openedFunc=0x{:08X} → {}", info.opened_func, names.join(",")),
                        1,
                        Vec::new(),
                    )
                }
                Err(e) => (false, format!("读取设备信息失败: {e}"), 0, Vec::new()),
            },
            TestKind::AgcGainCheck => {
                let outcome = self
                    .collect(item, CollectSource::AgcGainKohm, Statistic::Mean, 1)
                    .await;
                let expected = item.expect_gain.clone().unwrap_or_default();
                let max_switch = item.max_switch.unwrap_or(0);
                let mut channels = Vec::new();
                let mut pass = true;
                for (index, value) in outcome.values.iter().enumerate() {
                    let ok = match (value, expected.is_empty()) {
                        (Some(kohm), false) => expected
                            .iter()
                            .any(|g| {
                                gh_uprotocol::agc::AgcInfo::parse(gain_only(*g)).tia_gain_kohm()
                                    == Some(*kohm as u16)
                            }),
                        (Some(_), true) => true,
                        _ => false,
                    };
                    pass &= ok;
                    channels.push(ChannelEvaluationResult {
                        channel_index: index,
                        value: *value,
                        pass: ok,
                        threshold_display: if expected.is_empty() {
                            "any gain".to_string()
                        } else {
                            format!("gain ∈ {expected:?}")
                        },
                        operator: "∈".to_string(),
                        threshold_value: None,
                        threshold_range: None,
                        description: None,
                    });
                }
                if outcome.gain_switches > max_switch {
                    pass = false;
                }
                let message = format!(
                    "增益切换 {} 次（上限 {}）{}",
                    outcome.gain_switches,
                    max_switch,
                    outcome.note.unwrap_or_default()
                );
                (pass, message, outcome.samples, channels)
            }
            TestKind::RegProbe => {
                let reads = item.reads.clone().unwrap_or_default();
                let mut channels = Vec::new();
                let mut pass = true;
                for probe in reads {
                    let mask = probe.mask.unwrap_or(0xFFFF);
                    let expected = probe.expected.unwrap_or(0);
                    match self.manager.reg_read(probe.addr, 1).await {
                        Ok(values) => {
                            let actual = values.first().copied().unwrap_or(0);
                            let ok = (actual & mask) == (expected & mask);
                            pass &= ok;
                            channels.push(ChannelEvaluationResult {
                                channel_index: probe.addr as usize,
                                value: Some(actual as f64),
                                pass: ok,
                                threshold_display: format!("0x{expected:04X} (mask 0x{mask:04X})"),
                                operator: "=".to_string(),
                                threshold_value: Some(expected as f64),
                                threshold_range: None,
                                description: None,
                            });
                        }
                        Err(e) => {
                            pass = false;
                            channels.push(ChannelEvaluationResult {
                                channel_index: probe.addr as usize,
                                value: None,
                                pass: false,
                                threshold_display: "--".to_string(),
                                operator: "=".to_string(),
                                threshold_value: None,
                                threshold_range: None,
                                description: Some(format!("回读失败: {e}")),
                            });
                        }
                    }
                }
                (pass, format!("回读 {} 个寄存器", channels.len()), channels.len(), channels)
            }
            TestKind::PackageTest => {
                let payload = item.payload_hex.clone().unwrap_or_default();
                let bytes = super::types::parse_hex(&payload).unwrap_or_default();
                if bytes.is_empty() {
                    (false, "package_test 的 payload_hex 无效".to_string(), 0, Vec::new())
                } else {
                    match self.manager.package_test(&payload).await {
                        Ok(response) => {
                            let echo = response.starts_with(&bytes);
                            let preview = response
                                .iter()
                                .take(16)
                                .map(|b| format!("{b:02X}"))
                                .collect::<Vec<_>>()
                                .join(" ");
                            (true, format!("包测试回包 {preview} (echo={echo})"), 1, Vec::new())
                        }
                        Err(e) => (false, format!("包测试失败: {e}"), 0, Vec::new()),
                    }
                }
            }
            _ => {
                let source = match kind {
                    TestKind::AlgoDirect => CollectSource::Algo {
                        index: item.index.unwrap_or(0),
                    },
                    TestKind::RawStatistic => CollectSource::Raw,
                    TestKind::AgcStatistic => match item.field.as_deref().unwrap_or("drv_sum_ma") {
                        "drv0_ma" => CollectSource::AgcDrv0Ma,
                        "drv1_ma" => CollectSource::AgcDrv1Ma,
                        _ => CollectSource::AgcDrvSumMa,
                    },
                    TestKind::FieldStatistic => {
                        if item.source_field.as_deref() == Some("temp") {
                            CollectSource::Temp
                        } else {
                            CollectSource::Cap
                        }
                    }
                    _ => CollectSource::Raw,
                };
                let statistic = item
                    .statistic
                    .as_deref()
                    .and_then(Statistic::parse)
                    .unwrap_or(Statistic::Mean);
                let min_samples = item.min_samples.unwrap_or(1);
                let outcome = self.collect(item, source, statistic, min_samples).await;

                if !outcome.complete {
                    (
                        false,
                        outcome.note.clone().unwrap_or_else(|| "采样不足".to_string()),
                        outcome.samples,
                        Vec::new(),
                    )
                } else {
                    let mut evaluation = TestEvaluationResult {
                        test_name: item.name.clone(),
                        enabled: true,
                        pass: true,
                        channel_results: Vec::new(),
                        message: String::new(),
                        description: item.description.clone(),
                        unit: item.unit.clone(),
                    };
                    evaluate_measurements(
                        &mut evaluation,
                        &outcome.values,
                        item.global_threshold.as_ref(),
                        item.channel_rules.as_deref(),
                    );
                    (
                        evaluation.pass,
                        format!("{}（{} 个采样）", evaluation.message, outcome.samples),
                        outcome.samples,
                        evaluation.channel_results,
                    )
                }
            }
        };

        Gh3220StepResult {
            name: item.name.clone(),
            kind: kind.as_str().to_string(),
            enabled: item.enabled,
            pass,
            message,
            unit,
            samples,
            channels,
        }
    }

    async fn collect(
        &self,
        item: &Gh3220TestItem,
        source: CollectSource,
        statistic: Statistic,
        min_samples: usize,
    ) -> super::factory_collector::CollectOutcome {
        let mut spec = CollectSpec::new(item.function_id.unwrap_or(0), source);
        spec.statistic = statistic;
        spec.window_ms = item.window_ms.unwrap_or(5_000);
        spec.skip_ms = item.skip_ms.unwrap_or(0);
        spec.min_samples = min_samples;

        let sink: crate::gh3220::manager::FactorySink =
            Arc::new(Mutex::new(Some(StepCollector::new(spec.clone()))));
        self.manager.set_factory_sink(Some(sink.clone()));

        let deadline = Instant::now() + Duration::from_millis(spec.window_ms + spec.skip_ms + 2_000);
        while Instant::now() < deadline {
            if self.cancel.load(Ordering::SeqCst) {
                break;
            }
            let (elapsed, samples) = {
                let guard = sink.lock().unwrap_or_else(|e| e.into_inner());
                match guard.as_ref() {
                    Some(collector) => (collector.elapsed_ms(), collector.samples()),
                    None => break,
                }
            };
            if elapsed >= spec.window_ms && samples >= spec.min_samples {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        self.manager.set_factory_sink(None);
        let collector = sink
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        match collector {
            Some(collector) => collector.finish(),
            None => super::factory_collector::CollectOutcome::default(),
        }
    }

    fn set_current(&self, name: &str, index: usize, total: usize, message: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.current = name.to_string();
        state.index = index;
        state.total = total;
        state.message = message.to_string();
    }

    fn set_message(&self, message: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.message = message.to_string();
    }
}

/// 校验报告
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220ValidateReport {
    pub project: Option<String>,
    pub total_tests: usize,
    pub enabled_tests: usize,
    pub ini_path: Option<String>,
    pub ini_summary: Option<String>,
    pub ini_tables: Vec<String>,
    pub ini_warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// 设备信息快照
#[derive(Debug, Clone, Default)]
struct DeviceSnapshot {
    fw_version: String,
    protocol_version: String,
    chip_version: String,
    driver_version: String,
    opened_func: u32,
    max_len: u8,
    link_ok: bool,
}

impl DeviceSnapshot {
    fn summary(&self) -> String {
        format!(
            "FW {} · Protocol {} · Chip {} · Drv {} · maxLen {} · link_ok {}",
            self.fw_version,
            self.protocol_version,
            self.chip_version,
            self.driver_version,
            self.max_len,
            self.link_ok
        )
    }
}

/// 构造只含增益档的 AgcInfo（用于把 expect_gain 的档位换成电阻值比较）
fn gain_only(gain: u8) -> u32 {
    gain as u32
}

/// 逐通道判定（复用 GH3036 的语义：全局阈值 + 通道规则，缺测判失败）
pub fn evaluate_measurements(
    evaluation: &mut TestEvaluationResult,
    values: &[Option<f64>],
    global: Option<&ThresholdConfig>,
    rules: Option<&[ChannelRule]>,
) {
    if values.is_empty() {
        evaluation.pass = false;
        evaluation.message = "No measurements".to_string();
        return;
    }

    let unit = evaluation.unit.clone().unwrap_or_default();
    let mut all_pass = true;
    let mut failed = Vec::new();

    for (index, value) in values.iter().enumerate() {
        let rule = rules.and_then(|rules| rules.iter().find(|r| r.applies_to(index)));
        let threshold = rule.map(|r| &r.threshold).or(global);
        let (pass, display, operator, threshold_value, threshold_range, description) =
            match threshold {
                Some(t) => (
                    value.is_some_and(|v| t.operator.evaluate(v, t)),
                    t.to_display_text(&unit),
                    t.operator.display_symbol().to_string(),
                    t.value,
                    t.range,
                    t.description.clone(),
                ),
                None => (
                    value.is_some(),
                    format!("requires a reading {unit}"),
                    ThresholdOperator::Present.display_symbol().to_string(),
                    None,
                    None,
                    None,
                ),
            };
        all_pass &= pass;
        if !pass {
            failed.push(index);
        }
        evaluation.channel_results.push(ChannelEvaluationResult {
            channel_index: index,
            value: *value,
            pass,
            threshold_display: display,
            operator,
            threshold_value,
            threshold_range,
            description,
        });
    }

    evaluation.pass = all_pass;
    if failed.is_empty() {
        evaluation.message = "PASS".to_string();
    } else {
        let detail = failed
            .iter()
            .take(5)
            .filter_map(|index| {
                values
                    .get(*index)
                    .and_then(|v| v.map(|v| format!("CH{index}={v}")))
            })
            .collect::<Vec<_>>()
            .join(" ");
        evaluation.message = format!("FAIL: 通道 {failed:?} 超限 {detail}");
    }
}

/// 结果 CSV 路径：`<CSV 根目录>/factory/factory_gh3220_<project>_<YYYY-MM-DD>.csv`
pub fn result_csv_path(root: &std::path::Path, project: &str) -> std::path::PathBuf {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    root.join("factory")
        .join(format!("factory_gh3220_{}_{}.csv", sanitize(project), today))
}

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

/// 追加一行到结果 CSV（首次写表头）
pub fn write_result_csv(result: &Gh3220FactoryResult) -> std::io::Result<std::path::PathBuf> {
    let root = gh3220_csv_root();
    let path = result_csv_path(&root, &result.project);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let exists = path.exists();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    use std::io::Write;

    if !exists {
        writeln!(
            file,
            "timestamp,datetime,overall_result,error_code,device_info,fw_version,chip_version,opened_func,chip_uid,steps"
        )?;
    }
    let steps = result
        .steps
        .iter()
        .map(|s| format!("{}:{}", s.name, if s.pass { "PASS" } else { "FAIL" }))
        .collect::<Vec<_>>()
        .join("|");
    writeln!(
        file,
        "{},{},{},{},{},{},{},{},{},{}",
        result.started_at_ms,
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        result.overall,
        result.error_code.clone().unwrap_or_default(),
        quote(&result.device_info),
        result.fw_version,
        result.chip_version,
        result.opened_func,
        result.chip_uid,
        quote(&steps)
    )?;
    file.flush()?;
    Ok(path)
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "'").replace('\n', " "))
}

/// CSV 根目录（与数据 CSV 共用同一份配置）
fn gh3220_csv_root() -> std::path::PathBuf {
    crate::state::types::default_csv_output_dir().into()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_yaml() -> &'static str {
        r#"
project: "GH3220"
chip: gh3220
failAction: stop
deviceSetup:
  ini: null
  workMode: 2
  chipActions: []
tests:
  chip_info:
    type: device_info
  hr_accuracy:
    type: algo_direct
    functionId: 1
    index: 0
    windowMs: 1000
    unit: bpm
    globalThreshold:
      operator: range
      range: [45, 120]
  led_current:
    type: agc_statistic
    functionId: 1
    field: drv0_ma
    statistic: mean
    windowMs: 1000
    globalThreshold:
      operator: range
      range: [5.0, 40.0]
"#
    }

    #[test]
    fn parses_yaml_and_expands_tests_in_order() {
        let config = Gh3220FactoryConfig::from_yaml(sample_yaml()).unwrap();
        assert_eq!(config.project, "GH3220");
        assert_eq!(config.tests.len(), 3);
        assert_eq!(config.tests[0].name, "chip_info");
        assert_eq!(config.tests[1].name, "hr_accuracy");
        assert!(config.validate().is_empty(), "{:?}", config.validate());
    }

    #[test]
    fn func_mask_covers_all_enabled_tests() {
        let config = Gh3220FactoryConfig::from_yaml(sample_yaml()).unwrap();
        // HR(id=1) → 0x2
        assert_eq!(config.func_mask(), 0x2);
    }

    #[test]
    fn unknown_type_is_rejected_at_parse() {
        let yaml = "project: X\ntests:\n  bad:\n    type: not_a_kind\n";
        let err = Gh3220FactoryConfig::from_yaml(yaml).unwrap_err();
        assert!(err.contains("不受支持"), "{err}");
    }

    #[test]
    fn validation_requires_collection_params() {
        let yaml = r#"
project: X
tests:
  bad_algo:
    type: algo_direct
"#;
        let config = Gh3220FactoryConfig::from_yaml(yaml).unwrap();
        let errors = config.validate();
        assert!(errors.iter().any(|e| e.contains("function_id")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("index")), "{errors:?}");
    }

    #[test]
    fn disabled_tests_are_excluded() {
        let yaml = r#"
project: X
tests:
  a:
    type: device_info
    enabled: false
  b:
    type: device_info
"#;
        let config = Gh3220FactoryConfig::from_yaml(yaml).unwrap();
        assert_eq!(config.tests.len(), 2);
        assert_eq!(config.enabled_tests().len(), 1);
    }

    #[test]
    fn evaluate_measurements_uses_global_then_channel_rules() {
        let mut evaluation = TestEvaluationResult {
            test_name: "t".to_string(),
            enabled: true,
            pass: true,
            channel_results: Vec::new(),
            message: String::new(),
            description: None,
            unit: Some("LSB".to_string()),
        };
        let global = ThresholdConfig {
            operator: ThresholdOperator::Lt,
            value: Some(5000.0),
            range: None,
            description: None,
        };
        let rules = vec![ChannelRule {
            channels: vec![0],
            threshold: ThresholdConfig {
                operator: ThresholdOperator::Lt,
                value: Some(100.0),
                range: None,
                description: None,
            },
        }];

        // CH0 触发通道规则失败，CH1 用全局阈值通过
        evaluate_measurements(
            &mut evaluation,
            &[Some(200.0), Some(1000.0)],
            Some(&global),
            Some(&rules),
        );
        assert!(!evaluation.pass);
        assert!(!evaluation.channel_results[0].pass);
        assert!(evaluation.channel_results[1].pass);

        // 缺测判失败，不判「合格」
        let mut missing = TestEvaluationResult {
            test_name: "t".to_string(),
            enabled: true,
            pass: true,
            channel_results: Vec::new(),
            message: String::new(),
            description: None,
            unit: None,
        };
        evaluate_measurements(&mut missing, &[None], Some(&global), None);
        assert!(!missing.pass);

        // 空数组永不判合格
        let mut empty = TestEvaluationResult {
            test_name: "t".to_string(),
            enabled: true,
            pass: true,
            channel_results: Vec::new(),
            message: String::new(),
            description: None,
            unit: None,
        };
        evaluate_measurements(&mut empty, &[], Some(&global), None);
        assert!(!empty.pass);
    }

    #[test]
    fn result_csv_path_includes_chip_and_project() {
        let root = std::path::Path::new("D:/ComBridge/data");
        let path = result_csv_path(root, "EVT P1/测试");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("factory_gh3220_EVT_P1_"), "{name}");
        assert!(!name.contains('/'), "文件名不能带路径分隔符: {name}");
        assert_eq!(path.parent().unwrap(), root.join("factory"));
    }

    #[test]
    fn test_kind_round_trips() {
        for kind in [
            TestKind::DeviceInfo,
            TestKind::OpenedFunc,
            TestKind::AlgoDirect,
            TestKind::RawStatistic,
            TestKind::AgcStatistic,
            TestKind::AgcGainCheck,
            TestKind::FieldStatistic,
            TestKind::RegProbe,
            TestKind::PackageTest,
        ] {
            assert_eq!(TestKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(TestKind::parse("nope"), None);
    }

    #[test]
    fn function_bit_matches_protocol_mask() {
        assert_eq!(function_bit(0), 0x0001); // ADT
        assert_eq!(function_bit(1), 0x0002); // HR
        assert_eq!(function_bit(2), 0x0004); // HRV
        assert_eq!(function_bit(6), 0x0040); // SPO2
    }
}
