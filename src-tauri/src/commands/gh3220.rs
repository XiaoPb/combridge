//! GH3220 UProtocol 的 Tauri 命令。

use tauri::State;

use crate::error::ErrorResponse;
use crate::gh3220::{
    Gh3220CaptureConfig, Gh3220CaptureStatus, Gh3220DebugStatus, Gh3220DeviceInfo, Gh3220Error,
    Gh3220LinkConfig, Gh3220ManagerRef, Gh3220Stats, Gh3220Status,
};
use crate::state::{Gh3220Preferences, StatePersistenceRef};

fn map_err(error: Gh3220Error) -> ErrorResponse {
    error.into_combridge().to_error_response()
}

#[tauri::command]
pub async fn gh3220_connect(
    config: Gh3220LinkConfig,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220Status, ErrorResponse> {
    manager.inner().connect(config).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_disconnect(manager: State<'_, Gh3220ManagerRef>) -> Result<(), ErrorResponse> {
    manager.inner().disconnect().await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_get_status(
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220Status, ErrorResponse> {
    Ok(manager.inner().status())
}

#[tauri::command]
pub async fn gh3220_get_device_info(
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220DeviceInfo, ErrorResponse> {
    manager.inner().device_info().await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_set_work_mode(
    mode: u8,
    func_mask: u32,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager
        .inner()
        .set_work_mode(mode, func_mask)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_start(
    func_mask: u32,
    slot_en: u8,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager
        .inner()
        .start(func_mask, slot_en)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_stop(
    func_mask: u32,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager.inner().stop(func_mask).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_switch_slot_func(
    slot: u8,
    extra: u8,
    func_mask: u32,
    on: bool,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager
        .inner()
        .switch_slot_func(slot, extra, func_mask, on)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_reg_read(
    addr: u16,
    count: u8,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Vec<u16>, ErrorResponse> {
    manager.inner().reg_read(addr, count).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_reg_write(
    addr: u16,
    values: Vec<u16>,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<(), ErrorResponse> {
    manager
        .inner()
        .reg_write(addr, &values)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_load_reg_list(
    file_path: String,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager
        .inner()
        .load_reg_list(&file_path)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_chip_ctrl(
    action: String,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager.inner().chip_ctrl(&action).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_set_fifo_thr(
    value: u16,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager.inner().set_fifo_thr(value).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_set_report_event(
    mask: u16,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<u8, ErrorResponse> {
    manager
        .inner()
        .set_report_event(mask)
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_debug_status(
    kind: String,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220DebugStatus, ErrorResponse> {
    manager.inner().debug_status(&kind).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_package_test(
    hex: String,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Vec<u8>, ErrorResponse> {
    manager.inner().package_test(&hex).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_send_raw(
    hex: String,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<(), ErrorResponse> {
    manager.inner().send_raw(&hex).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_capture_start(
    config: Gh3220CaptureConfig,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<(), ErrorResponse> {
    manager.inner().capture_start(config).await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_capture_stop(
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<(), ErrorResponse> {
    manager.inner().capture_stop().await.map_err(map_err)
}

#[tauri::command]
pub async fn gh3220_get_capture_status(
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220CaptureStatus, ErrorResponse> {
    Ok(manager.inner().capture_status())
}

#[tauri::command]
pub async fn gh3220_get_stats(
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<Gh3220Stats, ErrorResponse> {
    Ok(manager.inner().stats())
}

#[tauri::command]
pub async fn gh3220_clear_stats(manager: State<'_, Gh3220ManagerRef>) -> Result<(), ErrorResponse> {
    manager.inner().clear_stats();
    Ok(())
}

#[tauri::command]
pub async fn gh3220_get_preferences(
    persistence: State<'_, StatePersistenceRef>,
) -> Result<Gh3220Preferences, ErrorResponse> {
    let persistence = persistence.inner().read().await;
    let prefs = persistence
        .load_preferences()
        .await
        .map_err(|e| e.to_error_response())?;
    Ok(prefs.gh3220)
}

#[tauri::command]
pub async fn gh3220_update_preferences(
    prefs: Gh3220Preferences,
    manager: State<'_, Gh3220ManagerRef>,
    persistence: State<'_, StatePersistenceRef>,
) -> Result<(), ErrorResponse> {
    {
        let persistence = persistence.inner().write().await;
        let mut all = persistence
            .load_preferences()
            .await
            .map_err(|e| e.to_error_response())?;
        all.gh3220 = prefs.clone();
        persistence
            .save_preferences(&all)
            .await
            .map_err(|e| e.to_error_response())?;
    }

    manager
        .inner()
        .set_csv_config(prefs.to_csv_config())
        .map_err(|e| e.into_combridge().to_error_response())?;
    manager
        .inner()
        .set_debug_tcp_enabled(prefs.debug_tcp.enabled);
    Ok(())
}

// ---------------------------------------------------------------------------
// §6.6 方案 B：把协议命令号 / 版本类型以目录形式暴露给前端与 MCP。
// 只读、无副作用，前端拉取失败时回退到常量层目录（见 gh3220BackendCatalog.ts）。
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220NamedValueDto {
    pub key: &'static str,
    pub value: u8,
    pub name_zh: &'static str,
    pub name_en: &'static str,
}

#[tauri::command]
pub async fn gh3220_get_version_types() -> Vec<Gh3220NamedValueDto> {
    use gh_uprotocol::ver_type as v;
    vec![
        Gh3220NamedValueDto { key: "fw", value: v::FW, name_zh: "固件版本", name_en: "Firmware" },
        Gh3220NamedValueDto { key: "demo", value: v::DEMO, name_zh: "Demo 版本", name_en: "Demo" },
        Gh3220NamedValueDto { key: "virtual_reg", value: v::VIRTUAL_REG, name_zh: "虚拟寄存器版本", name_en: "Virtual register" },
        Gh3220NamedValueDto { key: "bootloader", value: v::BOOTLOADER, name_zh: "Bootloader 版本", name_en: "Bootloader" },
        Gh3220NamedValueDto { key: "protocol", value: v::PROTOCOL, name_zh: "协议版本", name_en: "Protocol" },
        Gh3220NamedValueDto { key: "func_support", value: v::FUNC_SUPPORT, name_zh: "功能支持版本", name_en: "Function support" },
        Gh3220NamedValueDto { key: "drv", value: v::DRV, name_zh: "驱动版本", name_en: "Driver" },
        Gh3220NamedValueDto { key: "chip", value: v::CHIP, name_zh: "芯片版本", name_en: "Chip" },
        Gh3220NamedValueDto { key: "algo", value: v::ALGO, name_zh: "算法版本", name_en: "Algorithm" },
    ]
}

/// 单读某一类版本（计划 G2-S2：版本页的「单项刷新」入口）。
#[tauri::command]
pub async fn gh3220_read_version(
    ver_type: u8,
    manager: State<'_, Gh3220ManagerRef>,
) -> Result<String, ErrorResponse> {
    manager
        .inner()
        .read_version(ver_type)
        .await
        .map_err(|e| crate::error::ComBridgeError::protocol(e.to_string()).to_error_response())
}

// ---------------------------------------------------------------------------
// 产测（S5：配置与结果格式对齐 GH3036）
// ---------------------------------------------------------------------------

use std::path::PathBuf;
use std::sync::Arc;

use crate::gh3220::factory::{
    Gh3220FactoryDriver, Gh3220FactoryProgress, Gh3220FactoryResult, Gh3220ValidateReport,
};

type Gh3220FactoryRef = Arc<Gh3220FactoryDriver>;

/// 校验产测配置（卡控 YAML + 每个测项能否在配置目录里找到 ini），不触达设备
#[tauri::command]
pub async fn gh3220_factory_test_validate_config(
    config_path: String,
    config_dir: Option<String>,
) -> Result<Gh3220ValidateReport, ErrorResponse> {
    let dir = config_dir.map(PathBuf::from);
    Ok(Gh3220FactoryDriver::validate(
        std::path::Path::new(&config_path),
        dir.as_deref(),
    ))
}

/// 解析单个 ini 并返回摘要（预览用，只读）
#[tauri::command]
pub async fn gh3220_parse_ini(path: String) -> Result<Gh3220ValidateReport, ErrorResponse> {
    let text = std::fs::read_to_string(&path).map_err(|e| {
        crate::error::ComBridgeError::io(format!("读取 ini 失败: {e}")).to_error_response()
    })?;
    let ini = crate::factory::ini::GhIniConfig::parse(&text).map_err(|e| {
        crate::error::ComBridgeError::config(format!("ini 解析失败: {e}")).to_error_response()
    })?;

    Ok(Gh3220ValidateReport {
        project: Some(ini.product_summary()),
        total_tests: 0,
        enabled_tests: 0,
        resolved_files: ini
            .tables
            .iter()
            .map(|t| format!("[{}] {} 条", t.name, t.regs.len()))
            .collect(),
        errors: ini.cross_check(),
        compute_mode: crate::factory::measurement::FactoryComputeMode::App,
    })
}

/// 启动一轮产测（异步阻塞在命令内，前端通过 status 轮询进度）
///
/// `config_dir` 是测试配置目录（内含四份 ini）。`compute_mode=mcu` 时不需要，
/// 前端传空串即可；`app` 模式必填。
#[tauri::command]
pub async fn gh3220_factory_test_start(
    config_path: String,
    config_dir: String,
    factory: State<'_, Gh3220FactoryRef>,
) -> Result<Gh3220FactoryResult, ErrorResponse> {
    let text = std::fs::read_to_string(&config_path).map_err(|e| {
        crate::error::ComBridgeError::io(format!("读取产测配置失败: {e}")).to_error_response()
    })?;
    let config = crate::gh3036::threshold_config::FactoryThresholdConfig::from_yaml(&text)
        .map_err(|e| crate::error::ComBridgeError::config(e).to_error_response())?;

    // 前置校验：结构 + 配置文件能否找到。
    // 空目录按「未指定」处理：mcu 模式不读 ini，validate 里不会因此报错。
    let config_dir = if config_dir.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(&config_dir))
    };

    let report =
        Gh3220FactoryDriver::validate(std::path::Path::new(&config_path), config_dir.as_deref());
    if !report.errors.is_empty() {
        return Err(crate::error::ComBridgeError::config(format!(
            "产测配置校验失败: {}",
            report.errors.join("; ")
        ))
        .to_error_response());
    }

    Ok(factory
        .inner()
        .run(config, config_dir.unwrap_or_default())
        .await)
}

/// 请求中止当前产测（在下一次采集轮询时生效）
#[tauri::command]
pub async fn gh3220_factory_test_stop(
    factory: State<'_, Gh3220FactoryRef>,
) -> Result<(), ErrorResponse> {
    factory.inner().request_stop();
    Ok(())
}

/// 确认已切换测试环境，继续执行（对应 GH3036 的 environment_switch 等待点）
#[tauri::command]
pub async fn gh3220_factory_test_continue(
    factory: State<'_, Gh3220FactoryRef>,
) -> Result<(), ErrorResponse> {
    factory.inner().confirm_environment_switch();
    Ok(())
}

#[tauri::command]
pub async fn gh3220_factory_test_status(
    factory: State<'_, Gh3220FactoryRef>,
) -> Result<Gh3220FactoryProgress, ErrorResponse> {
    Ok(factory.inner().status())
}

#[tauri::command]
pub async fn gh3220_factory_test_get_result(
    factory: State<'_, Gh3220FactoryRef>,
) -> Result<Option<Gh3220FactoryResult>, ErrorResponse> {
    Ok(factory.inner().result())
}

// ---------------------------------------------------------------------------
// 产测配置获取（运行时下载，见 `factory::config_fetch`）
// ---------------------------------------------------------------------------

/// 本地是否已有该配置文件
#[tauri::command]
pub async fn gh3220_factory_config_available(name: String) -> bool {
    crate::factory::is_config_available(&name)
}

/// 确保配置文件在本地可用：本地有则直接返回路径，否则从仓库下载。
///
/// 返回落盘后的绝对路径，前端可直接用它调用 `factory_test_start`。
#[tauri::command]
pub async fn gh3220_factory_config_fetch(name: String) -> Result<String, ErrorResponse> {
    let fetcher = crate::factory::FactoryConfigFetcher::new();
    fetcher
        .ensure(&name)
        .await
        .map(|path| path.to_string_lossy().to_string())
        .map_err(|e| crate::error::ComBridgeError::io(e).to_error_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 计划 G2-S1（P0-3）：版本类型目录必须与协议库逐项一致。
    ///
    /// 修复前这里手工编成了 demo=0x02 / virtual_reg=0x03 / … / protocol=0x05 …
    /// 与 `gh_uprotocol::ver_type` 完全不同，导致版本页下拉永远匹配不到表格行，
    /// 且按目录读版本会全部失败。
    #[tokio::test]
    async fn version_type_catalog_matches_protocol_library() {
        use gh_uprotocol::ver_type as v;
        let dto = gh3220_get_version_types().await;

        let pairs: Vec<(&str, u8, u8)> = vec![
            ("fw", dto[0].value, v::FW),
            ("demo", dto[1].value, v::DEMO),
            ("virtual_reg", dto[2].value, v::VIRTUAL_REG),
            ("bootloader", dto[3].value, v::BOOTLOADER),
            ("protocol", dto[4].value, v::PROTOCOL),
            ("func_support", dto[5].value, v::FUNC_SUPPORT),
            ("drv", dto[6].value, v::DRV),
            ("chip", dto[7].value, v::CHIP),
            ("algo", dto[8].value, v::ALGO),
        ];
        for (key, actual, expected) in pairs {
            assert_eq!(actual, expected, "{key} 的 ver_type 与协议库不一致");
        }
        assert_eq!(dto.len(), 9, "版本类型应为 9 项");
    }

    /// 目录 key 不能重复（前端用它做 i18n 与表格 key）
    #[tokio::test]
    async fn version_type_keys_are_unique() {
        let dto = gh3220_get_version_types().await;
        let mut keys: Vec<&str> = dto.iter().map(|d| d.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), dto.len());
    }
}

#[derive(serde::Serialize)]
pub struct Gh3220CommandCodeDto {
    pub key: &'static str,
    pub cmd: u8,
}

#[tauri::command]
pub async fn gh3220_get_command_codes() -> Vec<Gh3220CommandCodeDto> {
    use gh_uprotocol::command as c;
    vec![
        Gh3220CommandCodeDto { key: "regRw", cmd: c::REG_RW },
        Gh3220CommandCodeDto { key: "packageTest", cmd: c::PACKAGE_TEST },
        Gh3220CommandCodeDto { key: "newStructRawdata", cmd: c::NEW_STRUCT_RAWDATA },
        Gh3220CommandCodeDto { key: "startCtrl", cmd: c::START_CTRL },
        Gh3220CommandCodeDto { key: "workMode", cmd: c::WORK_MODE },
        Gh3220CommandCodeDto { key: "fifoThrConfig", cmd: c::FIFO_THR_CONFIG },
        Gh3220CommandCodeDto { key: "reportEventSet", cmd: c::REPORT_EVENT_SET },
        Gh3220CommandCodeDto { key: "ecgClassification", cmd: c::ECG_CLASSIFICATION },
        Gh3220CommandCodeDto { key: "chipEventReport", cmd: c::CHIP_EVENT_REPORT },
        Gh3220CommandCodeDto { key: "chipCtrl", cmd: c::CHIP_CTRL },
        Gh3220CommandCodeDto { key: "getVer", cmd: c::GET_VER },
        Gh3220CommandCodeDto { key: "getConnStatus", cmd: c::GET_CONN_STATUS },
        Gh3220CommandCodeDto { key: "switchSlotFunc", cmd: c::SWITCH_SLOT_FUNC },
        Gh3220CommandCodeDto { key: "getOpenedFunc", cmd: c::GET_OPENED_FUNC },
        Gh3220CommandCodeDto { key: "setEcgCascade", cmd: c::SET_ECG_CASCADE },
        Gh3220CommandCodeDto { key: "bpDataTrans", cmd: c::BP_DATA_TRANS },
        Gh3220CommandCodeDto { key: "functionInfoUpdate", cmd: c::FUNCTION_INFO_UPDATE },
        Gh3220CommandCodeDto { key: "getMaxLen", cmd: c::GET_MAX_LEN },
        Gh3220CommandCodeDto { key: "loadRegList", cmd: c::LOAD_REG_LIST },
        Gh3220CommandCodeDto { key: "debugStatus", cmd: c::DEBUG_STATUS },
    ]
}
