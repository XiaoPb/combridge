//! GH3036 产测流程管理模块
//!
//! 本模块实现 GH3036 芯片的产测流程管理：
//! - 配置文件校验
//! - 自动化产测流程执行
//! - 测试结果保存

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Local;
use parking_lot::Mutex;
use tokio::runtime::Runtime;
use tracing::{error, info, warn};

use super::config_loader::ConfigLoader;
use super::efuse::{Gh3036EfuseReader, RegisterAccess};
use super::factory_compute::{CollectedFrames, CollectionSpec, FactoryFrameCollector};
use super::manager::Gh3036Manager;
use super::threshold_config::{
    evaluate_measurements, evaluate_test_item, generate_error_codes,
    validate_threshold_config_file, FactoryEvaluationResult, FactoryThresholdConfig, FailAction,
    TestItemConfig, ThresholdConfigValidation,
};
use super::types::{
    ChannelMeasurement, ConfigValidationResult, FactoryComputeMode, FactoryTestProgressEvent,
    FactoryTestResult, FactoryTestStatus, FactoryTestStep, FactoryTestStepResult, GhFuncFrame,
};
use crate::service::EventBus;

/// MCU 模式下的默认采集窗口：启动 TEST1 后至少跑这么久芯片才会给出结果。
/// 卡控配置里写了 `compute.timeout_ms` 时以配置为准。
const MCU_COLLECT_MS: u64 = 3_000;

/// 停止 TEST1 后留给芯片整理结果的时间。
const MCU_SETTLE_MS: u64 = 1_000;

/// 产测结果文件名里的芯片段（计划 G1-S4）。
///
/// 两个芯片的 `project` 可能同名，没有芯片段会把不同列结构的产测结果
/// 追加进同一个文件。与 `gh3220` 侧使用的小写 chip id 保持一致。
const GH3036_CHIP_ID: &str = "gh3036";

fn zero_uuid_bytes() -> Vec<u8> {
    vec![0; 32]
}

/// 归一化到 32 字节，供展示与落盘。
/// 设备可能只上报部分字节（固件桩只填自身长度，其余保持 0），
/// 这里保留实际内容并补零，不再丢弃不足 32 字节的读数——
/// 「是否读到」由 `uuid_bytes_valid` 判断。
fn normalize_uuid_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut normalized = zero_uuid_bytes();
    let copy_len = bytes.len().min(normalized.len());
    normalized[..copy_len].copy_from_slice(&bytes[..copy_len]);
    normalized
}

/// UUID 有效性判定：读到的长度非 0，且值不全为 0。
/// 不再要求前后两半各自非零——固件（含桩实现）只保证填充自身长度，
/// 后半段补零属正常情况，按两半判定会把合格片误杀。
fn uuid_bytes_valid(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().any(|byte| *byte != 0)
}

fn split_uuid_halves(bytes: &[u8]) -> ([u8; 16], [u8; 16]) {
    let mut first = [0u8; 16];
    let mut second = [0u8; 16];

    if bytes.len() >= 16 {
        first.copy_from_slice(&bytes[..16]);
    }
    if bytes.len() >= 32 {
        second.copy_from_slice(&bytes[16..32]);
    }

    (first, second)
}

fn uuid_halves_pass(bytes: &[u8]) -> (bool, bool) {
    let (first, second) = split_uuid_halves(bytes);
    let first_pass = first.iter().any(|byte| *byte != 0);
    let second_pass = second.iter().any(|byte| *byte != 0);
    (first_pass, second_pass)
}

fn supports_app_uuid(chip: Option<&str>) -> bool {
    chip.map(|chip| {
        let normalized = chip.to_ascii_lowercase();
        normalized.starts_with("gh3036") || normalized.starts_with("gh3038")
    })
    .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq)]
struct UuidResolution {
    uuid: Vec<u8>,
    step_data: Vec<Option<f64>>,
    success: bool,
    message: String,
}

fn uuid_channel_value(pass: bool) -> Option<f64> {
    Some(if pass { 1.0 } else { 0.0 })
}

fn resolve_uuid_result(
    source: &str,
    uuid_result: Result<Vec<u8>, String>,
    chip: Option<&str>,
) -> UuidResolution {
    let (uuid, raw_len, has_reading) = match uuid_result {
        Ok(bytes) => {
            let has_reading = uuid_bytes_valid(&bytes);
            (normalize_uuid_bytes(&bytes), bytes.len(), has_reading)
        }
        Err(error) => {
            warn!("[FactoryTest] {} UUID 读取失败: {}", source, error);
            (zero_uuid_bytes(), 0, false)
        }
    };

    let (first_pass, second_pass) = uuid_halves_pass(&uuid);
    let nonzero = uuid.iter().filter(|byte| **byte != 0).count();
    let step_data = vec![
        uuid_channel_value(first_pass),
        uuid_channel_value(second_pass),
    ];
    let chip_label = chip.unwrap_or("unknown");
    let message = format!("UUID {source} chip={chip_label} len={raw_len} nonzero={nonzero}");

    UuidResolution {
        uuid,
        step_data,
        // 长度非 0 且值不全为 0 即视为读到有效 UUID。
        success: has_reading,
        message,
    }
}

/// 解析产测配置目录。
///
/// 按优先级尝试，命中即返回：
/// 1. `<exe>/config/factory` —— 用户放自己配置的位置（也是开发时的布局）
/// 2. `<exe>/_up_/config/factory` —— tauri 打包 `../config/...` 资源后的落点
/// 3. `config/factory` —— 从仓库根直接运行时的相对路径
///
/// 打包用的 YAML 以仓库根 `config/factory/` 为源（`src-tauri/config/` 是运行期
/// 目录，已被 .gitignore 排除），tauri 会把它映射到第 2 条路径。
/// 这里一并兼容，用户无需关心配置究竟随包落在哪。
fn resolve_factory_config_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()));

    let Some(exe_dir) = exe_dir else {
        return PathBuf::from("config/factory");
    };

    let candidates = [
        exe_dir.join("config").join("factory"),
        // tauri 把 `../config/...` 这类越出 src-tauri 的资源放到 `_up_/` 下
        exe_dir.join("_up_").join("config").join("factory"),
    ];
    for dir in candidates {
        if dir.is_dir() {
            return dir;
        }
    }
    // 都不存在时返回首选路径，让校验给出「目录不存在」的明确报错
    exe_dir.join("config").join("factory")
}

pub struct FactoryTestManager {
    config_dir: Mutex<PathBuf>,
    status: Arc<Mutex<FactoryTestStatus>>,
    current_step: Arc<Mutex<FactoryTestStep>>,
    result: Arc<Mutex<Option<FactoryTestResult>>>,
    running: Arc<AtomicBool>,
    event_bus: Arc<EventBus>,
    thread_handle: Mutex<Option<thread::JoinHandle<()>>>,
    threshold_config: Mutex<Option<FactoryThresholdConfig>>,
    evaluation_result: Arc<Mutex<Option<FactoryEvaluationResult>>>,
    frame_collector: Arc<Mutex<FactoryFrameCollector>>,
    /// 最近一次终态消息（失败原因/完成说明）。
    /// 进度事件只在 EventBus 上广播一次，MCP 事后查询拿不到，故留一份快照。
    last_message: Arc<Mutex<Option<String>>>,
}

#[cfg(test)]
mod collector_lifecycle_tests {
    use std::collections::VecDeque;
    use std::sync::Arc;

    use super::super::types::{GhFuncFixIdx, GhFuncFrame};
    use super::*;
    use crate::service::EventBus;
    use tokio::runtime::Runtime;

    fn test1_frame(frame_cnt: u32) -> GhFuncFrame {
        GhFuncFrame {
            frame_cnt,
            id: GhFuncFixIdx::AlgoMax,
            ch_num: 0,
            data: Vec::new(),
            ..GhFuncFrame::default()
        }
    }

    fn spo2_frame(frame_cnt: u32) -> GhFuncFrame {
        GhFuncFrame {
            frame_cnt,
            id: GhFuncFixIdx::Spo2,
            ch_num: 0,
            data: Vec::new(),
            ..GhFuncFrame::default()
        }
    }

    #[test]
    fn collector_records_only_active_test1_frames_and_clears_between_steps() {
        let manager = FactoryTestManager::new(Arc::new(EventBus::new(8)));

        manager.start_frame_collection(CollectionSpec::ctr_defaults());
        manager.record_test1_frame(&test1_frame(1));
        manager.record_test1_frame(&spo2_frame(2));

        assert_eq!(manager.finish_frame_collection().frame_cnts, vec![1]);
        assert!(manager.finish_frame_collection().frame_cnts.is_empty());
    }

    #[test]
    fn chip_init_uses_app_mode_when_fg_fails_or_has_no_u16_channel() {
        assert_eq!(select_compute_mode(Ok(vec![])), FactoryComputeMode::App);
        assert_eq!(
            select_compute_mode(Err("timeout".into())),
            FactoryComputeMode::App
        );
    }

    #[test]
    fn mcu_hardware_fg_failure_returns_failed_channels_without_switching_mode() {
        let outcome = resolve_mcu_hardware_result(Err("timeout".into()), 3);
        assert_eq!(outcome.mode, FactoryComputeMode::Mcu);
        assert_eq!(outcome.measurements, vec![ChannelMeasurement::failed(); 3]);
    }

    #[test]
    fn chip_init_uses_app_mode_when_fs_fails() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 0,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::Mcu,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedChipInitRpc::new(vec![
            ("FS", vec!["0x01"], Err("timeout".to_string())),
            ("W", vec!["0x0020", "0x2919"], Ok(vec![])),
            ("R", vec!["0x0020"], Ok(vec![0x19, 0x29])),
        ]);

        let step_result = runtime
            .block_on(FactoryTestManager::run_chip_init_and_select_mode(
                &event_bus,
                &mut test_result,
                &rpc,
            ))
            .unwrap();

