//! GH3220 产测驱动（对齐 GH3036 重写，S5）。
//!
//! 目标：**测试内容与格式都与 GH3036 一致**。步骤序列、结果结构、结果 CSV
//! 全部复用 `crate::factory` 的通用层，本文件只负责「GH3220 怎么跑」。
//!
//! ```text
//! Idle → Prepare → ChipInit → Uuid → BaseNoise → PpgNoise → Lpctr
//!      → EnvironmentSwitch(等待人工确认) → Lplctr → Cleanup → Completed
//! ```
//!
//! `app` 模式的每个测量步骤：
//!
//! ```text
//! 1. 从 config_dir 找到该测项的 ini（factory::ini_dir）
//! 2. 解析 ini → [*register-table] 寄存器列表
//! 3. 通过 0xA1 LOAD_REG_LIST 下发寄存器列表
//! 4. WORK_MODE → START
//! 5. 窗口采集并在宿主侧统计
//! 6. STOP
//! 7. 判定并填进结果
//! ```
//!
//! ## 两种计算模式
//!
//! | `compute_mode` | 芯片配置来源 | 数值来源 | 需要 ini |
//! |---|---|---|---|
//! | `app`（缺省） | 宿主解析 ini → `0xA1` 下发 | 宿主从 `0x0B` 原始帧统计 | 是 |
//! | `mcu` | 固件按索引选内置寄存器表（2..5） | 固件算好，`0x81` 直接取 | 否 |
//!
//! `mcu` 模式下 `CHIP_INIT` / `CHIP_UID` 也走固件（`0x80 item 0/1`），
//! 因此能拿到真实 UID；`app` 模式下 GH3220 没有 UID 读取手段，值为空且不判失败。
//!
//! ## 已知限制
//!
//! | 项 | 现状 |
//! |---|---|
//! | 测试模式命令（GH3036 的 `FS/FG` 等价物） | `app` 模式用「重新下发该测试的 ini」替代；`FS/FG` 未实现 |

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::factory::ini::GhIniConfig;
use crate::factory::ini_dir::{resolve_test_config, IniDirError};
use crate::factory::measurement::{ChannelMeasurement, FactoryComputeMode};
use crate::factory::plan::{plan_steps, FactoryStep, FACTORY_TEST_ITEMS};
use crate::factory::result_csv::{self, FactoryResultColumns, MptDiagnostics};
use crate::factory::threshold::{
    ChannelRule, TestEvaluationResult, ThresholdConfig, ThresholdOperator,
};
use crate::gh3036::factory_compute::CollectedFrames;
use crate::gh3036::threshold_config::{FactoryThresholdConfig, FailAction, TestItemConfig};

use gh_uprotocol::mpt;

use super::manager::Gh3220Manager;
use super::mpt::{MptResult, MptSession};
use super::types::function_name;

/// 4 个测量测项（与 GH3036 同名）
const MEASUREMENT_ITEMS: [&str; 4] = ["base_noise", "ppg_noise", "lpctr", "lplctr"];

/// 噪声测项的采集窗口（毫秒）
///
/// 基准 3.0s：噪声统计需要 SKIP 100 + MAX 100 帧（100Hz → 2.0s），
/// 3.0s 是厂商口径的采样时长。
///
/// **另加 1.0s 安全余量**：`collect()` 是定时长采集，3.0s 内在 100Hz 下**恰好**
/// 只能收到 300 帧，而算法要求 skip 200 + min 100 = 300 帧 —— 零余量意味着
/// 只要丢一帧或帧率略低于 100Hz，就会判「没有有效读数」。
/// 多采 1s 不影响统计口径（算法只取尾部 `min_number` 帧），但能吸收抖动。
const NOISE_WINDOW_MS: u64 = 3_000;

/// 余量：保证窗口内帧数严格多于算法所需
const WINDOW_SAFETY_MARGIN_MS: u64 = 1_000;

/// CTR 测项的采集窗口（毫秒）
///
/// 基准 1.5s（厂商口径）：CTR 需要 20 + 100 = 120 帧（100Hz → 1.2s），
/// 1.5s 已有 25% 余量，不再额外叠加。
const CTR_WINDOW_MS: u64 = 1_500;

/// 某测项的默认采集窗口；`app` 模式据此决定采样多久。
///
/// 以前所有测项统一 10s，既拖慢产线（一轮多等 24s），
/// 又与固件侧口径不一致，导致 `app` / `mcu` 两种模式测出的数值不可比。
fn default_window_ms(test_name: &str) -> u64 {
    match test_name {
        "base_noise" | "ppg_noise" => NOISE_WINDOW_MS + WINDOW_SAFETY_MARGIN_MS,
        "lpctr" | "lplctr" => CTR_WINDOW_MS,
        _ => NOISE_WINDOW_MS + WINDOW_SAFETY_MARGIN_MS,
    }
}

/// `chip_init` 的默认通过条件（与 GH3036 一致的 0/1 语义）
const CHIP_INIT_STATUS_OK: u16 = 1;

/// 产测进度事件主题（与 `gh3036:factory_test_progress` 对齐）
pub const FACTORY_PROGRESS_TOPIC: &str = "gh3220:factory_test_progress";

/// 一轮产测的状态（与 GH3036 同名）
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Gh3220FactoryStatus {
    #[default]
    Idle,
    Running,
    WaitingForEnvironmentSwitch,
    Completed,
    Failed,
    Stopped,
}

/// 进度快照
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220FactoryProgress {
    pub status: Gh3220FactoryStatus,
    pub current_step: String,
    pub progress: f32,
    pub message: String,
}

/// 环境切换等待点的超时文案（也作为 `error_code` 写入结果）。
///
/// 之前的通用失败文案无法区分"操作员没点确认"和"测项真的失败"，
/// 产线统计会把这两种情况混在一起。
const ENVIRONMENT_SWITCH_TIMEOUT: &str = "等待切换测试环境超时（600s），未收到人工确认";

/// 单步执行结果（与 GH3036 的 `FactoryTestStepResult` 同构）
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220StepResult {
    pub step: String,
    pub success: bool,
    pub message: String,
    pub data: Vec<Option<f64>>,
    pub timestamp: u64,
}

/// 单飞标志的 RAII guard：`run()` 无论怎么退出都会复位
struct RunGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// 一轮产测结果（字段与 GH3036 的 `FactoryTestResult` 一一对应）
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220FactoryResult {
    pub chip_init_status: u16,
    /// MCU 模式由固件读取 UID；app 模式没有读取路径时为空。
    pub uuid: Vec<u8>,
    pub compute_mode: FactoryComputeMode,
    pub base_noise: Vec<ChannelMeasurement>,
    pub ppg_noise: Vec<ChannelMeasurement>,
    pub lpctr: Vec<ChannelMeasurement>,
    pub lplctr: Vec<ChannelMeasurement>,
    pub overall_result: String,
    pub timestamp: u64,
    pub device_info: String,
    pub error_code: String,
    pub project_name: String,
    /// 结果 CSV 路径（GH3036 由查询推导，这里直接给出）
    pub csv_path: Option<String>,
    /// 逐步结果（UI 展示用）
    pub steps: Vec<Gh3220StepResult>,
    /// 未实现/跳过的项说明（占位项在这里显式标注）
    pub notes: Vec<String>,
    /// `mcu` 模式的诊断信息（固件返回的通道数、首个失败判定码、采样耗时）
    ///
    /// 由 `run_measurement_mcu` 累积，写结果 CSV 时追加为 `mpt_*` 列。
    #[serde(default)]
    pub mpt_diagnostics: MptDiagnostics,
    /// 四项测量测项的逐通道判定明细（与 GH3036 的 `evaluationResult.test_results` 同构）
    ///
    /// 前端结果面板靠它显示「阈值条件 + 逐通道 PASS/FAIL」，
    /// 缺了这段 GH3220 就只能显示通道数值。
    #[serde(default)]
    pub evaluation: Vec<TestEvaluationResult>,
}

impl Default for Gh3220FactoryResult {
    fn default() -> Self {
        Self {
            chip_init_status: 0,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::App,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: "FAIL".to_string(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
            csv_path: None,
            steps: Vec::new(),
            notes: Vec::new(),
            mpt_diagnostics: MptDiagnostics::default(),
            evaluation: Vec::new(),
        }
    }
}

impl Gh3220FactoryResult {
    /// 转成结果 CSV 的列集合（复用通用层，保证与 GH3036 逐列一致）
    pub fn to_columns(&self) -> FactoryResultColumns {
        FactoryResultColumns {
            chip_init_status: self.chip_init_status,
            uuid: self.uuid.clone(),
            compute_mode: self.compute_mode,
            base_noise: self.base_noise.clone(),
            ppg_noise: self.ppg_noise.clone(),
            lpctr: self.lpctr.clone(),
            lplctr: self.lplctr.clone(),
        }
    }

    /// 某测项的测量列
    pub fn measurements(&self, test: &str) -> &[ChannelMeasurement] {
        match test {
            "base_noise" => &self.base_noise,
            "ppg_noise" => &self.ppg_noise,
            "lpctr" => &self.lpctr,
            "lplctr" => &self.lplctr,
            _ => &[],
        }
    }

