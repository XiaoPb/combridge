use tauri::State;
use tracing::{debug, error, info};

use crate::error::{ComBridgeError, Result};
use crate::gh3036::Gh3036ManagerRef;
use crate::state::{MenuVisibilityPreferences, Preferences, StatePersistenceRef};

#[tauri::command]
pub async fn get_preferences(persistence: State<'_, StatePersistenceRef>) -> Result<Preferences> {
    debug!("获取偏好设置");

    let persistence = persistence.inner().read().await;
    let prefs = persistence.load_preferences().await.map_err(|e| {
        error!("加载偏好设置失败: {}", e);
        e
    })?;

    Ok(prefs)
}

#[tauri::command]
pub async fn save_preferences(
    persistence: State<'_, StatePersistenceRef>,
    prefs: Preferences,
) -> Result<()> {
    info!("保存偏好设置");

    let persistence = persistence.inner().read().await;
    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;

    debug!("偏好设置保存完成");
    Ok(())
}

#[tauri::command]
pub async fn update_serial_preferences(
    persistence: State<'_, StatePersistenceRef>,
    display_format: String,
    display_mode: String,
    send_format: String,
    append_newline: bool,
    newline_type: String,
    auto_scroll: bool,
) -> Result<()> {
    debug!("更新串口偏好设置");

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    prefs.serial.display_format = display_format;
    prefs.serial.display_mode = display_mode;
    prefs.serial.send_format = send_format;
    prefs.serial.append_newline = append_newline;
    prefs.serial.newline_type = newline_type;
    prefs.serial.auto_scroll = auto_scroll;

    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;

    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn update_ble_preferences(
    persistence: State<'_, StatePersistenceRef>,
    display_format: String,
    auto_scroll: bool,
    input_format: String,
    without_response: bool,
    config_collapsed: bool,
    gatt_collapsed: bool,
    panel_collapsed: bool,
) -> Result<()> {
    debug!("更新BLE偏好设置");

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    prefs.ble.display_format = display_format;
    prefs.ble.auto_scroll = auto_scroll;
    prefs.ble.input_format = input_format;
    prefs.ble.without_response = without_response;
    prefs.ble.config_collapsed = config_collapsed;
    prefs.ble.gatt_collapsed = gatt_collapsed;
    prefs.ble.panel_collapsed = panel_collapsed;

    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;

    Ok(())
}

#[tauri::command]
pub async fn update_waveform_preferences(
    persistence: State<'_, StatePersistenceRef>,
    display_rows: u32,
    refresh_interval: u32,
    sidebar_collapsed: bool,
) -> Result<()> {
    debug!("更新波形偏好设置");

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    prefs.waveform.display_rows = display_rows;
    prefs.waveform.refresh_interval = refresh_interval;
    prefs.waveform.sidebar_collapsed = sidebar_collapsed;

    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;

    Ok(())
}

#[tauri::command]
pub async fn update_gh3036_channel_preferences(
    persistence: State<'_, StatePersistenceRef>,
    connection_type: String,
    serial_port: String,
    ble_device: String,
    tx_char: String,
    rx_char: String,
) -> Result<()> {
    debug!("更新GH3036通道偏好设置");

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    prefs.gh3036_channel.connection_type = connection_type;
    prefs.gh3036_channel.serial_port = serial_port;
    prefs.gh3036_channel.ble_device = ble_device;
    prefs.gh3036_channel.tx_char = tx_char;
    prefs.gh3036_channel.rx_char = rx_char;

    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;

    Ok(())
}

/// 更新两芯片共用的 CSV 偏好（计划 G1-S5 / 用户决策 D6）。
///
/// 目录与空闲关闭时长只有一份；「是否写 CSV」按芯片独立。
/// 保存后立刻同步到两个 manager（目录变更会关闭旧 writer，下次按新目录重建）。
#[tauri::command]
pub async fn update_csv_preferences(
    persistence: State<'_, StatePersistenceRef>,
    gh3036: State<'_, Gh3036ManagerRef>,
    gh3220: State<'_, crate::gh3220::Gh3220ManagerRef>,
    output_dir: String,
    idle_close_secs: Option<u64>,
    enabled_gh3036: Option<bool>,
    enabled_gh3220: Option<bool>,
) -> Result<()> {
    debug!("更新共用 CSV 偏好设置");

    if output_dir.trim().is_empty() {
        return Err(ComBridgeError::config(
            "CSV 输出目录不能为空，请选择目录".to_string(),
        ));
    }

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    let csv = &mut prefs.csv;
    csv.output_dir = output_dir;
    if let Some(secs) = idle_close_secs {
        csv.idle_close_secs = secs.min(crate::gh3036::MAX_CSV_IDLE_CLOSE_SECS);
    }
    if let Some(flag) = enabled_gh3036 {
        csv.enabled_gh3036 = flag;
    }
    if let Some(flag) = enabled_gh3220 {
        csv.enabled_gh3220 = flag;
    }

    let shared = prefs.csv.clone();
    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存偏好设置失败: {}", e);
        e
    })?;
    drop(persistence);

    if let Err(e) = gh3036.inner().set_csv_config(shared.to_gh3036_config()) {
        error!("同步更新 GH3036 CSV 配置失败: {}", e);
    }
    gh3220
        .inner()
        .set_csv_config(shared.to_gh3220_config())
        .map_err(|e| ComBridgeError::config(e.to_string()))?;

    info!("共用 CSV 偏好已更新并同步到两个 manager");
    Ok(())
}