        assert_eq!(test_result.compute_mode, FactoryComputeMode::App);
        assert_eq!(test_result.chip_init_status, 1);
        assert!(step_result.success);
        assert_eq!(rpc.calls(), vec!["FS", "W", "R"]);
    }

    #[test]
    fn chip_init_uses_app_mode_when_fg_fails() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 0,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::Mcu,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedChipInitRpc::new(vec![
            ("FS", vec!["0x01"], Ok(vec![])),
            ("FG", vec!["0x01"], Err("timeout".to_string())),
            ("W", vec!["0x0020", "0x2919"], Ok(vec![])),
            ("R", vec!["0x0020"], Ok(vec![0x19, 0x29])),
        ]);

        let step_result = runtime
            .block_on(FactoryTestManager::run_chip_init_and_select_mode(
                &event_bus,
                &mut test_result,
                &rpc,
            ))
            .unwrap();

        assert_eq!(test_result.compute_mode, FactoryComputeMode::App);
        assert_eq!(test_result.chip_init_status, 1);
        assert!(step_result.success);
        assert_eq!(rpc.calls(), vec!["FS", "FG", "W", "R"]);
    }

    #[test]
    fn chip_init_uses_app_mode_when_fg_returns_empty_u16_list() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 0,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::Mcu,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedChipInitRpc::new(vec![
            ("FS", vec!["0x01"], Ok(vec![])),
            ("FG", vec!["0x01"], Ok(vec![0x01])),
            ("W", vec!["0x0020", "0x2919"], Ok(vec![])),
            ("R", vec!["0x0020"], Ok(vec![0x19, 0x29])),
        ]);

        let step_result = runtime
            .block_on(FactoryTestManager::run_chip_init_and_select_mode(
                &event_bus,
                &mut test_result,
                &rpc,
            ))
            .unwrap();

        assert_eq!(test_result.compute_mode, FactoryComputeMode::App);
        assert_eq!(test_result.chip_init_status, 1);
        assert!(step_result.success);
        assert_eq!(rpc.calls(), vec!["FS", "FG", "W", "R"]);
    }

    #[test]
    fn chip_init_locks_mcu_mode_for_nonempty_fg_response() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 0,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::App,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedChipInitRpc::new(vec![
            ("FS", vec!["0x01"], Ok(vec![])),
            ("FG", vec!["0x01"], Ok(vec![0x01, 0x00, 0x02, 0x00])),
        ]);

        let step_result = runtime
            .block_on(FactoryTestManager::run_chip_init_and_select_mode(
                &event_bus,
                &mut test_result,
                &rpc,
            ))
            .unwrap();

        assert_eq!(test_result.compute_mode, FactoryComputeMode::Mcu);
        assert_eq!(test_result.chip_init_status, 1);
        assert!(step_result.success);
        assert_eq!(step_result.data, vec![Some(1.0), Some(2.0)]);
        assert_eq!(rpc.calls(), vec!["FS", "FG"]);
    }

    #[test]
    fn uuid_helpers_split_and_support_app_chip_ids() {
        assert_eq!(zero_uuid_bytes(), vec![0; 32]);
        assert_eq!(normalize_uuid_bytes(&[1, 2, 3]).len(), 32);

        let mut bytes = vec![0; 32];
        bytes[0] = 1;
        bytes[16] = 2;
        let (first, second) = split_uuid_halves(&bytes);
        assert_eq!(first[0], 1);
        assert_eq!(second[0], 2);
        assert_eq!(uuid_halves_pass(&bytes), (true, true));
        assert!(supports_app_uuid(Some("gh3036")));
        assert!(supports_app_uuid(Some("GH3038A")));
        assert!(!supports_app_uuid(Some("gh3220")));
    }

    #[test]
    fn uuid_mcu_branch_reports_two_channels_from_32_bytes() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 1,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::Mcu,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedUuidManager::new(
            vec![
                ("FS", vec!["0x02"], Ok(vec![])),
                (
                    "FG",
                    vec!["0x02"],
                    Ok({
                        let mut bytes = vec![0; 32];
                        bytes[0] = 1;
                        bytes[16] = 2;
                        bytes
                    }),
                ),
            ],
            Vec::new(),
        );

        let step_result = runtime
            .block_on(FactoryTestManager::execute_uuid_step(
                &event_bus,
                &mut test_result,
                &rpc,
                Some("gh3036"),
            ))
            .unwrap()
            .unwrap();

        assert!(step_result.success);
        assert_eq!(step_result.data, vec![Some(1.0), Some(1.0)]);
        assert_eq!(test_result.uuid.len(), 32);
        assert_eq!(rpc.calls(), vec!["FS", "FG"]);
    }

    /// 固件桩 `factory_chip_uid_get` 只 memset 自身长度（默认 0xAA），
    /// 后半段为 0 属正常：长度非 0 且值不全为 0 就必须判合格。
    #[test]
    fn uuid_mcu_branch_accepts_stub_firmware_reading() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 1,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::Mcu,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedUuidManager::new(
            vec![
                ("FS", vec!["0x02"], Ok(vec![])),
                ("FG", vec!["0x02"], Ok(vec![0xAA; 16])),
            ],
            Vec::new(),
        );

        let step_result = runtime
            .block_on(FactoryTestManager::execute_uuid_step(
                &event_bus,
                &mut test_result,
                &rpc,
                None,
            ))
            .unwrap()
            .unwrap();

        assert!(
            step_result.success,
            "AA 桩值应判合格: {}",
            step_result.message
        );
        assert_eq!(test_result.uuid.len(), 32);
        assert!(test_result.uuid[..16].iter().all(|&b| b == 0xAA));
        assert!(step_result.message.contains("len=16"));

        // 长度 0 或全 0 仍然判失败
        let empty = resolve_uuid_result("MCU", Ok(Vec::new()), None);
        assert!(!empty.success);
        let zeros = resolve_uuid_result("MCU", Ok(vec![0; 32]), None);
        assert!(!zeros.success);
        assert!(!resolve_uuid_result("MCU", Err("timeout".to_string()), None).success);
    }

    #[test]
    fn uuid_app_branch_uses_efuse_reader_for_supported_chip() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 1,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::App,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let reads = vec![
            (0x0580, vec![0x0000]),
            (0x0584, vec![0x0000]),
            (0x058A, vec![0x0000]),
            (0x05A6, vec![0x0001]),
            (0x059E, vec![0x1111, 0x2222, 0x3333, 0x4444]),
            (0x0580, vec![0x0000]),
            (0x0584, vec![0x0000]),
            (0x058A, vec![0x0000]),
            (0x05A6, vec![0x0001]),
            (0x059E, vec![0x5555, 0x6666, 0x7777, 0x8888]),
            (0x0580, vec![0x0000]),
            (0x0584, vec![0x0000]),
            (0x058A, vec![0x0000]),
            (0x05A6, vec![0x0001]),
            (0x059E, vec![0x9999, 0xAAAA, 0xBBBB, 0xCCCC]),
            (0x0580, vec![0x0000]),
            (0x0584, vec![0x0000]),
            (0x058A, vec![0x0000]),
            (0x05A6, vec![0x0001]),
            (0x059E, vec![0xDDDD, 0xEEEE, 0xFFFF, 0x1111]),
        ];
        let rpc = ScriptedUuidManager::new(Vec::new(), reads);

        let step_result = runtime
            .block_on(FactoryTestManager::execute_uuid_step(
                &event_bus,
                &mut test_result,
                &rpc,
                Some("gh3036"),
            ))
            .unwrap()
            .unwrap();

        assert!(step_result.success);
        assert_eq!(step_result.data, vec![Some(1.0), Some(1.0)]);
        assert_eq!(test_result.uuid.len(), 32);
        assert!(test_result.uuid[..16].iter().any(|&b| b != 0));
        assert!(test_result.uuid[16..32].iter().any(|&b| b != 0));
    }

    #[test]
    fn uuid_app_branch_fails_for_unsupported_chip() {
        let runtime = Runtime::new().unwrap();
        let event_bus = Arc::new(EventBus::new(8));
        let mut test_result = FactoryTestResult {
            chip_init_status: 1,
            uuid: Vec::new(),
            compute_mode: FactoryComputeMode::App,
            base_noise: Vec::new(),
            ppg_noise: Vec::new(),
            lpctr: Vec::new(),
            lplctr: Vec::new(),
            overall_result: String::new(),
            timestamp: 0,
            device_info: String::new(),
            error_code: String::new(),
            project_name: String::new(),
        };
        let rpc = ScriptedUuidManager::new(Vec::new(), Vec::new());

        let step_result = runtime
            .block_on(FactoryTestManager::execute_uuid_step(
                &event_bus,
                &mut test_result,
                &rpc,
                Some("gh3220"),
            ))
            .unwrap()
            .unwrap();

        assert!(!step_result.success);
        assert_eq!(step_result.data, vec![Some(0.0), Some(0.0)]);
        assert_eq!(test_result.uuid, vec![0; 32]);
    }

    struct ScriptedChipInitRpc {
        script: Mutex<VecDeque<(String, Vec<String>, Result<Vec<u8>, String>)>>,
        calls: Mutex<Vec<String>>,
    }

    impl ScriptedChipInitRpc {
        fn new(script: Vec<(&'static str, Vec<&'static str>, Result<Vec<u8>, String>)>) -> Self {
            Self {
                script: Mutex::new(
                    script
                        .into_iter()
                        .map(|(command, params, result)| {
                            (
                                command.to_string(),
                                params.into_iter().map(|value| value.to_string()).collect(),
                                result,
                            )
                        })
                        .collect(),
                ),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().clone()
        }
    }

    #[async_trait]
    impl FactoryTestRpc for ScriptedChipInitRpc {
        async fn execute(&self, command: &str, params: &[String]) -> Result<Vec<u8>, String> {
            self.calls.lock().push(command.to_string());
            let (expected_command, expected_params, result) = self
                .script
                .lock()
                .pop_front()
                .expect("unexpected CHIP_INIT RPC call");
            assert_eq!(command, expected_command);
            assert_eq!(params, expected_params.as_slice());
            result
        }
    }

    struct ScriptedUuidManager {
        rpc_script: Mutex<VecDeque<(String, Vec<String>, Result<Vec<u8>, String>)>>,
        read_script: Mutex<VecDeque<(u16, Vec<u16>)>>,
        calls: Mutex<Vec<String>>,
        reads: Mutex<Vec<u16>>,
    }

    impl ScriptedUuidManager {
        fn new(
            rpc_script: Vec<(&'static str, Vec<&'static str>, Result<Vec<u8>, String>)>,
            read_script: Vec<(u16, Vec<u16>)>,
        ) -> Self {
            Self {
                rpc_script: Mutex::new(
                    rpc_script
                        .into_iter()
                        .map(|(command, params, result)| {
                            (
                                command.to_string(),
                                params.into_iter().map(|value| value.to_string()).collect(),
                                result,
                            )
                        })
                        .collect(),
                ),
                read_script: Mutex::new(read_script.into_iter().collect()),
                calls: Mutex::new(Vec::new()),
                reads: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().clone()
        }
    }

    #[async_trait]
    impl FactoryTestRpc for ScriptedUuidManager {
        async fn execute(&self, command: &str, params: &[String]) -> Result<Vec<u8>, String> {
            self.calls.lock().push(command.to_string());
            let (expected_command, expected_params, result) = self
                .rpc_script
                .lock()
                .pop_front()
                .expect("unexpected UUID RPC call");
            assert_eq!(command, expected_command);
            assert_eq!(params, expected_params.as_slice());
            result
        }
    }

    #[async_trait]
    impl RegisterAccess for ScriptedUuidManager {
        async fn read_u16(&self, address: u16, count: i32) -> Result<Vec<u16>, String> {
            self.reads.lock().push(address);
            let (expected_address, values) = self
                .read_script
                .lock()
                .pop_front()
                .expect("unexpected UUID register read");
            assert_eq!(address, expected_address);
            assert_eq!(count, values.len() as i32);
            Ok(values)
        }

        async fn write_u16(&self, _pairs: &[(u16, u16)]) -> Result<(), String> {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HardwareResolution {
    pub mode: FactoryComputeMode,
    pub measurements: Vec<ChannelMeasurement>,
}

pub fn select_compute_mode(result: Result<Vec<u16>, String>) -> FactoryComputeMode {
    match result {
        Ok(values) if !values.is_empty() => FactoryComputeMode::Mcu,
        _ => FactoryComputeMode::App,
    }
}

fn decode_u16_values(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect()
}

fn channel_measurements_from_u16(values: &[u16]) -> Vec<ChannelMeasurement> {
    values
        .iter()
        .copied()
        .map(|device_value| ChannelMeasurement {
            computed_value: None,
            device_value: Some(device_value),
        })
        .collect()
}

fn failed_measurements(count: usize) -> Vec<ChannelMeasurement> {
    vec![ChannelMeasurement::failed(); count]
}

pub fn resolve_mcu_hardware_result(
    result: Result<Vec<u8>, String>,
    channels: usize,
) -> HardwareResolution {
    let measurements = match result {
        Ok(bytes) => {
            let decoded = decode_u16_values(&bytes);
            if decoded.is_empty() || (channels > 0 && decoded.len() < channels) {
                failed_measurements(channels)
            } else if channels == 0 {
                channel_measurements_from_u16(&decoded)
            } else {
                channel_measurements_from_u16(&decoded[..channels.min(decoded.len())])
            }
        }
        Err(_) => failed_measurements(channels),
    };

    HardwareResolution {
        mode: FactoryComputeMode::Mcu,
        measurements,
    }
}

#[async_trait]
trait FactoryTestRpc: Send + Sync {
    async fn execute(&self, command: &str, params: &[String]) -> Result<Vec<u8>, String>;
}

#[async_trait]
impl FactoryTestRpc for Gh3036Manager {
    async fn execute(&self, command: &str, params: &[String]) -> Result<Vec<u8>, String> {
        self.execute_rpc(command, params).await
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

// SAFETY: All fields use parking_lot::Mutex, Arc, or AtomicBool which are Send+Sync.
unsafe impl Send for FactoryTestManager {}
unsafe impl Sync for FactoryTestManager {}

impl FactoryTestManager {
    async fn run_chip_init_and_select_mode<R: FactoryTestRpc + ?Sized>(
        event_bus: &Arc<EventBus>,
        test_result: &mut FactoryTestResult,
        rpc: &R,
    ) -> Result<FactoryTestStepResult, String> {
        let fs_result = rpc.execute("FS", &["0x01".to_string()]).await;
        let fg_result = match fs_result {
            Ok(_) => {
                tokio::time::sleep(Duration::from_millis(500)).await;
                rpc.execute("FG", &["0x01".to_string()]).await
            }
            Err(error) => Err(error),
        };

        if let Ok(bytes) = &fg_result {
            let values = decode_u16_values(bytes);
            if !values.is_empty() {
                let status = values[0];
                test_result.compute_mode = FactoryComputeMode::Mcu;
                test_result.chip_init_status = status;
                return Ok(FactoryTestStepResult {
                    step: FactoryTestStep::ChipInit,
                    success: status == 1,
                    message: format!("CHIP_INIT MCU status={status}"),
                    data: values
                        .into_iter()
                        .map(|value| Some(f64::from(value)))
                        .collect(),
                    timestamp: now_millis(),
                });
            }
        }

        test_result.compute_mode = FactoryComputeMode::App;
        let _ = rpc
            .execute("W", &["0x0020".to_string(), "0x2919".to_string()])
            .await;
        let readback = rpc.execute("R", &["0x0020".to_string()]).await;
        let status = readback
            .as_ref()
            .ok()
            .and_then(|bytes| decode_u16_values(bytes).first().copied())
            .filter(|value| *value == 0x2919)
            .map(|_| 1)
            .unwrap_or(0);
        test_result.chip_init_status = status;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::ChipInit,
            FactoryTestStatus::Running,
            0.12,
            "CHIP_INIT 未获取 MCU 通道，锁定 App 计算",
        );

        Ok(FactoryTestStepResult {
            step: FactoryTestStep::ChipInit,
            success: status == 1,
            message: format!("CHIP_INIT App fallback status={status}"),
            data: vec![Some(f64::from(status))],
            timestamp: now_millis(),
        })
    }

    pub fn new(event_bus: Arc<EventBus>) -> Self {
        let config_dir = resolve_factory_config_dir();

        Self {
            config_dir: Mutex::new(config_dir),
            status: Arc::new(Mutex::new(FactoryTestStatus::Idle)),
            current_step: Arc::new(Mutex::new(FactoryTestStep::Idle)),
            result: Arc::new(Mutex::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            event_bus,
            thread_handle: Mutex::new(None),
            threshold_config: Mutex::new(None),
            evaluation_result: Arc::new(Mutex::new(None)),
            frame_collector: Arc::new(Mutex::new(FactoryFrameCollector::default())),
            last_message: Arc::new(Mutex::new(None)),
        }
    }

    /// 最近一次产测的终态消息（失败原因或完成说明）。
    pub fn last_message(&self) -> Option<String> {
        self.last_message.lock().clone()
    }

    pub fn set_config_dir(&self, dir: PathBuf) {
        info!("[FactoryTest] 配置目录设置为: {}", dir.display());
        let mut config_dir = self.config_dir.lock();
        *config_dir = dir.clone();
        drop(config_dir);

        {
            let mut threshold_config = self.threshold_config.lock();
            *threshold_config = None;
        }

        match FactoryThresholdConfig::find_config_file(&dir) {
            Some(config_file) => match FactoryThresholdConfig::from_file(&config_file) {
                Ok(config) => {
                    info!(
                        "[FactoryTest] 加载卡控配置成功: {} (项目: {})",
                        config_file.display(),
                        config.project
                    );
                    let mut threshold_config = self.threshold_config.lock();
                    *threshold_config = Some(config);
                }
                Err(e) => {
                    error!("[FactoryTest] 加载卡控配置失败: {}", e);
                }
            },
            None => {
                let all_configs = FactoryThresholdConfig::find_all_config_files(&dir);
                if all_configs.is_empty() {
                    info!("[FactoryTest] 未找到卡控配置文件 (factory_config_*.yaml)");
                } else if all_configs.len() > 1 {
                    warn!(
                        "[FactoryTest] 找到多个卡控配置文件，请确保只有一个: {:?}",
                        all_configs
                    );
                }
            }
        }
    }

    pub fn get_threshold_config(&self) -> Option<FactoryThresholdConfig> {
        self.threshold_config.lock().clone()
    }

    pub fn get_evaluation_result(&self) -> Option<FactoryEvaluationResult> {
        self.evaluation_result.lock().clone()
    }

    pub fn start_frame_collection(&self, spec: CollectionSpec) {
        self.frame_collector.lock().start(spec);
    }

    pub fn record_test1_frame(&self, frame: &GhFuncFrame) {
        self.frame_collector.lock().push_frame(frame.clone());
    }

    pub fn finish_frame_collection(&self) -> CollectedFrames {
        self.frame_collector.lock().finish()
    }

    pub fn is_frame_collection_complete(&self) -> bool {
        self.frame_collector.lock().is_complete()
    }

    fn reset_frame_collection(&self) {
        let _ = self.finish_frame_collection();
    }

    pub fn validate_threshold_config(&self) -> ThresholdConfigValidation {
        let config_dir = self.config_dir.lock();
        validate_threshold_config_file(&config_dir)
    }

    pub fn get_config_dir(&self) -> PathBuf {
        self.config_dir.lock().clone()
    }

    pub fn get_status(&self) -> FactoryTestStatus {
        *self.status.lock()
    }

    pub fn get_current_step(&self) -> FactoryTestStep {
        *self.current_step.lock()
    }

    pub fn get_result(&self) -> Option<FactoryTestResult> {
        self.result.lock().clone()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn find_config_file(dir: &Path, pattern: &str) -> Result<Option<PathBuf>, String> {
        if !dir.exists() {
            return Err(format!("配置目录不存在: {}", dir.display()));
        }

        let pattern_lower = pattern.to_lowercase();
        let entries = std::fs::read_dir(dir).map_err(|e| format!("读取目录失败: {}", e))?;

        let mut matches: Vec<PathBuf> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(file_name) = path.file_name() {
                let file_name_str = file_name.to_string_lossy().to_lowercase();
                if file_name_str.contains(&pattern_lower) {
                    if let Some(ext) = path.extension() {
                        let ext_str = ext.to_string_lossy().to_lowercase();
                        if ext_str.ends_with("config") || ext_str == "ini" {
                            matches.push(path);
                        }
                    }
                }
            }
        }

        if matches.len() > 1 {
            return Err(format!("找到多个 {} 配置文件: {:?}", pattern, matches));
        }

        Ok(matches.into_iter().next())
    }

    pub fn validate_config_dir(&self) -> ConfigValidationResult {
        let config_dir = self.config_dir.lock();
        let dir = config_dir.clone();
        drop(config_dir);
        let threshold_config = self.threshold_config.lock().clone();
        let is_enabled = |item: Option<&TestItemConfig>| match item {
            Some(config) => config.enabled,
            None => true,
        };

        let mut result = ConfigValidationResult {
            base_noise_config: None,
            ppg_noise_config: None,
            lpctr_config: None,
            lplctr_config: None,
            errors: Vec::new(),
            is_valid: true,
        };

        if is_enabled(
            threshold_config
                .as_ref()
                .and_then(|config| config.tests.base_noise.as_ref()),
        ) {
            match Self::find_config_file(&dir, "base_noise") {
                Ok(Some(path)) => {
                    result.base_noise_config = Some(path.to_string_lossy().to_string());
                }
                Ok(None) => {
                    result.errors.push("未找到 base_noise 配置文件".to_string());
                    result.is_valid = false;
                }
                Err(e) => {
                    result
                        .errors
                        .push(format!("查找 base_noise 配置失败: {}", e));
                    result.is_valid = false;
                }
            }
        }

        if is_enabled(
            threshold_config
                .as_ref()
                .and_then(|config| config.tests.ppg_noise.as_ref()),
        ) {
            match Self::find_config_file(&dir, "ppg_noise") {
                Ok(Some(path)) => {
                    result.ppg_noise_config = Some(path.to_string_lossy().to_string());
                }
                Ok(None) => {
                    result.errors.push("未找到 ppg_noise 配置文件".to_string());
                    result.is_valid = false;
                }
                Err(e) => {
                    result
                        .errors
                        .push(format!("查找 ppg_noise 配置失败: {}", e));
                    result.is_valid = false;
                }
            }
        }

        if is_enabled(
            threshold_config
                .as_ref()
                .and_then(|config| config.tests.lpctr.as_ref()),
        ) {
            match Self::find_config_file(&dir, "lpctr") {
                Ok(Some(path)) => {
                    result.lpctr_config = Some(path.to_string_lossy().to_string());
                }
                Ok(None) => {
                    result.errors.push("未找到 lpctr 配置文件".to_string());
                    result.is_valid = false;
                }
                Err(e) => {
                    result.errors.push(format!("查找 lpctr 配置失败: {}", e));
                    result.is_valid = false;
                }
            }
        }

        if is_enabled(
            threshold_config
                .as_ref()
                .and_then(|config| config.tests.lplctr.as_ref()),
        ) {
            match Self::find_config_file(&dir, "lplctr") {
                Ok(Some(path)) => {
                    result.lplctr_config = Some(path.to_string_lossy().to_string());
                }
                Ok(None) => {
                    result.errors.push("未找到 lplctr 配置文件".to_string());
                    result.is_valid = false;
                }
                Err(e) => {
                    result.errors.push(format!("查找 lplctr 配置失败: {}", e));
                    result.is_valid = false;
                }
            }
        }

        result
    }

    pub fn start_test(&self, gh3036_manager: Arc<Gh3036Manager>) -> Result<(), String> {
        info!(
            "[FactoryTest] start_test 被调用, running={}",
            self.running.load(Ordering::SeqCst)
        );

        if self.running.load(Ordering::SeqCst) {
            error!("[FactoryTest] 产测流程已在运行中，拒绝启动");
            return Err("产测流程已在运行中".to_string());
        }

        {
            let mut handle = self.thread_handle.lock();
            if let Some(thread) = handle.take() {
                info!("[FactoryTest] 等待之前的线程结束...");
                drop(handle);
                let _ = thread.join();
                info!("[FactoryTest] 之前的线程已结束");
            }
        }

        let threshold_validation = self.validate_threshold_config();
        if !threshold_validation.is_valid {
            error!(
                "[FactoryTest] 卡控配置校验失败: {:?}",
                threshold_validation.errors
            );
            return Err(format!(
                "卡控配置校验失败: {}",
                threshold_validation.errors.join("；")
            ));
        }
        let config_dir = self.config_dir.lock().clone();
        let config_file = FactoryThresholdConfig::find_config_file(&config_dir)
            .ok_or_else(|| "未找到唯一的卡控配置文件".to_string())?;
        let threshold_config = FactoryThresholdConfig::from_file(&config_file)?;
        threshold_config.validate()?;
        *self.threshold_config.lock() = Some(threshold_config);

        let validation = self.validate_config_dir();
        if !validation.is_valid {
            error!("[FactoryTest] 配置文件校验失败: {:?}", validation.errors);
            return Err(format!("配置文件校验失败: {:?}", validation.errors));
        }

        info!("[FactoryTest] 配置校验通过，开始启动产测流程");

        self.reset_frame_collection();
        self.running.store(true, Ordering::SeqCst);
        {
            let mut status = self.status.lock();
            *status = FactoryTestStatus::Running;
        }
        {
            let mut current_step = self.current_step.lock();
            *current_step = FactoryTestStep::Prepare;
        }
        {
            let mut result = self.result.lock();
            *result = None;
        }
        {
            let mut evaluation_result = self.evaluation_result.lock();
            *evaluation_result = None;
        }

        self.publish_progress(
            FactoryTestStep::Prepare,
            FactoryTestStatus::Running,
            0.0,
            "产测流程开始",
        );

        let running = self.running.clone();
        let event_bus = self.event_bus.clone();
        let config_dir = self.config_dir.lock().clone();
        let status_state = self.status.clone();
        let current_step_state = self.current_step.clone();
        let result_state = self.result.clone();
        let manager = gh3036_manager;
        let threshold_config = self.threshold_config.lock().clone();
        let evaluation_result_clone = self.evaluation_result.clone();
        let frame_collector = self.frame_collector.clone();
        let last_message = self.last_message.clone();
        *last_message.lock() = None;

        let thread_handle = thread::spawn(move || {
            info!("[FactoryTest] 产测流程线程启动");

            let rt = match Runtime::new() {
                Ok(rt) => rt,
                Err(e) => {
                    let reason = format!("创建 Tokio runtime 失败: {}", e);
                    error!("[FactoryTest] {}", reason);
                    Self::set_state(
                        &status_state,
                        &current_step_state,
                        FactoryTestStatus::Failed,
                        FactoryTestStep::Prepare,
                    );
                    Self::publish_progress_static(
                        &event_bus,
                        FactoryTestStep::Prepare,
                        FactoryTestStatus::Failed,
                        0.0,
                        &reason,
                    );
                    running.store(false, Ordering::SeqCst);
                    return;
                }
            };

            let mut test_result = FactoryTestResult {
                chip_init_status: 0,
                uuid: Vec::new(),
                compute_mode: FactoryComputeMode::Mcu,
                base_noise: Vec::new(),
                ppg_noise: Vec::new(),
                lpctr: Vec::new(),
                lplctr: Vec::new(),
                overall_result: "PASS".to_string(),
                timestamp: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
                device_info: String::new(),
                error_code: String::new(),
                project_name: String::new(),
            };

            if let Some(tx_channel) = manager.get_tx_channel() {
                test_result.device_info = tx_channel.device_id;
            }

            if let Some(ref config) = threshold_config {
                test_result.project_name = config.project.clone();
            }

            let all_steps: [(FactoryTestStep, f32, f32); 8] = [
                (FactoryTestStep::Prepare, 0.0, 0.05),
                (FactoryTestStep::ChipInit, 0.05, 0.15),
                (FactoryTestStep::Uuid, 0.15, 0.25),
                (FactoryTestStep::BaseNoise, 0.25, 0.40),
                (FactoryTestStep::PpgNoise, 0.40, 0.55),
                (FactoryTestStep::Lpctr, 0.55, 0.70),
                (FactoryTestStep::EnvironmentSwitch, 0.70, 0.75),
                (FactoryTestStep::Lplctr, 0.75, 0.90),
            ];

            let steps: Vec<_> = all_steps
                .into_iter()
                .filter(|(step, _, _)| Self::should_execute_step(&threshold_config, *step))
                .collect();
            let mut evaluation = threshold_config
                .as_ref()
                .map(Self::initial_evaluation_result);
            let fail_action = threshold_config
                .as_ref()
                .and_then(|config| config.global.as_ref())
                .map(|global| global.fail_action)
                .unwrap_or_default();
            let mut failure_reason: Option<String> = None;
            let mut failure_step: Option<FactoryTestStep> = None;

            for (step, progress_start, progress_end) in &steps {
                if !running.load(Ordering::SeqCst) {
                    info!("[FactoryTest] 产测流程被停止");
                    break;
                }

                Self::set_state(
                    &status_state,
                    &current_step_state,
                    FactoryTestStatus::Running,
                    *step,
                );
                Self::publish_progress_static(
                    &event_bus,
                    *step,
                    FactoryTestStatus::Running,
                    *progress_start,
                    &format!("执行步骤: {:?}", step),
                );

                let step_result = rt.block_on(Self::execute_step(
                    *step,
                    &config_dir,
                    &mut test_result,
                    &event_bus,
                    &manager,
                    threshold_config
                        .as_ref()
                        .and_then(|config| config.chip.as_deref()),
                    threshold_config.as_ref(),
                    &running,
                    &frame_collector,
                ));

                match step_result {
                    Ok(step_result_opt) => {
                        if let Some(mut step_result) = step_result_opt {
                            if let (Some(config), Some(evaluation_result)) =
                                (threshold_config.as_ref(), evaluation.as_mut())
                            {
                                if let Some((test_name, item_config, values)) =
                                    Self::evaluation_input(config, &test_result, *step)
                                {
                                    let item_result =
                                        evaluate_measurements(test_name, item_config, &values);
                                    step_result.success = item_result.pass;
                                    step_result.message = item_result.message.clone();
                                    evaluation_result.add_test_result(item_result);
                                }
                            }

                            Self::publish_step_result_static(
                                &event_bus,
                                FactoryTestStatus::Running,
                                *progress_end,
                                step_result.clone(),
                            );

                            if !step_result.success {
                                test_result.overall_result = "FAIL".to_string();
                                if Self::should_stop_after_threshold_failure(
                                    fail_action,
                                    step_result.success,
                                ) {
                                    Self::append_failure_reason(
                                        &mut failure_reason,
                                        format!(
                                            "测试项 {:?} 卡控失败: {}",
                                            step, step_result.message
                                        ),
                                    );
                                    failure_step = Some(*step);
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        error!("[FactoryTest] 步骤 {:?} 执行失败: {}", step, e);
                        test_result.overall_result = "FAIL".to_string();
                        Self::append_failure_reason(
                            &mut failure_reason,
                            format!("步骤 {:?} 执行失败: {}", step, e),
                        );
                        failure_step = Some(*step);
                        break;
                    }
                }

                Self::publish_progress_static(
                    &event_bus,
                    *step,
                    FactoryTestStatus::Running,
                    *progress_end,
                    &format!("步骤 {:?} 完成", step),
                );

                if *step == FactoryTestStep::EnvironmentSwitch {
                    Self::set_state(
                        &status_state,
                        &current_step_state,
                        FactoryTestStatus::WaitingForEnvironmentSwitch,
                        FactoryTestStep::EnvironmentSwitch,
                    );
                    Self::publish_progress_static(
                        &event_bus,
                        FactoryTestStep::EnvironmentSwitch,
                        FactoryTestStatus::WaitingForEnvironmentSwitch,
                        *progress_end,
                        "等待切换测试环境",
                    );

                    while running.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(100));
                        let current_status = *status_state.lock();
                        if current_status == FactoryTestStatus::Running {
                            break;
                        }
                    }
                }
            }

            if running.load(Ordering::SeqCst) {
                Self::set_state(
                    &status_state,
                    &current_step_state,
                    FactoryTestStatus::Running,
                    FactoryTestStep::Cleanup,
                );
                Self::publish_progress_static(
                    &event_bus,
                    FactoryTestStep::Cleanup,
                    FactoryTestStatus::Running,
                    0.90,
                    "执行清理步骤",
                );

                match rt.block_on(Self::execute_cleanup_step(&event_bus, &manager)) {
                    Ok(Some(step_result)) => Self::publish_step_result_static(
                        &event_bus,
                        FactoryTestStatus::Running,
                        0.95,
                        step_result,
                    ),
                    Ok(None) => {}
                    Err(error) => {
                        let cleanup_reason = format!("清理步骤执行失败: {}", error);
                        error!("[FactoryTest] {}", cleanup_reason);
                        test_result.overall_result = "FAIL".to_string();
                        Self::append_failure_reason(&mut failure_reason, cleanup_reason);
                        failure_step.get_or_insert(FactoryTestStep::Cleanup);
                    }
                }

                if let Some(eval_result) = evaluation.as_ref() {
                    let error_result = generate_error_codes(
                        test_result.chip_init_status,
                        &test_result.uuid,
                        eval_result,
                    );
                    test_result.error_code = error_result.error_codes.join(",");

                    if error_result.has_error {
                        test_result.overall_result = "FAIL".to_string();
                    }

                    *evaluation_result_clone.lock() = Some(eval_result.clone());
                }

                let _ = frame_collector.lock().finish();

                let project_name = if test_result.project_name.is_empty() {
                    "unknown".to_string()
                } else {
                    test_result.project_name.clone()
                };

                if let Err(e) = Self::save_result_to_csv(&test_result, &project_name) {
                    error!("[FactoryTest] 保存结果失败: {}", e);
                }

                *result_state.lock() = Some(test_result.clone());

                let (terminal_status, terminal_step, message) = match failure_reason {
                    Some(reason) => (
                        FactoryTestStatus::Failed,
                        failure_step.unwrap_or(FactoryTestStep::Cleanup),
                        reason,
                    ),
                    None => (
                        FactoryTestStatus::Completed,
                        FactoryTestStep::Completed,
                        format!("产测完成，结果: {}", test_result.overall_result),
                    ),
                };
                Self::set_state(
                    &status_state,
                    &current_step_state,
                    terminal_status,
                    terminal_step,
                );
                *last_message.lock() = Some(message.clone());
                Self::publish_progress_static(
                    &event_bus,
                    terminal_step,
                    terminal_status,
                    1.0,
                    &message,
                );
            }

            running.store(false, Ordering::SeqCst);
            info!("[FactoryTest] 产测流程线程结束, running 已重置为 false");
        });

        {
            let mut handle = self.thread_handle.lock();
            *handle = Some(thread_handle);
        }

        Ok(())
    }

    pub fn stop_test(&self) -> Result<(), String> {
        if !self.running.load(Ordering::SeqCst) {
            return Err("产测流程未在运行".to_string());
        }

        self.running.store(false, Ordering::SeqCst);
        {
            let mut status = self.status.lock();
            *status = FactoryTestStatus::Stopped;
        }
        {
            let mut current_step = self.current_step.lock();
            *current_step = FactoryTestStep::Idle;
        }

        self.publish_progress(
            FactoryTestStep::Idle,
            FactoryTestStatus::Stopped,
            0.0,
            "产测流程已停止",
        );

        let mut handle = self.thread_handle.lock();
        if let Some(thread) = handle.take() {
            let _ = thread.join();
        }

        self.reset_frame_collection();

        Ok(())
    }

    pub fn continue_test(&self) -> Result<(), String> {
        let current_status = *self.status.lock();
        if current_status != FactoryTestStatus::WaitingForEnvironmentSwitch {
            return Err("当前不在等待环境切换状态".to_string());
        }

        {
            let mut status = self.status.lock();
            *status = FactoryTestStatus::Running;
        }
        {
            let mut current_step = self.current_step.lock();
            *current_step = FactoryTestStep::Lplctr;
        }

        self.publish_progress(
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.75,
            "环境切换完成，继续测试",
        );

        Ok(())
    }

    async fn execute_step(
        step: FactoryTestStep,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        event_bus: &Arc<EventBus>,
        manager: &Gh3036Manager,
        chip: Option<&str>,
        threshold_config: Option<&FactoryThresholdConfig>,
        running: &AtomicBool,
        frame_collector: &Arc<Mutex<FactoryFrameCollector>>,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        match step {
            FactoryTestStep::Prepare => Self::execute_prepare_step(event_bus, manager).await,
            FactoryTestStep::ChipInit => {
                Self::execute_chip_init_step(event_bus, test_result, manager).await
            }
            FactoryTestStep::Uuid => {
                Self::execute_uuid_step(event_bus, test_result, manager, chip).await
            }
            FactoryTestStep::BaseNoise => {
                Self::run_hardware_test(
                    FactoryTestStep::BaseNoise,
                    event_bus,
                    config_dir,
                    test_result,
                    manager,
                    chip,
                    threshold_config,
                    running,
                    frame_collector,
                )
                .await
            }
            FactoryTestStep::PpgNoise => {
                Self::run_hardware_test(
                    FactoryTestStep::PpgNoise,
                    event_bus,
                    config_dir,
                    test_result,
                    manager,
                    chip,
                    threshold_config,
                    running,
                    frame_collector,
                )
                .await
            }
            FactoryTestStep::Lpctr => {
                Self::run_hardware_test(
                    FactoryTestStep::Lpctr,
                    event_bus,
                    config_dir,
                    test_result,
                    manager,
                    chip,
                    threshold_config,
                    running,
                    frame_collector,
                )
                .await
            }
            FactoryTestStep::EnvironmentSwitch => Ok(None),
            FactoryTestStep::Lplctr => {
                Self::run_hardware_test(
                    FactoryTestStep::Lplctr,
                    event_bus,
                    config_dir,
                    test_result,
                    manager,
                    chip,
                    threshold_config,
                    running,
                    frame_collector,
                )
                .await
            }
            FactoryTestStep::Cleanup => Self::execute_cleanup_step(event_bus, manager).await,
            FactoryTestStep::Idle | FactoryTestStep::Completed => Ok(None),
        }
    }

    fn should_execute_step(
        threshold_config: &Option<FactoryThresholdConfig>,
        step: FactoryTestStep,
    ) -> bool {
        let Some(config) = threshold_config else {
            return true;
        };

        match step {
            FactoryTestStep::BaseNoise => config
                .tests
                .base_noise
                .as_ref()
                .is_some_and(|item| item.enabled),
            FactoryTestStep::PpgNoise => config
                .tests
                .ppg_noise
                .as_ref()
                .is_some_and(|item| item.enabled),
            FactoryTestStep::Lpctr => config.tests.lpctr.as_ref().is_some_and(|item| item.enabled),
            FactoryTestStep::EnvironmentSwitch | FactoryTestStep::Lplctr => config
                .tests
                .lplctr
                .as_ref()
                .is_some_and(|item| item.enabled),
            _ => true,
        }
    }

    fn should_stop_after_threshold_failure(fail_action: FailAction, step_passed: bool) -> bool {
        !step_passed && fail_action == FailAction::Stop
    }

    fn append_failure_reason(failure_reason: &mut Option<String>, reason: impl Into<String>) {
        let reason = reason.into();
        match failure_reason {
            Some(existing) => {
                existing.push('；');
                existing.push_str(&reason);
            }
            None => *failure_reason = Some(reason),
        }
    }

    fn initial_evaluation_result(config: &FactoryThresholdConfig) -> FactoryEvaluationResult {
        let mut result = FactoryEvaluationResult::new(&config.project);
        for (test_name, item_config) in [
            ("base_noise", config.tests.base_noise.as_ref()),
            ("ppg_noise", config.tests.ppg_noise.as_ref()),
            ("lpctr", config.tests.lpctr.as_ref()),
            ("lplctr", config.tests.lplctr.as_ref()),
        ] {
            if !item_config.is_some_and(|item| item.enabled) {
                result.add_test_result(evaluate_test_item(test_name, item_config, &[]));
            }
        }
        result
    }

    fn evaluation_input<'a>(
        config: &'a FactoryThresholdConfig,
        result: &'a FactoryTestResult,
        step: FactoryTestStep,
    ) -> Option<(&'static str, Option<&'a TestItemConfig>, Vec<Option<f64>>)> {
        match step {
            FactoryTestStep::BaseNoise => Some((
                "base_noise",
                config.tests.base_noise.as_ref(),
                result
                    .base_noise
                    .iter()
                    .map(ChannelMeasurement::evaluation_value)
                    .collect(),
            )),
            FactoryTestStep::PpgNoise => Some((
                "ppg_noise",
                config.tests.ppg_noise.as_ref(),
                result
                    .ppg_noise
                    .iter()
                    .map(ChannelMeasurement::evaluation_value)
                    .collect(),
            )),
            FactoryTestStep::Lpctr => Some((
                "lpctr",
                config.tests.lpctr.as_ref(),
                result
                    .lpctr
                    .iter()
                    .map(ChannelMeasurement::evaluation_value)
                    .collect(),
            )),
            FactoryTestStep::Lplctr => Some((
                "lplctr",
                config.tests.lplctr.as_ref(),
                result
                    .lplctr
                    .iter()
                    .map(ChannelMeasurement::evaluation_value)
                    .collect(),
            )),
            _ => None,
        }
    }

    async fn execute_prepare_step(
        event_bus: &Arc<EventBus>,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行准备步骤: 切换工作模式为 2");

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Prepare,
            FactoryTestStatus::Running,
            0.02,
            "切换工作模式为 2",
        );

        manager
            .execute_rpc("M", &["2".to_string()])
            .await
            .map_err(|e| format!("设置工作模式失败: {}", e))?;

        info!("[FactoryTest] 工作模式已切换为 2");

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Prepare,
            FactoryTestStatus::Running,
            0.04,
            "关闭全部功能",
        );

        manager
            .execute_rpc("S", &["0x0".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("关闭功能失败: {}", e))?;

        info!("[FactoryTest] 全部功能已关闭");

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::Prepare,
            success: true,
            message: "准备步骤完成".to_string(),
            data: Vec::new(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    async fn execute_chip_init_step(
        event_bus: &Arc<EventBus>,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        Self::run_chip_init_and_select_mode(event_bus, test_result, manager)
            .await
            .map(Some)
    }

    async fn execute_uuid_step<R>(
        event_bus: &Arc<EventBus>,
        test_result: &mut FactoryTestResult,
        manager: &R,
        chip: Option<&str>,
    ) -> Result<Option<FactoryTestStepResult>, String>
    where
        R: FactoryTestRpc + RegisterAccess + ?Sized,
    {
        info!("[FactoryTest] 执行 UUID 读取步骤: CMD_FACTORY_SET_MODE 0x02");

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Uuid,
            FactoryTestStatus::Running,
            0.18,
            "发送 UUID 读取命令 FS 0x02",
        );

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Uuid,
            FactoryTestStatus::Running,
            0.20,
            "读取 UUID 结果",
        );

        let resolution = match test_result.compute_mode {
            FactoryComputeMode::Mcu => {
                manager
                    .execute("FS", &["0x02".to_string()])
                    .await
                    .map_err(|e| format!("设置产测模式 0x02 失败: {}", e))?;
                thread::sleep(Duration::from_millis(100));

                let result = manager
                    .execute("FG", &["0x02".to_string()])
                    .await
                    .map_err(|e| format!("获取产测模式 0x02 结果失败: {}", e))?;
                resolve_uuid_result("MCU", Ok(result), chip)
            }
            FactoryComputeMode::App => {
                if supports_app_uuid(chip) {
                    match Gh3036EfuseReader::read_all(manager).await {
                        Ok(bytes) => resolve_uuid_result("APP", Ok(bytes), chip),
                        Err(error) => resolve_uuid_result("APP", Err(error), chip),
                    }
                } else {
                    resolve_uuid_result("APP", Err("unsupported chip".to_string()), chip)
                }
            }
        };

        test_result.uuid = resolution.uuid.clone();

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::Uuid,
            success: resolution.success,
            message: resolution.message,
            data: resolution.step_data,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    fn hardware_test_spec(step: FactoryTestStep) -> Option<(&'static str, u8, f32, f32)> {
        match step {
            FactoryTestStep::BaseNoise => Some(("base_noise", 0x04, 0.26, 0.39)),
            FactoryTestStep::PpgNoise => Some(("ppg_noise", 0x08, 0.42, 0.54)),
            FactoryTestStep::Lpctr => Some(("lpctr", 0x10, 0.58, 0.69)),
            FactoryTestStep::Lplctr => Some(("lplctr", 0x20, 0.78, 0.89)),
            _ => None,
        }
    }

    fn set_hardware_measurements(
        result: &mut FactoryTestResult,
        step: FactoryTestStep,
        measurements: Vec<ChannelMeasurement>,
    ) {
        match step {
            FactoryTestStep::BaseNoise => result.base_noise = measurements,
            FactoryTestStep::PpgNoise => result.ppg_noise = measurements,
            FactoryTestStep::Lpctr => result.lpctr = measurements,
            FactoryTestStep::Lplctr => result.lplctr = measurements,
            _ => {}
        }
    }

    fn hardware_test_measurements(
        result: &FactoryTestResult,
        step: FactoryTestStep,
    ) -> &[ChannelMeasurement] {
        match step {
            FactoryTestStep::BaseNoise => &result.base_noise,
            FactoryTestStep::PpgNoise => &result.ppg_noise,
            FactoryTestStep::Lpctr => &result.lpctr,
            FactoryTestStep::Lplctr => &result.lplctr,
            _ => &[],
        }
    }

    fn hardware_test_channels(item: Option<&TestItemConfig>) -> usize {
        item.and_then(|config| config.channels).unwrap_or(0)
    }

    #[cfg(test)]
    fn hardware_test_command_order(mode: FactoryComputeMode, test_mode: u8) -> Vec<String> {
        let mut commands = Vec::new();
        if mode == FactoryComputeMode::Mcu {
            commands.push(format!("FS 0x{test_mode:02X}"));
        }
        commands.extend([
            "D 0".to_string(),
            "L".to_string(),
            "D 1".to_string(),
            "S 0x40 0".to_string(),
            "S 0x40 1".to_string(),
        ]);
        if mode == FactoryComputeMode::Mcu {
            commands.push(format!("FG 0x{test_mode:02X}"));
        }
        commands
    }

    async fn run_hardware_test(
        step: FactoryTestStep,
        event_bus: &Arc<EventBus>,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
        chip: Option<&str>,
        threshold_config: Option<&FactoryThresholdConfig>,
        running: &AtomicBool,
        frame_collector: &Arc<Mutex<FactoryFrameCollector>>,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        let Some((test_name, mode, progress_start, _progress_end)) = Self::hardware_test_spec(step)
        else {
            return Ok(None);
        };
        let item = threshold_config.and_then(|config| match step {
            FactoryTestStep::BaseNoise => config.tests.base_noise.as_ref(),
            FactoryTestStep::PpgNoise => config.tests.ppg_noise.as_ref(),
            FactoryTestStep::Lpctr => config.tests.lpctr.as_ref(),
            FactoryTestStep::Lplctr => config.tests.lplctr.as_ref(),
            _ => None,
        });
        let channels = Self::hardware_test_channels(item);
        let failed = || failed_measurements(channels);
        let finish = |test_result: &FactoryTestResult, success: bool, message: String| {
            let data = Self::hardware_test_measurements(test_result, step)
                .iter()
                .map(ChannelMeasurement::evaluation_value)
                .collect();
            FactoryTestStepResult {
                step,
                success,
                message,
                data,
                timestamp: now_millis(),
            }
        };

        let config_file = match Self::find_config_file(config_dir, test_name) {
            Err(error) => {
                Self::set_hardware_measurements(test_result, step, failed());
                return Ok(Some(finish(test_result, false, error)));
            }
            Ok(Some(path)) => path,
            Ok(None) => {
                Self::set_hardware_measurements(test_result, step, failed());
                return Ok(Some(finish(
                    test_result,
                    false,
                    format!("未找到 {test_name} 配置文件"),
                )));
            }
        };
        let config_loader = match ConfigLoader::from_file(&config_file) {
            Ok(loader) if !loader.is_empty() => loader,
            Ok(_) => {
                Self::set_hardware_measurements(test_result, step, failed());
                return Ok(Some(finish(
                    test_result,
                    false,
                    format!("{test_name} 寄存器列表为空"),
                )));
            }
            Err(error) => {
                Self::set_hardware_measurements(test_result, step, failed());
                return Ok(Some(finish(test_result, false, error)));
            }
        };

        Self::publish_progress_static(
            event_bus,
            step,
            FactoryTestStatus::Running,
            progress_start,
            &format!("加载配置文件: {}", config_file.display()),
        );

        if test_result.compute_mode == FactoryComputeMode::Mcu {
            if let Err(error) = manager.execute_rpc("FS", &[format!("0x{mode:02X}")]).await {
                Self::set_hardware_measurements(test_result, step, failed());
                return Ok(Some(finish(
                    test_result,
                    false,
                    format!("设置产测模式失败: {error}"),
                )));
            }
            thread::sleep(Duration::from_millis(100));
        }

        let mut command_error: Option<String> = None;
        for (command, params, label) in [
            ("D", vec!["0".to_string()], "下载配置阶段 0"),
            ("L", config_loader.format_for_download(), "写入寄存器列表"),
            ("D", vec!["1".to_string()], "下载配置阶段 1"),
        ] {
            if let Err(error) = manager.execute_rpc(command, &params).await {
                command_error = Some(format!("{label}失败: {error}"));
                break;
            }
        }

        if let Some(error) = command_error {
            Self::set_hardware_measurements(test_result, step, failed());
            return Ok(Some(finish(test_result, false, error)));
        }

        if test_result.compute_mode == FactoryComputeMode::App {
            let compute = item.and_then(|config| config.compute.as_ref());
            let spec = CollectionSpec::resolve(compute, test_name);
            frame_collector.lock().start(spec);
        }

        let started = manager
            .execute_rpc("S", &["0x40".to_string(), "0".to_string()])
            .await;
        if let Err(error) = started {
            if test_result.compute_mode == FactoryComputeMode::App {
                let _ = frame_collector.lock().finish();
            }
            Self::set_hardware_measurements(test_result, step, failed());
            return Ok(Some(finish(
                test_result,
                false,
                format!("启动 TEST1 失败: {error}"),
            )));
        }

        let compute = item.and_then(|config| config.compute.as_ref());
        let spec = CollectionSpec::resolve(compute, test_name);
        if test_result.compute_mode == FactoryComputeMode::App {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(spec.timeout_ms);
            while running.load(Ordering::SeqCst)
                && !frame_collector.lock().is_complete()
                && tokio::time::Instant::now() < deadline
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }

        // MCU 模式下结果由芯片侧计算，必须让 TEST1 跑满采集窗口再停。
        // 启动后立即停止会让 FG 返回空数组，从而把「没测到」误判成合格。
        if test_result.compute_mode == FactoryComputeMode::Mcu {
            let collect_ms = item
                .and_then(|config| config.compute.as_ref())
                .and_then(|compute| compute.timeout_ms)
                .unwrap_or(MCU_COLLECT_MS);
            Self::publish_progress_static(
                event_bus,
                step,
                FactoryTestStatus::Running,
                progress_start + 0.02,
                &format!("采集数据中 ({}ms)", collect_ms),
            );
            tokio::time::sleep(Duration::from_millis(collect_ms)).await;
        }

        let stop_result = manager
            .execute_rpc("S", &["0x40".to_string(), "1".to_string()])
            .await;

        if test_result.compute_mode == FactoryComputeMode::App {
            let collected = frame_collector.lock().finish();
            let complete = collected.frame_cnts.len()
                >= spec.skip_number.saturating_add(spec.min_number)
                && (!spec.is_continuous
                    || super::factory_compute::is_tail_continuous(
                        &collected.frame_cnts,
                        spec.min_number,
                    ));
            let measurements = if stop_result.is_ok() && running.load(Ordering::SeqCst) && complete
            {
                let compute_config = item
                    .and_then(|config| config.compute.as_ref())
                    .cloned()
                    .unwrap_or_default();
                let values = super::factory_compute::calculate_app_measurements(
                    test_name,
                    &collected,
                    chip.unwrap_or_default(),
                    &compute_config,
                );
                if values.len() >= channels {
                    values.into_iter().take(channels).collect()
                } else {
                    failed()
                }
            } else {
                failed()
            };
            let success = measurements
                .iter()
                .all(|measurement| measurement.computed_value.is_some());
            Self::set_hardware_measurements(test_result, step, measurements);
            return Ok(Some(finish(
                test_result,
                success,
                if success {
                    format!("{test_name} App 计算完成")
                } else {
                    format!("{test_name} App 采集或计算失败")
                },
            )));
        }

        if let Err(error) = stop_result {
            Self::set_hardware_measurements(test_result, step, failed());
            return Ok(Some(finish(
                test_result,
                false,
                format!("停止 TEST1 失败: {error}"),
            )));
        }

        tokio::time::sleep(Duration::from_millis(MCU_SETTLE_MS)).await;
        let measurements = match manager.execute_rpc("FG", &[format!("0x{mode:02X}")]).await {
            Ok(bytes) => {
                let outcome = resolve_mcu_hardware_result(Ok(bytes), channels);
                outcome.measurements
            }
            Err(_) => failed(),
        };
        // 空结果永远不能算合格：channels=0（由设备决定通道数）时
        // 过去的 `len() == channels` 会让「一条都没测到」判 PASS。
        let channels_ok = if channels == 0 {
            !measurements.is_empty()
        } else {
            measurements.len() == channels
        };
        let success = channels_ok
            && measurements
                .iter()
                .all(|measurement| measurement.device_value.is_some());
        Self::set_hardware_measurements(test_result, step, measurements);
        Ok(Some(finish(
            test_result,
            success,
            if success {
                format!("{test_name} MCU 测试完成")
            } else {
                format!("{test_name} MCU 结果失败")
            },
        )))
    }

    #[allow(dead_code)]
    async fn execute_base_noise_step(
        event_bus: &Arc<EventBus>,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行基底噪声测试: CMD_FACTORY_SET_MODE 0x04");

        let config_file = Self::find_config_file(config_dir, "base_noise")?
            .ok_or("未找到 base_noise 配置文件")?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.26,
            &format!("加载配置文件: {}", config_file.display()),
        );

        let config_loader = ConfigLoader::from_file(&config_file)?;
        let reg_values = config_loader.get_values();

        info!("[FactoryTest] 解析到 {} 个寄存器", reg_values.len());

        if reg_values.is_empty() {
            return Err("寄存器列表为空".to_string());
        }

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.28,
            "发送产测模式命令 FS 0x04",
        );

        manager
            .execute_rpc("FS", &["0x04".to_string()])
            .await
            .map_err(|e| format!("设置产测模式 0x04 失败: {}", e))?;

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.29,
            "下载配置 D 0",
        );

        manager
            .execute_rpc("D", &["0".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 0 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.30,
            &format!("写入寄存器列表 ({} 个)", reg_values.len()),
        );

        let params = config_loader.format_for_download();
        manager
            .execute_rpc("L", &params)
            .await
            .map_err(|e| format!("写入寄存器列表失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.31,
            "下载配置 D 1",
        );

        manager
            .execute_rpc("D", &["1".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 1 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.32,
            "启动 TEST1 功能",
        );

        manager
            .execute_rpc("S", &["0x40".to_string(), "0".to_string()])
            .await
            .map_err(|e| format!("启动 TEST1 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.35,
            "采集数据中 (3秒)",
        );

        thread::sleep(Duration::from_secs(3));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.38,
            "停止 TEST1 功能",
        );

        manager
            .execute_rpc("S", &["0x40".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("停止 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(1));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::BaseNoise,
            FactoryTestStatus::Running,
            0.39,
            "获取底噪结果 FG 0x04",
        );

        let result = manager
            .execute_rpc("FG", &["0x04".to_string()])
            .await
            .map_err(|e| format!("获取产测模式 0x04 结果失败: {}", e))?;

        let base_noise: Vec<u16> = result
            .chunks(2)
            .map(|chunk| {
                if chunk.len() == 2 {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else if chunk.len() == 1 {
                    chunk[0] as u16
                } else {
                    0
                }
            })
            .collect();

        test_result.base_noise = Self::device_measurements(&base_noise);
        info!("[FactoryTest] 底噪数据: {:?}", base_noise);

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::BaseNoise,
            success: true,
            message: format!("底噪测试完成, {} 个通道", base_noise.len()),
            data: Self::step_data(&base_noise),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    #[allow(dead_code)]
    async fn execute_ppg_noise_step(
        event_bus: &Arc<EventBus>,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行 PPG 噪声测试: CMD_FACTORY_SET_MODE 0x08");

        let config_file =
            Self::find_config_file(config_dir, "ppg_noise")?.ok_or("未找到 ppg_noise 配置文件")?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::PpgNoise,
            FactoryTestStatus::Running,
            0.42,
            &format!("加载配置文件: {}", config_file.display()),
        );

        let config_loader = ConfigLoader::from_file(&config_file)?;
        let reg_values = config_loader.get_values();

        info!("[FactoryTest] 解析到 {} 个寄存器", reg_values.len());

        if reg_values.is_empty() {
            return Err("寄存器列表为空".to_string());
        }

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::PpgNoise,
            FactoryTestStatus::Running,
            0.44,
            "发送产测模式命令 FS 0x08",
        );

        manager
            .execute_rpc("FS", &["0x08".to_string()])
            .await
            .map_err(|e| format!("设置产测模式 0x08 失败: {}", e))?;

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::PpgNoise,
            FactoryTestStatus::Running,
            0.45,
            "下载配置并写入寄存器",
        );

        manager
            .execute_rpc("D", &["0".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 0 失败: {}", e))?;

        let params = config_loader.format_for_download();
        manager
            .execute_rpc("L", &params)
            .await
            .map_err(|e| format!("写入寄存器列表失败: {}", e))?;

        manager
            .execute_rpc("D", &["1".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 1 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::PpgNoise,
            FactoryTestStatus::Running,
            0.48,
            "启动 TEST1 并采集数据 (3秒)",
        );

        manager
            .execute_rpc("S", &["0x40".to_string(), "0".to_string()])
            .await
            .map_err(|e| format!("启动 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(3));

        manager
            .execute_rpc("S", &["0x40".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("停止 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(1));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::PpgNoise,
            FactoryTestStatus::Running,
            0.53,
            "获取 PPG 噪声结果 FG 0x08",
        );

        let result = manager
            .execute_rpc("FG", &["0x08".to_string()])
            .await
            .map_err(|e| format!("获取产测模式 0x08 结果失败: {}", e))?;

        let ppg_noise: Vec<u16> = result
            .chunks(2)
            .map(|chunk| {
                if chunk.len() == 2 {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else if chunk.len() == 1 {
                    chunk[0] as u16
                } else {
                    0
                }
            })
            .collect();

        test_result.ppg_noise = Self::device_measurements(&ppg_noise);
        info!("[FactoryTest] PPG 噪声数据: {:?}", ppg_noise);

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::PpgNoise,
            success: true,
            message: format!("PPG 噪声测试完成, {} 个通道", ppg_noise.len()),
            data: Self::step_data(&ppg_noise),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    #[allow(dead_code)]
    async fn execute_lpctr_step(
        event_bus: &Arc<EventBus>,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行 LPCTR 测试: CMD_FACTORY_SET_MODE 0x10");

        let config_file =
            Self::find_config_file(config_dir, "lpctr")?.ok_or("未找到 lpctr 配置文件")?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lpctr,
            FactoryTestStatus::Running,
            0.58,
            &format!("加载配置文件: {}", config_file.display()),
        );

        let config_loader = ConfigLoader::from_file(&config_file)?;
        let reg_values = config_loader.get_values();

        info!("[FactoryTest] 解析到 {} 个寄存器", reg_values.len());

        if reg_values.is_empty() {
            return Err("寄存器列表为空".to_string());
        }

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lpctr,
            FactoryTestStatus::Running,
            0.60,
            "发送产测模式命令 FS 0x10",
        );

        manager
            .execute_rpc("FS", &["0x10".to_string()])
            .await
            .map_err(|e| format!("设置产测模式 0x10 失败: {}", e))?;

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lpctr,
            FactoryTestStatus::Running,
            0.62,
            "下载配置并写入寄存器",
        );

        manager
            .execute_rpc("D", &["0".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 0 失败: {}", e))?;

        let params = config_loader.format_for_download();
        manager
            .execute_rpc("L", &params)
            .await
            .map_err(|e| format!("写入寄存器列表失败: {}", e))?;

        manager
            .execute_rpc("D", &["1".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 1 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lpctr,
            FactoryTestStatus::Running,
            0.65,
            "启动 TEST1 并采集数据 (3秒)",
        );

        manager
            .execute_rpc("S", &["0x40".to_string(), "0".to_string()])
            .await
            .map_err(|e| format!("启动 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(3));

        manager
            .execute_rpc("S", &["0x40".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("停止 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(1));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lpctr,
            FactoryTestStatus::Running,
            0.68,
            "获取 LPCTR 结果 FG 0x10",
        );

        let result = manager
            .execute_rpc("FG", &["0x10".to_string()])
            .await
            .map_err(|e| format!("获取产测模式 0x10 结果失败: {}", e))?;

        let lpctr: Vec<u16> = result
            .chunks(2)
            .map(|chunk| {
                if chunk.len() == 2 {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else if chunk.len() == 1 {
                    chunk[0] as u16
                } else {
                    0
                }
            })
            .collect();

        test_result.lpctr = Self::device_measurements(&lpctr);
        info!("[FactoryTest] LPCTR 数据: {:?}", lpctr);

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::Lpctr,
            success: true,
            message: format!("LPCTR 测试完成, {} 个通道", lpctr.len()),
            data: Self::step_data(&lpctr),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    #[allow(dead_code)]
    async fn execute_lplctr_step(
        event_bus: &Arc<EventBus>,
        config_dir: &Path,
        test_result: &mut FactoryTestResult,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行 LPLCTR 测试: CMD_FACTORY_SET_MODE 0x20");

        let config_file =
            Self::find_config_file(config_dir, "lplctr")?.ok_or("未找到 lplctr 配置文件")?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.78,
            &format!("加载配置文件: {}", config_file.display()),
        );

        let config_loader = ConfigLoader::from_file(&config_file)?;
        let reg_values = config_loader.get_values();

        info!("[FactoryTest] 解析到 {} 个寄存器", reg_values.len());

        if reg_values.is_empty() {
            return Err("寄存器列表为空".to_string());
        }

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.80,
            "发送产测模式命令 FS 0x20",
        );

        manager
            .execute_rpc("FS", &["0x20".to_string()])
            .await
            .map_err(|e| format!("设置产测模式 0x20 失败: {}", e))?;

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.82,
            "下载配置并写入寄存器",
        );

        manager
            .execute_rpc("D", &["0".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 0 失败: {}", e))?;

        let params = config_loader.format_for_download();
        manager
            .execute_rpc("L", &params)
            .await
            .map_err(|e| format!("写入寄存器列表失败: {}", e))?;

        manager
            .execute_rpc("D", &["1".to_string()])
            .await
            .map_err(|e| format!("下载配置阶段 1 失败: {}", e))?;

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.85,
            "启动 TEST1 并采集数据 (3秒)",
        );

        manager
            .execute_rpc("S", &["0x40".to_string(), "0".to_string()])
            .await
            .map_err(|e| format!("启动 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(3));

        manager
            .execute_rpc("S", &["0x40".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("停止 TEST1 失败: {}", e))?;

        thread::sleep(Duration::from_secs(1));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Lplctr,
            FactoryTestStatus::Running,
            0.88,
            "获取 LPLCTR 结果 FG 0x20",
        );

        let result = manager
            .execute_rpc("FG", &["0x20".to_string()])
            .await
            .map_err(|e| format!("获取产测模式 0x20 结果失败: {}", e))?;

        let lplctr: Vec<u16> = result
            .chunks(2)
            .map(|chunk| {
                if chunk.len() == 2 {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else if chunk.len() == 1 {
                    chunk[0] as u16
                } else {
                    0
                }
            })
            .collect();

        test_result.lplctr = Self::device_measurements(&lplctr);
        info!("[FactoryTest] LPLCTR 数据: {:?}", lplctr);

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::Lplctr,
            success: true,
            message: format!("LPLCTR 测试完成, {} 个通道", lplctr.len()),
            data: Self::step_data(&lplctr),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    async fn execute_cleanup_step(
        event_bus: &Arc<EventBus>,
        manager: &Gh3036Manager,
    ) -> Result<Option<FactoryTestStepResult>, String> {
        info!("[FactoryTest] 执行清理步骤: 切换工作模式回 0");

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Cleanup,
            FactoryTestStatus::Running,
            0.92,
            "关闭全部功能",
        );

        manager
            .execute_rpc("S", &["0x0".to_string(), "1".to_string()])
            .await
            .map_err(|e| format!("关闭功能失败: {}", e))?;

        thread::sleep(Duration::from_millis(100));

        Self::publish_progress_static(
            event_bus,
            FactoryTestStep::Cleanup,
            FactoryTestStatus::Running,
            0.94,
            "切换工作模式为 0",
        );

        manager
            .execute_rpc("M", &["0".to_string()])
            .await
            .map_err(|e| format!("设置工作模式失败: {}", e))?;

        info!("[FactoryTest] 工作模式已切换回 0");

        Ok(Some(FactoryTestStepResult {
            step: FactoryTestStep::Cleanup,
            success: true,
            message: "清理步骤完成".to_string(),
            data: Vec::new(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }))
    }

    /// 产测结果 CSV 的落盘路径（与 [`Self::save_result_to_csv`] 保持一致）。
    ///
    /// 规则（计划 G1-S4）：
    /// - 目录跟随用户配置的 CSV 输出根目录：`<output_dir>/factory/`
    /// - 文件名带芯片段：`factory_<chip>_<project>_<YYYY-MM-DD>.csv`
    ///
    /// 芯片段是必需的：两个芯片的 `project` 可能同名（都叫 `EVT_P1`），
    /// 没有芯片段会把两套列结构的产测结果追加进同一个文件。
    pub fn result_csv_path_with_root(
        chip: &str,
        project_name: &str,
        root: &std::path::Path,
    ) -> std::path::PathBuf {
        let today = Local::now().format("%Y-%m-%d").to_string();
        root.join("factory")
            .join(format!("factory_{}_{}_{}.csv", chip, project_name, today))
    }

    /// 兼容旧调用：使用当前 CSV 配置的根目录 + `gh3036` 芯片段。
    pub fn csv_path_for_project(project_name: &str) -> Result<std::path::PathBuf, String> {
        let root = Self::csv_root();
        Ok(Self::result_csv_path_with_root(
            GH3036_CHIP_ID,
            project_name,
            &root,
        ))
    }

    /// 产测结果所在的 CSV 根目录，与数据 CSV 共用同一份配置。
    ///
    /// `output_dir` 为空时回落到 `<exe>/data`（与 CSV 数据文件的默认值一致）。
    fn csv_root() -> std::path::PathBuf {
        let configured = super::csv_output_root();
        let trimmed = configured.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()))
            .map(|dir| dir.join("data"))
            .unwrap_or_else(|| std::path::PathBuf::from("data"))
    }

    /// 旧版（无芯片段）的结果路径，仅用于读取回落。
    fn legacy_result_csv_path(project_name: &str) -> std::path::PathBuf {
        let today = Local::now().format("%Y-%m-%d").to_string();
        std::env::current_exe()
            .ok()
            .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("data")
            .join("factory")
            .join(format!("factory_{}_{}.csv", project_name, today))
    }

    /// 最近一次产测结果的 CSV 路径；无结果时为 `None`。
    ///
    /// 新路径不存在时会回落到旧路径（只读），升级前的历史结果仍可被找到。
    pub fn result_csv_path(&self) -> Option<std::path::PathBuf> {
        let project = {
            let guard = self.result.lock();
            let result = guard.as_ref()?;
            if result.project_name.is_empty() {
                "unknown".to_string()
            } else {
                result.project_name.clone()
            }
        };
        let current = Self::csv_path_for_project(&project).ok()?;
        if current.exists() {
            return Some(current);
        }
        let legacy = Self::legacy_result_csv_path(&project);
        if legacy.exists() {
            warn!(
                "[FactoryTest] 结果文件不在新路径，回落读取旧路径: {}",
                legacy.display()
            );
            return Some(legacy);
        }
        Some(current)
    }

    fn save_result_to_csv(result: &FactoryTestResult, project_name: &str) -> Result<(), String> {
        let file_path = Self::csv_path_for_project(project_name)?;        if let Some(parent) = file_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {}", e))?;
        }

        let file_exists = file_path.exists();

        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file_path)
            .map_err(|e| format!("打开文件失败: {}", e))?;

        let mut writer = csv::WriterBuilder::new()
            .has_headers(!file_exists)
            .from_writer(file);

        if !file_exists {
            let headers = Self::generate_csv_headers();
            writer
                .write_record(&headers)
                .map_err(|e| format!("写入文件头失败: {}", e))?;
        }

        let row = Self::build_csv_row(result);
        writer
            .write_record(&row)
            .map_err(|e| format!("写入数据失败: {}", e))?;

        writer.flush().map_err(|e| format!("刷新文件失败: {}", e))?;

        info!("[FactoryTest] 结果已保存到: {}", file_path.display());

        Ok(())
    }

    fn generate_csv_headers() -> Vec<String> {
        // S2：表头由通用层 `factory::result_csv` 单点维护，GH3220 与本芯片共用同一份，
        // 保证两芯片结果 CSV 列完全一致。
        crate::factory::result_csv::headers()
    }

    fn build_csv_row(result: &FactoryTestResult) -> Vec<String> {
        crate::factory::result_csv::build_row(
            result.timestamp,
            &result.overall_result,
            &result.error_code,
            &result.device_info,
            &crate::factory::result_csv::FactoryResultColumns {
                chip_init_status: result.chip_init_status,
                uuid: result.uuid.clone(),
                compute_mode: result.compute_mode,
                base_noise: result.base_noise.clone(),
                ppg_noise: result.ppg_noise.clone(),
                lpctr: result.lpctr.clone(),
                lplctr: result.lplctr.clone(),
            },
        )
    }

    /// S2 的等价性基准：保留改动前 `build_csv_row` 的原始实现，
    /// 由 `csv_row_matches_legacy_implementation` 逐列比对，确保上提到
    /// `factory::result_csv` 后 GH3036 的产测 CSV **逐字节不变**。
    #[cfg(test)]
    fn build_csv_row_legacy(result: &FactoryTestResult) -> Vec<String> {
        let datetime = chrono::DateTime::from_timestamp_millis(result.timestamp as i64)
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();

        let uuid_str = result
            .uuid
            .iter()
            .map(|b| format!("{:02X}", b))
            .collect::<Vec<_>>()
            .join("");

        let base_noise = Self::pad_channels(&result.base_noise, 4);
        let ppg_noise = Self::pad_channels(&result.ppg_noise, 32);
        let lpctr = Self::pad_channels(&result.lpctr, 32);
        let lplctr = Self::pad_channels(&result.lplctr, 32);

        let mut row = vec![
            result.timestamp.to_string(),
            datetime,
            result.overall_result.clone(),
            result.error_code.clone(),
            result.device_info.clone(),
            result.chip_init_status.to_string(),
            match result.compute_mode {
                FactoryComputeMode::Mcu => "mcu".to_string(),
                FactoryComputeMode::App => "app".to_string(),
            },
            uuid_str,
        ];

        row.extend(base_noise);

        for i in 0..32 {
            row.push(ppg_noise[i].clone());
            row.push(lpctr[i].clone());
            row.push(lplctr[i].clone());
        }

        row
    }

    #[allow(dead_code)]
    fn device_measurements(values: &[u16]) -> Vec<ChannelMeasurement> {
        values
            .iter()
            .copied()
            .map(|device_value| ChannelMeasurement {
                computed_value: None,
                device_value: Some(device_value),
            })
            .collect()
    }

    #[allow(dead_code)]
    fn step_data(values: &[u16]) -> Vec<Option<f64>> {
        values.iter().copied().map(f64::from).map(Some).collect()
    }

    #[cfg(test)]
    fn pad_channels(data: &[ChannelMeasurement], max_count: usize) -> Vec<String> {
        crate::factory::result_csv::pad_channels(data, max_count)
    }

    fn publish_progress(
        &self,
        step: FactoryTestStep,
        status: FactoryTestStatus,
        progress: f32,
        message: &str,
    ) {
        Self::publish_progress_static(&self.event_bus, step, status, progress, message);
    }

    fn set_state(
        status_state: &Arc<Mutex<FactoryTestStatus>>,
        current_step_state: &Arc<Mutex<FactoryTestStep>>,
        status: FactoryTestStatus,
        step: FactoryTestStep,
    ) {
        *status_state.lock() = status;
        *current_step_state.lock() = step;
    }

    fn publish_progress_static(
        event_bus: &Arc<EventBus>,
        step: FactoryTestStep,
        status: FactoryTestStatus,
        progress: f32,
        message: &str,
    ) {
        let event = FactoryTestProgressEvent {
            current_step: step,
            status,
            step_result: None,
            progress,
            message: message.to_string(),
        };

        event_bus.publish_msgpack("gh3036:factory_test_progress", &event);

        info!(
            "[FactoryTest] 进度: step={:?}, status={:?}, progress={:.2}%, message={}",
            step,
            status,
            progress * 100.0,
            message
        );
    }

    fn publish_step_result_static(
        event_bus: &Arc<EventBus>,
        status: FactoryTestStatus,
        progress: f32,
        step_result: FactoryTestStepResult,
    ) {
        let event = FactoryTestProgressEvent {
            current_step: step_result.step,
            status,
            message: step_result.message.clone(),
            step_result: Some(step_result),
            progress,
        };

        event_bus.publish_msgpack("gh3036:factory_test_progress", &event);
    }
}

impl Drop for FactoryTestManager {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);

        let mut handle = self.thread_handle.lock();
        if let Some(thread) = handle.take() {
            let _ = thread.join();
        }

        self.reset_frame_collection();
    }
}

#[cfg(test)]
mod tests {
    use super::super::threshold_config::{GlobalConfig, TestsConfig};
    use super::*;

    /// 计划 G1-S4：结果 CSV 路径必须带芯片段
    #[test]
    fn factory_result_path_includes_chip_segment() {
        let root = std::path::Path::new("D:/ComBridge/data");
        let path = FactoryTestManager::result_csv_path_with_root("gh3036", "EVT_P1", root);
        let name = path.file_name().unwrap().to_string_lossy().to_string();

        assert!(name.starts_with("factory_gh3036_EVT_P1_"), "实际: {name}");
        assert!(name.ends_with(".csv"), "实际: {name}");
        assert_eq!(path.parent().unwrap(), root.join("factory"));
    }

    /// 同 project、不同 chip 不能落到同一文件（否则两套列结构会串在一起）
    #[test]
    fn different_chips_do_not_share_result_file() {
        let root = std::path::Path::new("D:/ComBridge/data");
        let gh3036 = FactoryTestManager::result_csv_path_with_root("gh3036", "EVT_P1", root);
        let gh3220 = FactoryTestManager::result_csv_path_with_root("gh3220", "EVT_P1", root);
        assert_ne!(gh3036, gh3220);
    }

    fn item(enabled: bool) -> TestItemConfig {
        TestItemConfig {
            enabled,
            description: None,
            unit: None,
            mode: Some(4),
            channels: Some(1),
            compute: None,
            global_threshold: None,
            channel_rules: None,
        }
    }

    #[test]
    fn csv_prefers_computed_device_then_empty() {
        assert_eq!(
            crate::factory::result_csv::csv_measurement(&ChannelMeasurement {
                computed_value: Some(1.25),
                device_value: Some(9),
            }),
            "1.25"
        );
        assert_eq!(
            crate::factory::result_csv::csv_measurement(&ChannelMeasurement {
                computed_value: None,
                device_value: Some(9),
            }),
            "9"
        );
        assert_eq!(
            crate::factory::result_csv::csv_measurement(&ChannelMeasurement::failed()),
            ""
        );
    }

    #[test]
    fn csv_headers_include_compute_mode_after_chip_init_status() {
        let headers = FactoryTestManager::generate_csv_headers();
        assert_eq!(headers[5], "chip_init_status");
        assert_eq!(headers[6], "compute_mode");
        assert_eq!(headers[7], "uuid");
    }

    /// S2 等价性锁定：上提到 `factory::result_csv` 后，GH3036 的行输出必须
    /// 与改动前的本地实现**逐列相同**（含空值、NaN、交错顺序、mcu/app 写法）。
    #[test]
    fn csv_row_matches_legacy_implementation() {
        fn sample(
            compute_mode: FactoryComputeMode,
            with_nan: bool,
            short: bool,
        ) -> FactoryTestResult {
            let base: Vec<ChannelMeasurement> = (0..4u16)
                .map(|i| ChannelMeasurement::from_device(i + 10))
                .collect();
            let wide = |offset: u16| -> Vec<ChannelMeasurement> {
                let n = if short { 3 } else { 32 };
                (0..n)
                    .map(|i| ChannelMeasurement::from_device(offset + i))
                    .collect()
            };
            let mut ppg = wide(100);
            if with_nan {
                ppg[0] = ChannelMeasurement {
                    computed_value: Some(f64::NAN),
                    device_value: Some(7),
                };
                ppg[1] = ChannelMeasurement {
                    computed_value: Some(12.5),
                    device_value: Some(1),
                };
                ppg[2] = ChannelMeasurement::failed();
            }
            FactoryTestResult {
                chip_init_status: 1,
                uuid: vec![0xDE, 0xAD, 0xBE, 0xEF],
                compute_mode,
                base_noise: base,
                ppg_noise: ppg,
                lpctr: wide(200),
                lplctr: wide(300),
                overall_result: "PASS".to_string(),
                timestamp: 1_700_000_000_000,
                device_info: "GH3036|fw=1.2.3".to_string(),
                error_code: String::new(),
                project_name: "EVT_P1".to_string(),
            }
        }

        for mode in [FactoryComputeMode::Mcu, FactoryComputeMode::App] {
            for with_nan in [false, true] {
                for short in [false, true] {
                    let result = sample(mode, with_nan, short);
                    assert_eq!(
                        FactoryTestManager::build_csv_row(&result),
                        FactoryTestManager::build_csv_row_legacy(&result),
                        "mode={mode:?} nan={with_nan} short={short}"
                    );
                }
            }
        }
    }

    #[test]
    fn hardware_command_order_is_mode_specific_and_stable() {
        assert_eq!(
            FactoryTestManager::hardware_test_command_order(FactoryComputeMode::Mcu, 0x04),
            ["FS 0x04", "D 0", "L", "D 1", "S 0x40 0", "S 0x40 1", "FG 0x04"]
        );
        assert_eq!(
            FactoryTestManager::hardware_test_command_order(FactoryComputeMode::App, 0x04),
            ["D 0", "L", "D 1", "S 0x40 0", "S 0x40 1"]
        );
    }

    fn config(fail_action: FailAction) -> FactoryThresholdConfig {
        FactoryThresholdConfig {
            project: "GH3036".to_string(),
            version: "1.0".to_string(),
            description: None,
            chip: None,
            global: Some(GlobalConfig {
                fail_action,
                ..GlobalConfig::default()
            }),
            compute_mode: None,
            tests: TestsConfig {
                chip_init: None,
                chip_uid: None,
                base_noise: Some(item(false)),
                ppg_noise: Some(item(true)),
                lpctr: Some(item(true)),
                lplctr: Some(item(false)),
            },
        }
    }

    #[test]
    fn disabled_steps_and_environment_switch_are_skipped() {
        let config = Some(config(FailAction::Stop));

        assert!(!FactoryTestManager::should_execute_step(
            &config,
            FactoryTestStep::BaseNoise
        ));
        assert!(FactoryTestManager::should_execute_step(
            &config,
            FactoryTestStep::PpgNoise
        ));
        assert!(!FactoryTestManager::should_execute_step(
            &config,
            FactoryTestStep::EnvironmentSwitch
        ));
        assert!(!FactoryTestManager::should_execute_step(
            &config,
            FactoryTestStep::Lplctr
        ));
    }

    #[test]
    fn missing_threshold_config_preserves_all_steps() {
        assert!(FactoryTestManager::should_execute_step(
            &None,
            FactoryTestStep::BaseNoise
        ));
        assert!(FactoryTestManager::should_execute_step(
            &None,
            FactoryTestStep::EnvironmentSwitch
        ));
    }

    #[test]
    fn disabled_items_are_present_in_initial_evaluation() {
        let config = config(FailAction::Continue);

        let result = FactoryTestManager::initial_evaluation_result(&config);

        assert_eq!(result.test_results.len(), 2);
        assert!(result.test_results.iter().all(|item| !item.enabled));
        assert!(result.overall_pass);
    }

    #[test]
    fn stop_policy_stops_only_after_threshold_failure() {
        assert!(FactoryTestManager::should_stop_after_threshold_failure(
            FailAction::Stop,
            false
        ));
        assert!(!FactoryTestManager::should_stop_after_threshold_failure(
            FailAction::Stop,
            true
        ));
    }

    #[test]
    fn continue_policy_keeps_running_after_threshold_failure() {
        assert!(!FactoryTestManager::should_stop_after_threshold_failure(
            FailAction::Continue,
            false
        ));
    }

    #[test]
    fn append_failure_reason_preserves_first_reason_and_appends_later_reason() {
        let mut failure_reason = Some("首个失败原因".to_string());

        FactoryTestManager::append_failure_reason(&mut failure_reason, "后续失败原因");

        assert_eq!(
            failure_reason.as_deref(),
            Some("首个失败原因；后续失败原因")
        );
    }
}