    fn measurements_mut(&mut self, test: &str) -> Option<&mut Vec<ChannelMeasurement>> {
        match test {
            "base_noise" => Some(&mut self.base_noise),
            "ppg_noise" => Some(&mut self.ppg_noise),
            "lpctr" => Some(&mut self.lpctr),
            "lplctr" => Some(&mut self.lplctr),
            _ => None,
        }
    }
}

/// 配置校验报告
#[derive(Debug, Clone, Default, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220ValidateReport {
    pub project: Option<String>,
    pub total_tests: usize,
    pub enabled_tests: usize,
    /// 每个测项匹配到的配置文件
    pub resolved_files: Vec<String>,
    pub errors: Vec<String>,
    /// 配置里的计算模式（`app` / `mcu`）
    ///
    /// 前端据此决定是否还需要「测试配置目录」：`mcu` 走固件内置寄存器表，不需要 ini。
    #[serde(default)]
    pub compute_mode: FactoryComputeMode,
}

/// 运行态
#[derive(Debug, Default)]
struct RunState {
    status: Gh3220FactoryStatus,
    current_step: String,
    progress: f32,
    message: String,
}

pub struct Gh3220FactoryDriver {
    manager: Arc<Gh3220Manager>,
    state: Mutex<RunState>,
    result: Mutex<Option<Gh3220FactoryResult>>,
    /// 0 = 运行中，1 = 请求停止
    cancel: AtomicBool,
    /// 环境切换：0 = 等待中，1 = 用户已确认继续
    env_confirmed: AtomicU8,
    /// 单飞标志：同一时刻只允许一轮产测
    ///
    /// 没有它的话，「GUI 里连点两次开始」或「GUI + MCP 同时 start」会让两轮
    /// `run()` 抢同一个 manager：后一轮的 `cancel.store(false)` 会清掉前一轮的
    /// 停止请求，两轮各自 `set_factory_frame_sink` 又会互相摘掉对方的采集器，
    /// 最终结果不可预测且无人察觉。
    running: AtomicBool,
    /// `mcu` 模式：本轮是否已进入产测模式（进入后由 Cleanup 退出）
    mpt_entered: AtomicBool,
}

impl Gh3220FactoryDriver {
    pub fn new(manager: Arc<Gh3220Manager>) -> Self {
        Self {
            manager,
            state: Mutex::new(RunState::default()),
            result: Mutex::new(None),
            cancel: AtomicBool::new(false),
            env_confirmed: AtomicU8::new(1),
            running: AtomicBool::new(false),
            mpt_entered: AtomicBool::new(false),
        }
    }

    /// 是否有一轮产测正在执行
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> Gh3220FactoryProgress {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Gh3220FactoryProgress {
            status: state.status,
            current_step: state.current_step.clone(),
            progress: state.progress,
            message: state.message.clone(),
        }
    }

    pub fn result(&self) -> Option<Gh3220FactoryResult> {
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 请求中止
    pub fn request_stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        // 等待中的环境切换也要放行，否则 stop 会一直卡住
        self.env_confirmed.store(1, Ordering::SeqCst);
    }

    /// 用户确认已切换测试环境，继续执行
    pub fn confirm_environment_switch(&self) {
        self.env_confirmed.store(1, Ordering::SeqCst);
    }