/// 更新 GH3036 CSV 偏好。
///
/// 计划 G1-S5 起目录由两芯片共用：本命令**只改 GH3036 的写入开关**，
/// 目录统一走 `update_csv_preferences`。保留一版以兼容旧前端。
#[tauri::command]
pub async fn update_gh3036_csv_preferences(
    persistence: State<'_, StatePersistenceRef>,
    manager: State<'_, Gh3036ManagerRef>,
    gh3220: State<'_, crate::gh3220::Gh3220ManagerRef>,
    enabled: bool,
    output_dir: String,
    idle_close_secs: Option<u64>,
) -> Result<()> {
    debug!("更新GH3036 CSV偏好设置（转发到共用配置）");
    update_csv_preferences(
        persistence,
        manager,
        gh3220,
        output_dir,
        idle_close_secs,
        Some(enabled),
        None,
    )
    .await
}

/// 更新 GH3220 CSV 偏好。
///
/// 计划 G1-S5 起目录由两芯片共用：本命令**只改 GH3220 的写入开关**，
/// 目录统一走 `update_csv_preferences`。保留一版以兼容旧前端。
#[tauri::command]
pub async fn update_gh3220_csv_preferences(
    persistence: State<'_, StatePersistenceRef>,
    manager: State<'_, crate::gh3220::Gh3220ManagerRef>,
    gh3036: State<'_, Gh3036ManagerRef>,
    enabled: bool,
    output_dir: String,
    idle_close_secs: Option<u64>,
) -> Result<()> {
    debug!("更新GH3220 CSV偏好设置（转发到共用配置）");
    update_csv_preferences(
        persistence,
        gh3036,
        manager,
        output_dir,
        idle_close_secs,
        None,
        Some(enabled),
    )
    .await
}

#[tauri::command]
pub async fn update_menu_visibility_preferences(
    persistence: State<'_, StatePersistenceRef>,
    menu_visibility: MenuVisibilityPreferences,
) -> Result<()> {
    debug!("更新菜单显示偏好设置");

    let persistence = persistence.inner().write().await;
    let mut prefs = persistence
        .load_preferences()
        .await
        .unwrap_or_else(|_| Preferences::default());

    prefs.menu_visibility = menu_visibility;

    persistence.save_preferences(&prefs).await.map_err(|e| {
        error!("保存菜单显示偏好设置失败: {}", e);
        e
    })?;

    Ok(())
}