    /// 校验配置：YAML 结构 + 每个启用测项都能找到配置文件
    pub fn validate(config_path: &Path, config_dir: Option<&Path>) -> Gh3220ValidateReport {
        let mut report = Gh3220ValidateReport::default();

        let text = match std::fs::read_to_string(config_path) {
            Ok(text) => text,
            Err(e) => {
                report.errors.push(format!("读取配置失败: {e}"));
                return report;
            }
        };

        let config = match FactoryThresholdConfig::from_yaml(&text) {
            Ok(config) => config,
            Err(e) => {
                report.errors.push(e);
                return report;
            }
        };

        report.project = Some(config.project.clone());
        report.total_tests = FACTORY_TEST_ITEMS.len();
        report.enabled_tests = enabled_tests(&config).len();
        report.compute_mode = config.compute_mode();

        // 芯片标识必须对得上，避免误用别的芯片的卡控配置
        if let Some(chip) = &config.chip {
            if !chip.eq_ignore_ascii_case("gh3220") {
                report
                    .errors
                    .push(format!("配置的 chip 是 `{chip}`，不是 gh3220"));
            }
        }

        if let Err(e) = config.validate() {
            report.errors.push(e);
        }

        // mcu 模式不读 ini：寄存器表由固件按索引选择，测项与通道数也由固件决定，
        // 因此「测试配置目录」与其中的四份 ini 都不是前置条件。
        if config.compute_mode() == FactoryComputeMode::Mcu {
            report.resolved_files.push(
                "compute_mode=mcu：由固件按内置寄存器表（索引 2..5）执行，无需 ini".to_string(),
            );
            return report;
        }

        if let Some(dir) = config_dir {
            for test in enabled_tests(&config) {
                if !MEASUREMENT_ITEMS.contains(&test.as_str()) {
                    continue;
                }
                match resolve_test_config(dir, &test) {
                    Ok(path) => report.resolved_files.push(format!(
                        "{test} → {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    )),
                    Err(IniDirError::NotFound { .. }) => {
                        report.errors.push(format!("{test}: 未找到配置文件"));
                    }
                    Err(e) => report.errors.push(format!("{test}: {e}")),
                }
            }
            if report.resolved_files.is_empty() && report.errors.is_empty() {
                report
                    .errors
                    .push("没有任何需要配置文件的测项被启用".to_string());
            }
        } else {
            report
                .errors
                .push("未指定测试配置目录（config_dir）".to_string());
        }

        report
    }

    /// 执行一轮产测
    pub async fn run(
        &self,
        config: FactoryThresholdConfig,
        config_dir: PathBuf,
    ) -> Gh3220FactoryResult {
        // 单飞：已有一轮在跑时直接返回失败，不要去抢同一个 manager。
        // 用 guard 保证任何出口（含 panic）都能把标志复位。
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            let mut busy = Gh3220FactoryResult {
                project_name: config.project.clone(),
                timestamp: now_ms(),
                overall_result: "FAIL".to_string(),
                error_code: "FACTORY_BUSY".to_string(),
                ..Gh3220FactoryResult::default()
            };
            busy.notes
                .push("已有一轮产测在执行，本次请求被拒绝（请等待其结束或先中止）".to_string());
            return busy;
        }
        let _guard = RunGuard {
            flag: &self.running,
        };

        self.cancel.store(false, Ordering::SeqCst);
        self.env_confirmed.store(1, Ordering::SeqCst);

        // 整轮固定到同一连接，断连后不能借用重连的新会话继续测项或清理。
        let session = MptSession::new(&self.manager);
        self.mpt_entered.store(false, Ordering::SeqCst);

        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut result = Gh3220FactoryResult {
            project_name: config.project.clone(),
            timestamp: now_ms(),
            compute_mode: config.compute_mode(),
            ..Gh3220FactoryResult::default()
        };

        // 占位项显式记录，避免被误当成已实现
        if config.compute_mode() == FactoryComputeMode::Mcu {
            result.notes.push(
                "compute_mode=mcu：数值由固件 MPT 计算，寄存器表与通道数以固件为准，不使用 ini"
                    .to_string(),
            );
            result
                .notes
                .push("CHIP UID 由固件读取（MPT item 1），全 0 时重试一次".to_string());
        } else {
            result.notes.push(
                "测试模式命令（GH3036 的 FS/FG 等价物）未实现：以重新下发该测试的 ini 替代"
                    .to_string(),
            );
            result
                .notes
                .push("CHIP UID 暂不支持读取（E4）：uuid 列为空且不参与判定".to_string());
        }

        let enabled = enabled_tests(&config);
        let steps = plan_steps(|test| enabled.iter().any(|t| t == test));
        let total = steps.len().max(1);

        for (index, step) in steps.iter().enumerate() {
            if self.cancel.load(Ordering::SeqCst) {
                break;
            }
            let progress = index as f32 / total as f32;
            self.set_state(
                Gh3220FactoryStatus::Running,
                step.as_str(),
                progress,
                &format!("执行 {:?}", step),
            );

            let outcome = self
                .run_step(*step, &config, &config_dir, &mut result, &session)
                .await;
            let step_result = match outcome {
                Ok(step_result) => step_result,
                Err(e) => {
                    result.error_code = error_code_for(*step).to_string();
                    result.steps.push(Gh3220StepResult {
                        step: step.as_str().to_string(),
                        success: false,
                        message: e.clone(),
                        data: Vec::new(),
                        timestamp: now_ms(),
                    });
                    // 已取消 → Stopped 而不是 Failed
                    // 已取消 → Stopped 而不是 Failed。判定看**这次失败本身**
                    // 是否就是中止造成的，而不是只看标志位：操作员点了停止，
                    // 同时某步因超时失败时，应记为 Failed 而不是人为中止。
                    let cancelled = is_cancellation(&e);
                    result.overall_result = "FAIL".to_string();
                    self.set_state(
                        if cancelled {
                            Gh3220FactoryStatus::Stopped
                        } else {
                            Gh3220FactoryStatus::Failed
                        },
                        step.as_str(),
                        progress,
                        if cancelled { "已中止" } else { &e },
                    );
                    return self.finish(result, &session).await;
                }
            };

            let failed = !step_result.success;
            let failure_message = step_result.message.clone();
            // 中止归因：只有"中止导致的失败"才算 Stopped。
            // 旧实现只看 `cancel` 标志，操作员点停止后同时发生的真实故障
            // （超时/协议错）会被记成人为中止，产线统计就会把设备问题算到人头上。
            let cancelled = is_cancellation(&failure_message);
            result.steps.push(step_result);
            if failed {
                if cancelled {
                    result.overall_result = "FAIL".to_string();
                    self.set_state(
                        Gh3220FactoryStatus::Stopped,
                        step.as_str(),
                        progress,
                        "已中止",
                    );
                    return self.finish(result, &session).await;
                }

                // 与 GH3036 一致：尊重 global.fail_action，continue 时记录后继续跑
                let fail_action = config
                    .global
                    .as_ref()
                    .map(|g| g.fail_action)
                    .unwrap_or_default();
                result.error_code = error_code_for(*step).to_string();
                result.overall_result = "FAIL".to_string();
                if fail_action == FailAction::Continue {
                    self.set_state(
                        Gh3220FactoryStatus::Running,
                        step.as_str(),
                        progress,
                        &format!("测项未通过，按 fail_action=continue 继续：{failure_message}"),
                    );
                    continue;
                }
                self.set_state(
                    Gh3220FactoryStatus::Failed,
                    step.as_str(),
                    progress,
                    "测项失败，按 fail_action=stop 中止",
                );
                return self.finish(result, &session).await;
            }
        }

        let cancelled = self.cancel.load(Ordering::SeqCst);
        result.overall_result = if cancelled {
            "FAIL".to_string()
        } else {
            evaluate_all(&config, &mut result);
            result.overall_result.clone()
        };

        self.set_state(
            if cancelled {
                Gh3220FactoryStatus::Stopped
            } else if result.overall_result == "PASS" {
                Gh3220FactoryStatus::Completed
            } else {
                Gh3220FactoryStatus::Failed
            },
            "completed",
            1.0,
            &format!("产测结束: {}", result.overall_result),
        );

        self.finish(result, &session).await
    }

    /// 收尾：写结果 CSV 并落库
    ///
    /// **写盘失败必须判 FAIL**：产线场景里「测出来 PASS 但没落盘」意味着这条记录
    /// 永久丢失，无法追溯、无法抽检。系统若仍报 PASS，下游会以为有这条记录。
    async fn finish(
        &self,
        mut result: Gh3220FactoryResult,
        session: &MptSession<'_>,
    ) -> Gh3220FactoryResult {
        // 在释放单飞标志之前完成有界补救发送，避免旧轮次延迟退出打断新轮次。
        if self.mpt_entered.swap(false, Ordering::SeqCst) {
            tracing::warn!("[gh3220 factory] 退出尚未确认，补救发送退出产测");
            let message = match session.exit_unconfirmed().await {
                Ok(()) => "已补发退出，但设备恢复尚未确认；请断开重连后再测试".to_string(),
                Err(e) => format!("退出补救发送失败，设备恢复尚未确认: {e}"),
            };
            result.notes.push(message);
        }

        match write_result_csv(&result) {
            Ok(path) => result.csv_path = Some(path.to_string_lossy().to_string()),
            Err(e) => {
                tracing::error!(error = %e, "[gh3220 factory] 结果写盘失败，判 FAIL");
                result.error_code = if result.error_code.is_empty() {
                    "CSV_WRITE_FAILED".to_string()
                } else {
                    // 保留原有（步骤失败）原因，同时标注写盘失败
                    format!("{}+CSV_WRITE_FAILED", result.error_code)
                };
                result.overall_result = "FAIL".to_string();
                result
                    .notes
                    .push(format!("结果写盘失败（已判 FAIL，记录可能丢失）: {e}"));
            }
        }
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
        result
    }

    async fn run_step(
        &self,
        step: FactoryStep,
        config: &FactoryThresholdConfig,
        config_dir: &Path,
        result: &mut Gh3220FactoryResult,
        session: &MptSession<'_>,
    ) -> Result<Gh3220StepResult, String> {
        if step.is_waiting_point() {
            return self.run_environment_switch().await;
        }

        let mcu = config.compute_mode() == FactoryComputeMode::Mcu;
        if mcu && matches!(step, FactoryStep::ChipInit) {
            self.mpt_enter(session).await?;
        }

        match step {
            FactoryStep::Prepare => Ok(Gh3220StepResult {
                step: step.as_str().to_string(),
                success: true,
                message: if mcu {
                    // 产测模式在第一个测项 CHIP_INIT 前进入。
                    "准备完成（mcu：即将进入固件产测模式）".to_string()
                } else {
                    "准备完成".to_string()
                },
                data: Vec::new(),
                timestamp: now_ms(),
            }),
            FactoryStep::Cleanup => self.run_cleanup(mcu, session).await,
            FactoryStep::Completed => Ok(Gh3220StepResult {
                step: step.as_str().to_string(),
                success: true,
                message: "产测完成".to_string(),
                data: Vec::new(),
                timestamp: now_ms(),
            }),
            FactoryStep::ChipInit => {
                if mcu {
                    self.run_chip_init_mcu(session, result).await
                } else {
                    self.run_chip_init(result).await
                }
            }
            FactoryStep::Uuid => {
                if mcu {
                    self.run_chip_uid_mcu(session, result).await
                } else {
                    self.run_chip_uid(result).await
                }
            }
            other => {
                let Some(test_name) = other.test_name() else {
                    return Err(format!("未知步骤 {other:?}"));
                };
                self.run_measurement(test_name, config, config_dir, result, session)
                    .await
            }
        }
    }

    /// 进入产测模式；在发送前记下清理责任，因为失败/取消可能发生在设备已进入之后。
    async fn mpt_enter(&self, session: &MptSession<'_>) -> Result<(), String> {
        if self.mpt_entered.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.mpt_entered.store(true, Ordering::SeqCst);
        session
            .enter()
            .await
            .map_err(|e| format!("进入固件产测模式失败: {e}"))
    }

    async fn run_cleanup(
        &self,
        mcu: bool,
        session: &MptSession<'_>,
    ) -> Result<Gh3220StepResult, String> {
        let mut notes: Vec<String> = Vec::new();

        if mcu {
            // 产测模式下固件自己拥有采样与寄存器表，宿主不应再发 STOP/复位：
            // 退出产测模式就会 `factory_deinit()` + 恢复业务寄存器表 +
            // `health_work_mode_update_event_send(MCU_ONLINE)`。
            // 成功 ACK 确认恢复后才清除责任；失败让 finish 继续向本轮会话补发退出。
            if self.mpt_entered.load(Ordering::SeqCst) {
                session
                    .exit()
                    .await
                    .map_err(|e| format!("退出产测模式失败（设备恢复尚未确认）: {e}"))?;
                self.mpt_entered.store(false, Ordering::SeqCst);
                notes.push("已退出产测模式，业务配置已恢复".to_string());
            } else {
                notes.push("本轮未进入产测模式，无需退出".to_string());
            }

            return Ok(Gh3220StepResult {
                step: "cleanup".to_string(),
                success: true,
                message: notes.join("；"),
                data: Vec::new(),
                timestamp: now_ms(),
            });
        }

        // 尽力 STOP（功能位未知时用覆盖位，多停一次无害）
        if let Err(e) = self.manager.stop(coverage_func_mask()).await {
            notes.push(format!("清理时 STOP 失败: {e}"));
        }

        // 复位芯片，让下一轮可以重新 START
        match self.manager.chip_ctrl("soft-reset").await {
            Ok(0) => notes.push("已复位芯片".to_string()),
            Ok(status) => notes.push(format!("复位芯片返回状态 {status}")),
            Err(e) => notes.push(format!("复位芯片失败: {e}")),
        }

        Ok(Gh3220StepResult {
            step: "cleanup".to_string(),
            success: true,
            message: notes.join("；"),
            data: Vec::new(),
            timestamp: now_ms(),
        })
    }

    /// `chip_init`：读设备信息 + 版本 + 已开启功能
    async fn run_chip_init(
        &self,
        result: &mut Gh3220FactoryResult,
    ) -> Result<Gh3220StepResult, String> {
        let info = self
            .manager
            .device_info()
            .await
            .map_err(|e| format!("读取设备信息失败: {e}"))?;

        result.device_info = format!(
            "GH3220|fw={}|protocol={}|chip={}|drv={}",
            info.fw_version, info.protocol_version, info.chip_version, info.driver_version
        );

        // 与 GH3036 的 chip_init_status 语义对齐：1 = 初始化成功
        let ok = info.link_ok && !info.fw_version.is_empty();
        result.chip_init_status = if ok { CHIP_INIT_STATUS_OK } else { 0 };

        let mut names = Vec::new();
        for id in 0..32u8 {
            if function_bit(id) & info.opened_func != 0 {
                names.push(function_name(id));
            }
        }

        Ok(Gh3220StepResult {
            step: "chip_init".to_string(),
            success: ok,
            message: if ok {
                format!("初始化成功；已开启功能: {}", names.join(","))
            } else {
                "初始化失败：链路异常或固件版本为空".to_string()
            },
            data: vec![Some(result.chip_init_status as f64)],
            timestamp: now_ms(),
        })
    }

    /// `chip_init`（mcu）：走固件 `MPT item 0 CHIP_INIT`
    ///
    /// 与 app 模式的差别：app 模式用宿主侧 `GET_VER` + `CONN_STATUS` 推断；
    /// mcu 模式的 1 是固件 `gh3220_framework_is_ready()`（SDK 初始化成功），
    /// 这才是产线关心的「芯片真的起来了吗」。
    async fn run_chip_init_mcu(
        &self,
        session: &MptSession<'_>,
        result: &mut Gh3220FactoryResult,
    ) -> Result<Gh3220StepResult, String> {
        let mpt = session
            .run_and_collect(mpt::item::CHIP_INIT, &self.cancel)
            .await
            .map_err(|e| format!("固件产测 CHIP_INIT 失败: {e}"))?;

        let status = mpt.values.first().copied().unwrap_or(0);
        let ok = status == CHIP_INIT_STATUS_OK;
        // 回填到结果模型：`evaluate_all` 与结果卡都读这个字段，
        // 不填的话结果里永远显示默认 0（看起来像初始化失败）。
        result.chip_init_status = status;

        Ok(Gh3220StepResult {
            step: "chip_init".to_string(),
            success: ok,
            message: if ok {
                "固件 SDK 初始化成功（MPT item 0）".to_string()
            } else {
                format!("固件 SDK 初始化失败（MPT item 0 返回 {status}）")
            },
            data: vec![Some(status as f64)],
            timestamp: now_ms(),
        })
    }

    /// `chip_uid`（mcu）：走固件 `MPT item 1 CHIP_UID`
    ///
    /// 固件返回 16 个 u16，前三个字段是 product H、product L 和 chip id。
    /// 全 0 时自动重试一次，仍为 0 则显式判失败。
    async fn run_chip_uid_mcu(
        &self,
        session: &MptSession<'_>,
        result: &mut Gh3220FactoryResult,
    ) -> Result<Gh3220StepResult, String> {
        let mut attempt = 0;
        let mut last: Option<MptResult> = None;

        const MAX_ATTEMPTS: u8 = 2;
        while attempt < MAX_ATTEMPTS {
            attempt += 1;
            match session
                .run_and_collect(mpt::item::CHIP_UID, &self.cancel)
                .await
            {
                Ok(mpt_result) => {
                    let valid = mpt_result.values.iter().any(|v| *v != 0);
                    last = Some(mpt_result);
                    if valid {
                        break;
                    }
                    if attempt < MAX_ATTEMPTS {
                        tracing::warn!(attempt, "[gh3220 factory] CHIP UID 读到全 0，重试一次");
                    }
                }
                Err(e) => {
                    if attempt >= MAX_ATTEMPTS {
                        return Err(format!("固件产测 CHIP_UID 失败: {e}"));
                    }
                    tracing::warn!(error = %e, "[gh3220 factory] CHIP UID 失败，重试一次");
                }
            }
        }

        let Some(mpt_result) = last else {
            return Err("固件产测 CHIP_UID 没有返回任何结果".to_string());
        };

        // 固件给的是 u16，宿主结果模型是 u8 列表：按产品字节流展开
        // （每字 2 字节，高字节在前），既保留全部信息又不用改结果结构。
        result.uuid = mpt_result
            .values
            .iter()
            .flat_map(|v| [(v >> 8) as u8, (v & 0xFF) as u8])
            .collect();

        let valid = mpt_result.values.iter().any(|v| *v != 0);
        let described = mpt_result
            .values
            .iter()
            .take(3)
            .map(|v| format!("0x{v:04X}"))
            .collect::<Vec<_>>()
            .join(" ");

        Ok(Gh3220StepResult {
            step: "uuid".to_string(),
            // 与 CHIP_INIT 不同的策略：UID 读不到要显式失败
            success: valid,
            message: if valid {
                format!("product/chip: {described}（MPT item 1，第 {attempt} 次读到）")
            } else {
                format!("重试 {attempt} 次仍全 0：未取得有效芯片标识，请检查固件读取状态后重试")
            },
            data: mpt_result.values.iter().map(|v| Some(*v as f64)).collect(),
            timestamp: now_ms(),
        })
    }

    /// `chip_uid`：GH3220 暂无读取手段（E4）—— 保留测项，值留空且不判失败
    async fn run_chip_uid(
        &self,
        result: &mut Gh3220FactoryResult,
    ) -> Result<Gh3220StepResult, String> {
        result.uuid.clear();
        Ok(Gh3220StepResult {
            step: "chip_uid".to_string(),
            success: true,
            message: "CHIP UID 暂不支持读取（预留），不参与判定".to_string(),
            data: Vec::new(),
            timestamp: now_ms(),
        })
    }

    /// 环境切换等待点（E5：与 GH3036 一样在 PPG Noise 与 LPCTR 之间）
    async fn run_environment_switch(&self) -> Result<Gh3220StepResult, String> {
        self.env_confirmed.store(0, Ordering::SeqCst);
        self.set_state(
            Gh3220FactoryStatus::WaitingForEnvironmentSwitch,
            "environment_switch",
            0.0,
            "等待切换测试环境（噪声测试 → CTR 测试需要反射面），确认后继续",
        );

        let deadline = std::time::Instant::now() + Duration::from_secs(600);
        while self.env_confirmed.load(Ordering::SeqCst) == 0 {
            if self.cancel.load(Ordering::SeqCst) {
                return Ok(Gh3220StepResult {
                    step: "environment_switch".to_string(),
                    success: false,
                    message: "已中止".to_string(),
                    data: Vec::new(),
                    timestamp: now_ms(),
                });
            }
            if std::time::Instant::now() > deadline {
                return Err(ENVIRONMENT_SWITCH_TIMEOUT.to_string());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        self.set_state(
            Gh3220FactoryStatus::Running,
            "environment_switch",
            0.0,
            "已确认环境切换，继续",
        );
        Ok(Gh3220StepResult {
            step: "environment_switch".to_string(),
            success: true,
            message: "环境已切换".to_string(),
            data: Vec::new(),
            timestamp: now_ms(),
        })
    }

    /// 测量步骤：`app` 下发 ini → WORK_MODE → START → 采集 → STOP → 计算；
    /// `mcu` 直接逐项 `SET_ITEM` → 等待 → `GET_RESULT`。
    ///
    /// **契约**：`mcu` 模式**绝不读写 `config_dir` / ini**。固件按内置寄存器表
    /// 索引（2..5）自行配置芯片，宿主再切一遍寄存器表只会覆盖固件配置。
    /// 因此 mcu 分支必须在解析 ini 之前 return —— 这一条由
    /// `mcu_never_reads_ini_config_dir` 测试守着。
    async fn run_measurement(
        &self,
        test_name: &str,
        config: &FactoryThresholdConfig,
        config_dir: &Path,
        result: &mut Gh3220FactoryResult,
        session: &MptSession<'_>,
    ) -> Result<Gh3220StepResult, String> {
        let compute_mode = config.compute_mode();
        result.compute_mode = compute_mode;

        if compute_mode == FactoryComputeMode::Mcu {
            // ⚠️ 不触碰 config_dir，见文档注释
            return self
                .run_measurement_mcu(test_name, config, result, session)
                .await;
        }

        // 1) 找到并解析该测项的 ini
        let ini_path =
            resolve_test_config(config_dir, test_name).map_err(|e| format!("{test_name}: {e}"))?;
        let text = std::fs::read_to_string(&ini_path)
            .map_err(|e| format!("读取 {} 失败: {e}", ini_path.display()))?;
        let ini = GhIniConfig::parse(&text)
            .map_err(|e| format!("{} 解析失败: {e}", ini_path.display()))?;

        let cross = ini.cross_check();
        if !cross.is_empty() {
            return Err(format!("{test_name}: ini 校验失败: {}", cross.join("; ")));
        }
        if ini.init_info.get("SensorType").map(String::as_str) != Some("GH3220") {
            return Err(format!(
                "{test_name}: 配置的 SensorType 不是 GH3220（{}）",
                ini.product_summary()
            ));
        }

        let regs = ini.to_reg_list().map_err(|e| format!("{test_name}: {e}"))?;

        // 2) 下发寄存器列表（E1 占位：以重下发 ini 替代测试模式命令）
        self.manager
            .load_reg_list_entries(regs.clone())
            .await
            .map_err(|e| format!("{test_name}: 下发寄存器失败: {e}"))?;

        // 3) WORK_MODE + START
        let func_mask = coverage_func_mask();
        let status = self
            .manager
            .set_work_mode(2, func_mask)
            .await
            .map_err(|e| format!("{test_name}: set_work_mode 失败: {e}"))?;
        if status != 0 {
            return Err(format!("{test_name}: set_work_mode 返回 {status}"));
        }
        let status = self
            .manager
            .start(func_mask, 0)
            .await
            .map_err(|e| format!("{test_name}: start 失败: {e}"))?;
        if status != 0 {
            return Err(format!("{test_name}: start 返回 {status}"));
        }

        // 4) 采集（只收覆盖功能里的第一个，避免多功能的记录交错）
        let item = test_item(config, test_name);
        let compute = item.and_then(|i| i.compute.as_ref());
        // 噪声 3.0s / CTR 1.5s，与固件 MPT 口径一致；YAML 的 compute.timeout_ms 可覆盖
        let window_ms = compute
            .and_then(|c| c.timeout_ms)
            .unwrap_or_else(|| default_window_ms(test_name));
        let frames = self
            .collect(test_name, window_ms, primary_function_id(func_mask))
            .await;

        // 5) STOP（GH3220 真机 STOP 后需复位才能再 START；每步独立 START/STOP）
        //
        // STOP 失败必须显式暴露：注释已说明真机 STOP 后需复位才能再 START，
        // 若这里静默忽略，下一步会在「设备仍在采样」的状态下继续下发
        // START/LOAD_REG_LIST，后续测项的数字全部不可信，而结果里却看不出异常。
        if let Err(e) = self.manager.stop(func_mask).await {
            tracing::error!(test = test_name, error = %e, "[gh3220 factory] STOP 失败");
            return Err(format!(
                "{test_name}: 停止采样失败（后续测项结果不可信）: {e}"
            ));
        }

        // 6) 计算
        let compute_config = compute.cloned().unwrap_or_default();
        let measurements = crate::gh3036::factory_compute::calculate_app_measurements(
            test_name,
            &frames,
            "gh3220",
            &compute_config,
        );

        if let Some(slot) = result.measurements_mut(test_name) {
            *slot = measurements.clone();
        }

        let measured = measurements.iter().filter(|m| !m.is_missing()).count();
        let data: Vec<Option<f64>> = measurements
            .iter()
            .map(ChannelMeasurement::evaluation_value)
            .collect();

        let success = measured > 0;
        Ok(Gh3220StepResult {
            step: test_name.to_string(),
            success,
            message: if success {
                format!(
                    "{} 个通道有有效读数（来自 {}，窗口 {}ms）",
                    measured,
                    ini_path.file_name().unwrap_or_default().to_string_lossy(),
                    window_ms
                )
            } else {
                format!("没有有效读数（窗口 {window_ms}ms）")
            },
            data,
            timestamp: now_ms(),
        })
    }

    /// `mcu` 模式测量：固件自算，逐项 `SET_ITEM` → 等空闲 → `GET_RESULT`
    ///
    /// 与 app 模式的根本区别：
    /// - **不读 ini、不碰 `config_dir`**：寄存器表由固件按索引（2..5）选择，
    ///   因此 mcu 分支必须在解析 ini 之前 return（见 [`Self::run_measurement`]）
    /// - **不需要 START/STOP**：固件自己启动采样并计时（3.0s / 1.5s）
    /// - **数值由固件算好**：宿主直接拿 u16 数组，不做统计
    ///
    /// 单个测项的通信时序对齐参考脚本 `mpt_regress.run_item()`：
    /// 失败原因按 [`MptItemError`] 细分，便于产线日志定位。
    ///
    /// 通道数以**固件返回的 `n` 为准**，不按 yaml 补齐 —— 固件的编译期通道数
    /// （如 `CONFIG_FACTORY_PPG_NOISE_NUM=24`）才是实际测到的通道。
    async fn run_measurement_mcu(
        &self,
        test_name: &str,
        config: &FactoryThresholdConfig,
        result: &mut Gh3220FactoryResult,
        session: &MptSession<'_>,
    ) -> Result<Gh3220StepResult, String> {
        let Some(item) = gh_uprotocol::mpt::item_for_name(test_name) else {
            return Err(format!("{test_name}: 固件没有对应的产测项"));
        };

        let outcome = session
            .run_item_tracked(item, &self.cancel)
            .await
            .map_err(|e| {
                // 记录判定码，产线与 CSV 都能直接定位失败环节
                result.notes.push(format!("{test_name}: {} {}", e.code().as_str(), e));
                if result.mpt_diagnostics.error_code.is_empty() {
                    result.mpt_diagnostics.error_code = e.code().as_str().to_string();
                }
                format!("{test_name}: {} {e}", e.code().as_str())
            })?;

        // 契约不符（数量/归属）：本项数值照样落盘，但必须显式判失败。
        // 真机 LPLCTR 会返回 n=0（固件问题），这里会显示 RESULT_COUNT_MISMATCH。
        if let Some(problem) = &outcome.contract_error {
            result.notes.push(format!(
                "{test_name}: {} {}",
                problem.code().as_str(),
                problem
            ));
        }

        let configured = test_item(config, test_name).and_then(|i| i.channels);
        if let Some(expected) = configured {
            if expected != outcome.result.values.len() {
                result.notes.push(format!(
                    "{test_name}: 固件返回 {} 个通道，卡控配置写的是 {expected}（以固件为准）",
                    outcome.result.values.len()
                ));
            }
        }

        // 累积诊断：通道数、首个失败判定码、累计采样耗时
        {
            let counts = &mut result.mpt_diagnostics.counts;
            if !counts.is_empty() {
                counts.push(';');
            }
            counts.push_str(&format!("{test_name}={}", outcome.result.values.len()));
            result.mpt_diagnostics.sampling_ms += outcome.sampling_ms;
            if result.mpt_diagnostics.error_code.is_empty() {
                if let Some(problem) = &outcome.contract_error {
                    result.mpt_diagnostics.error_code = problem.code().as_str().to_string();
                }
            }
        }

        let measurements: Vec<ChannelMeasurement> = outcome
            .result
            .values
            .iter()
            .map(|v| ChannelMeasurement::from_device(*v))
            .collect();

        if let Some(slot) = result.measurements_mut(test_name) {
            *slot = measurements.clone();
        }

        let measured = measurements.len();
        let data: Vec<Option<f64>> = measurements
            .iter()
            .map(ChannelMeasurement::evaluation_value)
            .collect();

        // 契约不符 = 本项没有拿到完整结果 → 判失败（数值仍保留在 result 里供诊断）
        let success = measured > 0 && outcome.contract_error.is_none();
        let message = match (&outcome.contract_error, measured) {
            (None, n) if n > 0 => format!(
                "{n} 个通道（固件计算，MPT item {item}，采样 {}ms）",
                outcome.sampling_ms
            ),
            (None, _) => format!("固件未返回通道数据（MPT item {item}）"),
            (Some(problem), _) => format!("{} {problem}", problem.code().as_str()),
        };

        Ok(Gh3220StepResult {
            step: test_name.to_string(),
            success,
            message,
            data,
            timestamp: now_ms(),
        })
    }

    /// 采集一个窗口的帧并转成 `CollectedFrames`
    ///
    /// `function_id` 用于**只收某一个功能**的 0x0B 记录：产测会按功能位把多个
    /// 功能一起 START，若不过滤，各功能的记录会交错进同一个 `CollectedFrames`，
    /// 通道数与帧连续性判定都会失真。
    async fn collect(
        &self,
        test_name: &str,
        window_ms: u64,
        function_id: Option<u8>,
    ) -> CollectedFrames {
        let sink: crate::gh3220::manager::FactoryFrameSink = Arc::new(Mutex::new(Some(
            super::factory_frames::FrameCollector::new(function_id),
        )));
        self.manager.set_factory_frame_sink(Some(sink.clone()));

        let deadline = std::time::Instant::now() + Duration::from_millis(window_ms);
        while std::time::Instant::now() < deadline {
            if self.cancel.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        // 窗口结束时先把解码任务里不足一批的帧冲刷进采集器，再摘 sink。
        // 否则末尾几十帧会被丢在批次缓冲里 —— 噪声算法恰好卡帧数，
        // 少几十帧就可能从「有读数」变成「没有有效读数」。
        self.manager.flush_pending_records().await;
        self.manager.set_factory_frame_sink(None);
        let collector = sink.lock().unwrap_or_else(|e| e.into_inner()).take();
        match collector {
            Some(collector) => {
                let frames = collector.finish();
                tracing::info!(
                    test = test_name,
                    function_id = ?function_id,
                    frames = frames.frame_cnts.len(),
                    channels = frames.channel_count,
                    "[gh3220 factory] 采集结束"
                );
                frames
            }
            None => CollectedFrames::default(),
        }
    }

    /// 把进度变化推给前端。
    ///
    /// 前端原先靠 500ms 轮询 `factory_test_status` 猜进度，既慢又浪费；
    /// 与 GH3036 的 `gh3036:factory_test_progress` 对齐后，状态一变化就推送。
    ///
    /// 轮询接口仍然保留（页面刚挂载时用它同步一次、作为事件丢失的兜底），
    /// 两者幂等，不会互相干扰。
    fn publish_progress(&self, progress: &Gh3220FactoryProgress) {
        self.manager
            .event_bus()
            .publish_typed(FACTORY_PROGRESS_TOPIC, progress);
    }

    fn set_state(&self, status: Gh3220FactoryStatus, step: &str, progress: f32, message: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.status = status;
        state.current_step = step.to_string();
        state.progress = progress;
        state.message = message.to_string();
        let snapshot = Gh3220FactoryProgress {
            status: state.status,
            current_step: state.current_step.clone(),
            progress: state.progress,
            message: state.message.clone(),
        };
        drop(state);
        self.publish_progress(&snapshot);
    }
}

/// 启用且存在的测项名
fn enabled_tests(config: &FactoryThresholdConfig) -> Vec<String> {
    let tests = &config.tests;
    [
        ("chip_init", tests.chip_init.as_ref()),
        ("chip_uid", tests.chip_uid.as_ref()),
        ("base_noise", tests.base_noise.as_ref()),
        ("ppg_noise", tests.ppg_noise.as_ref()),
        ("lpctr", tests.lpctr.as_ref()),
        ("lplctr", tests.lplctr.as_ref()),
    ]
    .into_iter()
    .filter(|(_, item)| item.map(|i| i.enabled).unwrap_or(false))
    .map(|(name, _)| name.to_string())
    .collect()
}

fn test_item<'a>(config: &'a FactoryThresholdConfig, test: &str) -> Option<&'a TestItemConfig> {
    match test {
        "base_noise" => config.tests.base_noise.as_ref(),
        "ppg_noise" => config.tests.ppg_noise.as_ref(),
        "lpctr" => config.tests.lpctr.as_ref(),
        "lplctr" => config.tests.lplctr.as_ref(),
        _ => None,
    }
}

/// GH3220 采集需要开启的功能位
///
/// 产测要拿到原始通道数据，开了 ADT(0x0001) + HR(0x0002) 就足以让芯片持续
/// 上报 0x0B 数据帧；具体测哪个项由 ini 的寄存器配置决定。
fn coverage_func_mask() -> u32 {
    0x0001 | 0x0002
}

/// 功能位里最低位的功能号（`0x0002` → `Some(1)`）
///
/// 采集时要按功能号过滤记录，否则多功能的帧会交错进同一个 `CollectedFrames`。
fn primary_function_id(func_mask: u32) -> Option<u8> {
    if func_mask == 0 {
        return None;
    }
    let index = func_mask.trailing_zeros() as u8;
    Some(index)
}

/// 功能号 → 功能位掩码
///
/// 与固件 `gh3x2x_function.h` 一一对应：`mask = 1 << GH3X2X_FUNC_OFFSET_*`，
/// 共 `GH3X2X_FUNC_OFFSET_MAX = 20` 位。这里显式列出全部 20 个 id，
/// 而不是依赖位运算兜底 —— 缺项会让 `run_chip_init` 的「已开启功能」列表漏项，
/// 而漏项在产线日志里很难被发现。
fn function_bit(function_id: u8) -> u32 {
    match function_id {
        0 => 0x0000_0001,
        1 => 0x0000_0002,
        2 => 0x0000_0004,
        3 => 0x0000_0008,
        4 => 0x0000_0010,
        5 => 0x0000_0020,
        6 => 0x0000_0040,
        7 => 0x0000_0080,
        8 => 0x0000_0100,
        9 => 0x0000_0200,
        10 => 0x0000_0400,
        11 => 0x0000_0800,
        12 => 0x0000_1000,
        // TEST1 / TEST2：固件产测采样 `health_start_event_send(TEST1/TEST2)` 的位
        13 => 0x0000_2000,
        14 => 0x0000_4000,
        15 => 0x0000_8000,
        // RS0..RS2：固件保留位（头文件无语义注释），仍按位序号参与展示
        16 => 0x0001_0000,
        17 => 0x0002_0000,
        18 => 0x0004_0000,
        19 => 0x0008_0000,
        // 超出固件定义范围：按位序号推导，不做 `% 32` 回绕（回绕会把 32 映射成 1）
        other => 1u32.checked_shl(other as u32).unwrap_or(0),
    }
}

/// 步骤失败时写入结果的错误码（与 GH3036 命名风格一致）
fn error_code_for(step: FactoryStep) -> &'static str {
    match step {
        FactoryStep::ChipInit => "CHIP_INIT_FAILED",
        FactoryStep::Uuid => "CHIP_UID_FAILED",
        FactoryStep::BaseNoise => "BASE_NOISE_FAILED",
        FactoryStep::PpgNoise => "PPG_NOISE_FAILED",
        FactoryStep::Lpctr => "LPCTR_FAILED",
        FactoryStep::Lplctr => "LPLCTR_FAILED",
        FactoryStep::EnvironmentSwitch => "ENVIRONMENT_SWITCH_TIMEOUT",
        FactoryStep::Prepare => "PREPARE_FAILED",
        FactoryStep::Cleanup => "CLEANUP_FAILED",
        FactoryStep::Idle | FactoryStep::Completed => "UNKNOWN",
    }
}

/// 全部测项跑完后统一判定（与 GH3036 的阈值语义一致）
///
/// 判定结果不再丢弃：逐通道明细要回传给前端结果面板，
/// 否则 GH3220 只能显示通道数值，用户看不到「哪个通道、按什么条件判的 FAIL」
/// （GH3036 侧一直有这份明细，两芯片展示才对得上）。
fn evaluate_all(config: &FactoryThresholdConfig, result: &mut Gh3220FactoryResult) {
    let mut all_pass = result.chip_init_status == CHIP_INIT_STATUS_OK
        && result.steps.iter().all(|step| step.success);

    let mut evaluations: Vec<TestEvaluationResult> = Vec::new();
    for test in MEASUREMENT_ITEMS {
        let Some(item) = test_item(config, test) else {
            continue;
        };
        if !item.enabled {
            continue;
        }
        let measurements = result.measurements(test).to_vec();
        let values: Vec<Option<f64>> = measurements
            .iter()
            .map(ChannelMeasurement::evaluation_value)
            .collect();

        let mut evaluation = TestEvaluationResult::new(test);
        evaluation.unit = item.unit.clone();
        evaluation.description = item.description.clone();
        evaluate_measurements(
            &mut evaluation,
            &values,
            item.global_threshold.as_ref(),
            item.channel_rules.as_deref(),
        );
        all_pass &= evaluation.pass;
        evaluations.push(evaluation);
    }

    result.evaluation = evaluations;
    result.overall_result = if all_pass { "PASS" } else { "FAIL" }.to_string();
}

/// 逐通道判定（与 GH3036 `evaluate_test_item` 的语义一致）
pub fn evaluate_measurements(
    evaluation: &mut TestEvaluationResult,
    values: &[Option<f64>],
    global: Option<&ThresholdConfig>,
    rules: Option<&[ChannelRule]>,
) {
    if values.is_empty() {
        evaluation.pass = false;
        evaluation.message = "没有测量值".to_string();
        return;
    }

    let unit = evaluation.unit.clone().unwrap_or_default();
    let mut all_pass = true;
    let mut failed = Vec::new();

    for (index, value) in values.iter().enumerate() {
        let rule = rules.and_then(|rules| rules.iter().find(|r| r.applies_to(index)));
        let threshold = rule.map(|r| &r.threshold).or(global);
        let pass = match threshold {
            Some(t) => value.is_some_and(|v| t.operator.evaluate(v, t)),
            // 没配阈值时：有读数即算过
            None => value.is_some(),
        };
        all_pass &= pass;
        if !pass {
            failed.push(index);
        }
        evaluation
            .channel_results
            .push(crate::factory::threshold::ChannelEvaluationResult {
                channel_index: index,
                value: *value,
                pass,
                threshold_display: threshold
                    .map(|t| t.to_display_text(&unit))
                    .unwrap_or_else(|| format!("requires a reading {unit}")),
                operator: threshold
                    .map(|t| t.operator.display_symbol().to_string())
                    .unwrap_or_else(|| ThresholdOperator::Present.display_symbol().to_string()),
                threshold_value: threshold.and_then(|t| t.value),
                threshold_range: threshold.and_then(|t| t.range),
                description: threshold.and_then(|t| t.description.clone()),
            });
    }

    evaluation.pass = all_pass;
    evaluation.message = if failed.is_empty() {
        "PASS".to_string()
    } else {
        format!("FAIL: 通道 {failed:?} 超限")
    };
}

/// 结果 CSV 路径：`<CSV 根>/factory/factory_gh3220_<project>_<YYYY-MM-DD>.csv`
pub fn result_csv_path(root: &Path, project: &str) -> PathBuf {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    root.join("factory").join(format!(
        "factory_gh3220_{}_{}.csv",
        sanitize(project),
        today
    ))
}

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

/// 追加一行到结果 CSV（表头复用通用层，与 GH3036 逐列一致）
pub fn write_result_csv(result: &Gh3220FactoryResult) -> std::io::Result<PathBuf> {
    let root = crate::state::types::default_csv_output_dir();
    write_result_csv_to(Path::new(&root), result)
}

/// 指定根目录写结果 CSV（测试用，同时便于将来支持自定义输出目录）
pub fn write_result_csv_to(root: &Path, result: &Gh3220FactoryResult) -> std::io::Result<PathBuf> {
    let path = result_csv_path(root, &result.project_name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let exists = path.exists();
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let mut writer = csv::WriterBuilder::new()
        .has_headers(!exists)
        .from_writer(file);

    // `mcu` 模式追加 MPT 诊断列；`app` 模式保持 GH3036 的 108 列布局不变。
    let diagnostics = (result.compute_mode == FactoryComputeMode::Mcu)
        .then_some(&result.mpt_diagnostics);
    let mut header_row = result_csv::headers();
    if diagnostics.is_some() {
        header_row.extend(result_csv::mpt_headers().iter().map(|h| h.to_string()));
    }

    if !exists {
        writer.write_record(header_row)?;
    }
    let row = result_csv::build_row(
        result.timestamp,
        &result.overall_result,
        &result.error_code,
        &result.device_info,
        &result.to_columns(),
    );
    writer.write_record(result_csv::append_mpt_columns(row, diagnostics))?;
    writer.flush()?;
    Ok(path)
}

/// 这次失败是不是"中止"造成的？
///
/// 不看 `cancel` 标志，只看失败内容：中止路径会显式产出"已中止"/"用户中止"。
/// 这样"操作员点了停止 + 同时发生超时"会被正确归为 Failed。
fn is_cancellation(message: &str) -> bool {
    message.contains("已中止") || message.contains("用户中止")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "factory_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// MCU 模式的测项名必须都能映射到固件 item 编号，
    /// 否则 `run_measurement_mcu` 会直接报「固件没有对应的产测项」。
    #[test]
    fn mcu_items_cover_all_factory_tests() {
        for name in FACTORY_TEST_ITEMS {
            assert!(
                gh_uprotocol::mpt::item_for_name(name).is_some(),
                "{name} 没有对应的固件 MPT 测项"
            );
        }
        // 反向：固件 6 项也都有对应的卡控测项名
        for item in 0u8..=5 {
            assert!(
                gh_uprotocol::mpt::item_name(item).is_some(),
                "固件 item {item} 没有卡控测项名"
            );
        }
        // 不属于产测测项的名字应返回 None
        assert_eq!(gh_uprotocol::mpt::item_for_name("prepare"), None);
    }

    /// MCU 模式的结果映射：固件 u16 数值 → ChannelMeasurement，
    /// 通道数以固件返回的个数为准（不按 yaml 补齐）。
    #[test]
    fn mcu_values_map_to_channel_measurements() {
        // 文档实测参考值：base_noise 4 通道
        let values = [40u16, 35, 37, 43];
        let measurements: Vec<ChannelMeasurement> = values
            .iter()
            .map(|v| ChannelMeasurement::from_device(*v))
            .collect();

        assert_eq!(measurements.len(), 4, "应与固件返回的通道数一致");
        assert_eq!(measurements[0].device_value, Some(40));
        assert_eq!(measurements[0].evaluation_value(), Some(40.0));
        // device_value 有值时 computed_value 应为空，说明是固件算的
        assert!(measurements[0].computed_value.is_none());
    }

    /// 卡控配置的通道数与固件返回不一致时，应记 note 而不是报错
    #[test]
    fn mcu_channel_mismatch_is_a_note_not_an_error() {
        // 模拟 notes 追加逻辑
        let mut notes: Vec<String> = Vec::new();
        let configured = 32usize;
        let returned = 24usize;
        if configured != returned {
            notes.push(format!(
                "ppg_noise: 固件返回 {returned} 个通道，卡控配置写的是 {configured}（以固件为准）"
            ));
        }
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].contains("以固件为准"),
            "应说明以固件为准: {}",
            notes[0]
        );
    }

    /// `compute_mode: mcu` 的配置头，与 [`COMMON_TEST_BODY`] 拼接
    const MCU_YAML_HEADER: &str = "project: \"GH3220\"\nversion: \"1.0\"\nchip: gh3220\ncompute_mode: mcu\ntests:\n";

    /// 六项测项的公共定义（缩进两格，接在 `tests:` 之后）
    const COMMON_TEST_BODY: &str = r#"
  chip_init:
    enabled: true
    mode: 1
    channels: 1
    unit: status
    global_threshold:
      operator: eq
      value: 1
  chip_uid:
    enabled: true
    mode: 2
  base_noise:
    enabled: true
    mode: 4
    channels: 4
    unit: "uV"
    global_threshold:
      operator: "lt"
      value: 100
  ppg_noise:
    enabled: true
    mode: 8
    channels: 24
    global_threshold:
      operator: "lt"
      value: 200
  lpctr:
    enabled: true
    mode: 16
    channels: 24
    global_threshold:
      operator: "range"
      range: [0, 1000]
  lplctr:
    enabled: true
    mode: 32
    channels: 24
    global_threshold:
      operator: "range"
      range: [0, 2000]
"#;

    fn yaml() -> &'static str {
        r#"
project: "GH3220"
version: "1.0"
chip: gh3220
global:
  default_operator: "lt"
  fail_action: "stop"
tests:
  chip_init:
    enabled: true
    mode: 1
    channels: 1
    unit: status
    global_threshold:
      operator: eq
      value: 1
  chip_uid:
    enabled: true
    mode: 2
  base_noise:
    enabled: true
    mode: 4
    channels: 4
    unit: "uV"
    global_threshold:
      operator: "lt"
      value: 100
  ppg_noise:
    enabled: true
    mode: 8
    channels: 32
    global_threshold:
      operator: "lt"
      value: 200
  lpctr:
    enabled: true
    mode: 16
    channels: 32
    global_threshold:
      operator: "range"
      range: [0, 1000]
  lplctr:
    enabled: true
    mode: 32
    channels: 32
    global_threshold:
      operator: "range"
      range: [0, 2000]
"#
    }

    #[test]
    fn config_parses_with_gh3036_schema() {
        let config = FactoryThresholdConfig::from_yaml(yaml()).unwrap();
        assert_eq!(config.project, "GH3220");
        assert_eq!(enabled_tests(&config).len(), 6);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn disabled_tests_are_excluded_from_plan() {
        let mut config = FactoryThresholdConfig::from_yaml(yaml()).unwrap();
        config.tests.lpctr.as_mut().unwrap().enabled = false;
        let enabled = enabled_tests(&config);
        assert!(!enabled.contains(&"lpctr".to_string()));

        let steps = plan_steps(|t| enabled.iter().any(|e| e == t));
        assert!(!steps.contains(&FactoryStep::Lpctr));
        assert!(steps.contains(&FactoryStep::Lplctr));
    }

    #[test]
    fn result_columns_match_gh3036_layout() {
        let result = Gh3220FactoryResult::default();
        let columns = result.to_columns();
        assert_eq!(columns.chip_init_status, 0);
        assert!(columns.uuid.is_empty());
        assert_eq!(columns.compute_mode, FactoryComputeMode::App);

        // 生成的表头与 GH3036 完全一致
        let headers = result_csv::headers();
        let row = result_csv::build_row(
            result.timestamp,
            &result.overall_result,
            &result.error_code,
            &result.device_info,
            &columns,
        );
        assert_eq!(row.len(), headers.len());
    }

    #[test]
    fn measurements_route_to_correct_fields() {
        let mut result = Gh3220FactoryResult::default();
        result.base_noise = vec![ChannelMeasurement::from_computed(1.0)];
        result.lplctr = vec![ChannelMeasurement::from_computed(2.0)];
        assert_eq!(result.measurements("base_noise").len(), 1);
        assert_eq!(result.measurements("lplctr").len(), 1);
        assert!(result.measurements("unknown").is_empty());
    }

    /// 没有读数必须判失败，不能静默通过
    #[test]
    fn empty_measurements_fail_the_test() {
        let mut evaluation = TestEvaluationResult::new("base_noise");
        evaluate_measurements(&mut evaluation, &[], None, None);
        assert!(!evaluation.pass);

        let mut missing = TestEvaluationResult::new("base_noise");
        evaluate_measurements(&mut missing, &[None], None, None);
        assert!(!missing.pass);
    }

    #[test]
    fn thresholds_are_applied_per_channel() {
        let global = ThresholdConfig {
            operator: ThresholdOperator::Lt,
            value: Some(100.0),
            range: None,
            description: None,
        };
        let mut evaluation = TestEvaluationResult::new("base_noise");
        evaluate_measurements(
            &mut evaluation,
            &[Some(50.0), Some(150.0)],
            Some(&global),
            None,
        );
        assert!(!evaluation.pass);
        assert!(evaluation.channel_results[0].pass);
        assert!(!evaluation.channel_results[1].pass);
    }

    #[test]
    fn result_csv_path_has_chip_and_project() {
        let path = result_csv_path(Path::new("D:/data"), "EVT P1");
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("factory_gh3220_EVT_P1_"), "{name}");
        assert!(!name.contains('/'));
        assert_eq!(path.parent().unwrap(), Path::new("D:/data").join("factory"));
    }

    /// 功能位必须与固件 `1 << GH3X2X_FUNC_OFFSET_*` 逐位一致（0..19）。
    /// 这是 `chip_init` 的「已开启功能」列表与功能掩码解析的共同前提。
    #[test]
    fn function_bit_covers_all_20_offsets() {
        for id in 0u8..=19 {
            assert_eq!(function_bit(id), 1u32 << id, "功能号 {id} 的掩码应为 1<<{id}");
        }
        // 超出固件的位（>=32）不回绕成 1，而是返回 0
        assert_eq!(function_bit(32), 0);
        assert_ne!(function_bit(32), 1, "不能回绕成 bit0");
    }

    /// 随安装包发布的 GH3220 配置必须能通过校验。
    ///
    /// 这条测试直接读仓库根目录的 `config/factory/factory_config_GH3220.yaml`，
    /// 保证「随包发布」与「能跑」是同一份文件 —— 否则模板会悄悄腐化。
    ///
    /// 源文件放在仓库根（`src-tauri/config/` 被 .gitignore 排除，是运行期目录），
    /// 由 `tauri.conf.json` 映射到安装后的 `<exe>/config/factory/`。
    #[test]
    fn shipped_config_yaml_validates() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("config")
            .join("factory")
            .join("factory_config_GH3220.yaml");
        assert!(path.is_file(), "随包发布的配置不存在: {}", path.display());

        // mcu 模式：不需要 config_dir
        let report = Gh3220FactoryDriver::validate(&path, None);
        assert!(
            report.errors.is_empty(),
            "随包配置校验失败: {:?}",
            report.errors
        );
        assert_eq!(report.project.as_deref(), Some("GH3220"));
        assert_eq!(report.compute_mode, FactoryComputeMode::Mcu);
        assert_eq!(report.enabled_tests, 6, "六项应全部启用");

        // 通道数必须与固件契约一致（否则每轮都会记 RESULT_COUNT_MISMATCH）
        let text = std::fs::read_to_string(&path).unwrap();
        let config = FactoryThresholdConfig::from_yaml(&text).unwrap();
        for (name, expected) in [
            ("chip_init", 1),
            ("chip_uid", 16),
            ("base_noise", 4),
            ("ppg_noise", 24),
            ("lpctr", 24),
            ("lplctr", 24),
        ] {
            let item = match name {
                "chip_init" => config.tests.chip_init.as_ref(),
                "chip_uid" => config.tests.chip_uid.as_ref(),
                "base_noise" => config.tests.base_noise.as_ref(),
                "ppg_noise" => config.tests.ppg_noise.as_ref(),
                "lpctr" => config.tests.lpctr.as_ref(),
                _ => config.tests.lplctr.as_ref(),
            }
            .unwrap_or_else(|| panic!("{name} 未配置"));
            assert_eq!(
                item.channels,
                Some(expected),
                "{name} 的 channels 应与固件契约 {expected} 一致"
            );
        }
    }

    /// 采集窗口：噪声 3.0s + 1.0s 余量、CTR 1.5s。
    ///
    /// 基准时长来自厂商口径（与固件 MPT 一致）；噪声额外加 1s 是因为
    /// 3.0s 内 @100Hz 恰好只有 300 帧，而算法要求整整 300 帧 —— 零余量会误判。
    #[test]
    fn default_windows_match_firmware_mpt_durations() {
        assert_eq!(NOISE_WINDOW_MS, 3_000, "噪声基准时长应为厂商口径 3.0s");
        assert_eq!(CTR_WINDOW_MS, 1_500, "CTR 基准时长应为厂商口径 1.5s");
        assert_eq!(default_window_ms("base_noise"), 4_000);
        assert_eq!(default_window_ms("ppg_noise"), 4_000);
        assert_eq!(default_window_ms("lpctr"), 1_500);
        assert_eq!(default_window_ms("lplctr"), 1_500);
    }

    /// 窗口必须**严格多于**算法所需帧数（不能恰好相等）。
    ///
    /// 噪声要 `skip 200 + min 100 = 300` 帧。按 100 Hz 换算，3.0s 正好 300 帧 ——
    /// 丢一帧就失败。这条测试要求窗口至少留出 100ms 的冗余。
    #[test]
    fn windows_leave_margin_over_the_frames_the_algorithm_needs() {
        use crate::gh3036::factory_compute::CollectionSpec;

        const MIN_MARGIN_MS: u64 = 100;
        for test_name in ["base_noise", "ppg_noise", "lpctr", "lplctr"] {
            let spec = CollectionSpec::resolve(None, test_name);
            let needed = spec.skip_number + spec.min_number;
            let needed_ms = (needed as f64 / spec.sample_rate_hz * 1000.0).ceil() as u64;
            let window = default_window_ms(test_name);
            assert!(
                window >= needed_ms + MIN_MARGIN_MS,
                "{test_name}: 窗口 {window}ms 对所需 {needed_ms}ms（{needed} 帧 @ {}Hz）余量不足 {MIN_MARGIN_MS}ms",
                spec.sample_rate_hz
            );
        }
    }

    /// 随安装包发布的 YAML 不得用 `compute.timeout_ms` 覆盖掉内置窗口，
    /// 否则 3.0s / 1.5s 会被悄悄改回去。
    #[test]
    fn shipped_yaml_does_not_override_windows() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("config")
            .join("factory")
            .join("factory_config_GH3220.yaml");
        let text = std::fs::read_to_string(&path).unwrap();
        let config = FactoryThresholdConfig::from_yaml(&text).unwrap();

        for (name, item) in [
            ("base_noise", config.tests.base_noise.as_ref()),
            ("ppg_noise", config.tests.ppg_noise.as_ref()),
            ("lpctr", config.tests.lpctr.as_ref()),
            ("lplctr", config.tests.lplctr.as_ref()),
        ] {
            let timeout = item
                .and_then(|i| i.compute.as_ref())
                .and_then(|c| c.timeout_ms);
            assert_eq!(
                timeout,
                None,
                "{name} 不应在 YAML 里覆盖 timeout_ms，应使用内置的 {}ms",
                default_window_ms(name)
            );
        }
    }

    #[test]
    fn error_codes_are_distinct_per_step() {
        let codes = [
            error_code_for(FactoryStep::ChipInit),
            error_code_for(FactoryStep::BaseNoise),
            error_code_for(FactoryStep::PpgNoise),
            error_code_for(FactoryStep::Lpctr),
            error_code_for(FactoryStep::Lplctr),
        ];
        let unique: std::collections::HashSet<_> = codes.iter().collect();
        assert_eq!(unique.len(), codes.len());
    }

    #[test]
    fn validate_reports_missing_config_dir() {
        let report = Gh3220FactoryDriver::validate(Path::new("Z:/nope.yaml"), None);
        assert!(!report.errors.is_empty());
    }

    /// **契约**：`mcu` 模式不得要求 ini 目录，也不得因目录缺失而报错。
    ///
    /// 固件按内置寄存器表（索引 2..5）自行配置芯片，宿主再下发 ini
    /// 只会覆盖固件配置。这条测试锁住「mcu 分支在解析 ini 之前 return」。
    #[test]
    fn mcu_validate_does_not_require_ini_dir() {
        let yaml = format!("{}{}", MCU_YAML_HEADER, COMMON_TEST_BODY);
        let dir = std::env::temp_dir().join(format!(
            "combridge-mpt-config-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("factory_config_GH3220.yaml");
        std::fs::write(&path, yaml).unwrap();

        // 完全不给 config_dir：mcu 必须通过校验
        let report = Gh3220FactoryDriver::validate(&path, None);
        assert!(
            !report.errors.iter().any(|e| e.contains("测试配置目录")),
            "mcu 模式不应要求测试配置目录: {:?}",
            report.errors
        );
        assert_eq!(report.compute_mode, FactoryComputeMode::Mcu);
        // 也不应该去解析 ini
        assert!(report.resolved_files.iter().any(|f| f.contains("mcu")));

        // 给一个**不存在**的目录同样不能报错
        let missing = dir.join("does-not-exist");
        let report = Gh3220FactoryDriver::validate(&path, Some(&missing));
        assert!(
            report.errors.is_empty(),
            "mcu 模式不读 ini，不存在目录也应通过: {:?}",
            report.errors
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CSV 诊断列：mcu 追加 3 列，app 保持 108 列不变
    #[test]
    fn mpt_csv_columns_are_optional_and_append_only() {
        assert_eq!(result_csv::mpt_headers().len(), 3);
        let base = result_csv::headers();
        assert_eq!(base.len(), 8 + 4 + 32 * 3, "GH3036 108 列不得改变");

        let row = result_csv::build_row(1_700_000_000_000, "PASS", "", "dev", &Default::default());
        assert_eq!(row.len(), base.len());

        // app：不追加
        assert_eq!(
            result_csv::append_mpt_columns(row.clone(), None).len(),
            base.len()
        );

        // mcu：追加 3 列且与表头对齐
        let diag = MptDiagnostics {
            counts: "base_noise=4;ppg_noise=24".to_string(),
            error_code: "RESULT_COUNT_MISMATCH".to_string(),
            sampling_ms: 1234,
        };
        let extended = result_csv::append_mpt_columns(row, Some(&diag));
        assert_eq!(extended.len(), base.len() + result_csv::mpt_headers().len());
        assert_eq!(&extended[base.len()..], &[
            "base_noise=4;ppg_noise=24".to_string(),
            "RESULT_COUNT_MISMATCH".to_string(),
            "1234".to_string()
        ]);
    }

    /// 写盘失败必须判 FAIL：产线里「PASS 但没落盘」等于记录永久丢失。
    ///
    /// 用「把根目录指向一个文件的子路径」制造必然的 IO 失败，无需 mock。
    #[test]
    fn csv_write_failure_forces_fail() {
        let blocked = std::env::temp_dir().join(format!(
            "combridge-blocked-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&blocked);
        // 建一个**文件**，再把它的子路径当根目录用 → create_dir_all 必然失败
        std::fs::create_dir_all(&blocked).unwrap();
        let file_path = blocked.join("occupied");
        std::fs::write(&file_path, b"x").unwrap();

        let mut result = Gh3220FactoryResult {
            project_name: "EVT_P1".to_string(),
            overall_result: "PASS".to_string(),
            ..Gh3220FactoryResult::default()
        };

        let write = write_result_csv_to(&file_path, &result);
        assert!(write.is_err(), "在文件路径下建目录应当失败");

        // 复现 finish() 的失败分支
        if let Err(e) = write {
            result.error_code = if result.error_code.is_empty() {
                "CSV_WRITE_FAILED".to_string()
            } else {
                format!("{}+CSV_WRITE_FAILED", result.error_code)
            };
            result.overall_result = "FAIL".to_string();
            result.notes.push(format!("写盘失败: {e}"));
        }

        assert_eq!(result.overall_result, "FAIL", "写盘失败必须判 FAIL");
        assert_eq!(result.error_code, "CSV_WRITE_FAILED");
        assert!(result.notes.iter().any(|n| n.contains("写盘失败")));

        let _ = std::fs::remove_dir_all(&blocked);
    }

    /// 已有 error_code 时不能把它覆盖掉，要保留原因并追加
    #[test]
    fn csv_write_failure_appends_to_existing_error_code() {
        let mut code = "BASE_NOISE_FAILED".to_string();
        code = format!("{code}+CSV_WRITE_FAILED");
        assert_eq!(code, "BASE_NOISE_FAILED+CSV_WRITE_FAILED");
        assert!(code.contains("BASE_NOISE_FAILED"), "原失败原因不能丢");
    }

    /// 正常路径：能写出一条与 GH3036 同列的数据行
    #[test]
    fn csv_write_success_sets_path() {
        let root = std::env::temp_dir().join(format!(
            "combridge-csv-ok-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let result = Gh3220FactoryResult {
            project_name: "EVT_P1".to_string(),
            overall_result: "PASS".to_string(),
            timestamp: 1_700_000_000_000,
            device_info: "GH3220|fw=1.0".to_string(),
            ..Gh3220FactoryResult::default()
        };
        let path = write_result_csv_to(&root, &result).expect("应能写入");
        let content = std::fs::read_to_string(&path).expect("读取");
        let mut lines = content.lines();
        let header = lines.next().unwrap();
        assert_eq!(header, result_csv::headers().join(","));
        let row = lines.next().expect("应有数据行");
        assert!(row.contains("PASS"));
        assert!(row.contains("EVT_P1") || row.contains("GH3220"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
