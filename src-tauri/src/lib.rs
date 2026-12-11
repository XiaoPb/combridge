pub mod commands;
pub mod compat;
pub mod dashboard;
pub mod device;
pub mod error;
/// 芯片无关的产测通用层（阈值/配置/结果/编排/ini 解析）
pub mod factory;
pub mod gh3036;
pub mod gh3220;
pub mod mcp;
pub mod ota;
pub mod protocol;
pub mod service;
pub mod state;
pub mod update;
pub mod waveform;

use std::sync::Arc;

use crate::commands::waveform::WaveformManager;
use compat::check_compatibility;
use dashboard::{create_json_config_manager, create_parser_script_manager};
use device::DeviceManager;
use gh3036::Gh3036Manager;
use ota::protocol::goodix::GoodixProtocol;
use ota::protocol::smp::SmpProtocol;
use ota::{OtaManager, ProtocolRegistry};
use protocol::PluginManager;
use service::event_bus::{topics, BleConnectionEvent};
use service::{EventBridge, EventBus, EventFilter};
use state::{create_action_dispatcher, create_app_state_with_event_bus, create_state_persistence};
use tauri::Manager;
use tracing::{error, info, warn};

fn init_logger() {
    let exe_path = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let exe_dir = exe_path.parent().unwrap_or(std::path::Path::new("."));

    let log_dir = exe_dir.join("log");

    let now = chrono::Local::now();
    let log_filename = format!("combridge_system_{}.log", now.format("%Y-%m-%d-%H-%M-%S"));

    let log_path = log_dir.join(&log_filename);

    let config = commands::system::load_initial_logger_config(log_path.clone());

    if let Err(e) = service::logger::LoggerService::init(config) {
        eprintln!("日志系统初始化失败: {}", e);
    }
    info!("ComBridge Rust 应用启动");
    info!("日志文件: {}", log_path.display());
}

fn get_app_data_dir() -> std::path::PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("combridge")
}

fn get_exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

#[cfg(target_os = "windows")]
fn downgrade_window_transparency(window: &tauri::WebviewWindow) -> Result<(), String> {
    window
        .set_decorations(true)
        .map_err(|e| format!("设置窗口装饰失败: {}", e))?;

    info!("窗口已设置为有边框模式");

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logger();

    let event_bus = Arc::new(EventBus::new(1024));
    let plugin_manager = Arc::new(PluginManager::new(event_bus.clone()));
    let waveform_manager = Arc::new(WaveformManager::new());

    let device_manager = Arc::new(DeviceManager::new(event_bus.clone()));
    let ble_manager_for_disconnect = device_manager.ble_manager.clone();
    event_bus.subscribe_json::<BleConnectionEvent, _>(
        topics::BLE_DISCONNECTED,
        move |_topic, event| {
            let ble_manager = ble_manager_for_disconnect.clone();
            tokio::spawn(async move {
                ble_manager.clear_disconnected_state(&event.address).await;
            });
        },
    );

    let expected_disconnects = ota::ExpectedDisconnects::default();
    let mut ota_registry = ProtocolRegistry::new();
    ota_registry.register(Arc::new(SmpProtocol::new(
        device_manager.ble_manager.clone(),
    )));
    ota_registry.register(Arc::new(GoodixProtocol::new(
        device_manager.ble_manager.clone(),
        expected_disconnects.clone(),
    )));
    let ota_manager = Arc::new(OtaManager::new(
        ota_registry,
        event_bus.clone(),
        expected_disconnects,
    ));
    ota_manager.subscribe_events();

    let gh3036_manager = Arc::new(Gh3036Manager::new(
        device_manager.clone(),
        event_bus.clone(),
    ));

    let gh3220_manager = Arc::new(gh3220::Gh3220Manager::new(
        device_manager.ble_manager.clone(),
        event_bus.clone(),
        Some(waveform_manager.clone()),
    ));
    gh3220_manager.start_event_bridge();
    let gh3220_for_bootstrap = gh3220_manager.clone();
    // GH3220 产测驱动（计划 G4-S4）：持有 manager，命令层通过它驱动一轮产测
    let gh3220_factory = Arc::new(gh3220::Gh3220FactoryDriver::new(gh3220_manager.clone()));

    let app_state = create_app_state_with_event_bus(event_bus.clone());
    let app_data_dir = get_app_data_dir();
    let update_service = update::UpdateService::new(app_data_dir.clone())
        .expect("failed to initialize update service");
    let state_persistence = create_state_persistence(app_data_dir.clone());
    let action_dispatcher = create_action_dispatcher(
        app_state.clone(),
        state_persistence.clone(),
        device_manager.serial_manager.clone(),
        device_manager.ble_manager.clone(),
    );

    let parser_script_manager = create_parser_script_manager(app_data_dir.clone());
    let json_config_manager = create_json_config_manager(get_exe_dir());

    info!("服务初始化完成");

    let ble_manager_clone = device_manager.ble_manager.clone();
    let event_bus_clone = event_bus.clone();
    let plugin_manager_clone = plugin_manager.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(device_manager.serial_manager.clone())
        .manage(device_manager.ble_manager.clone())
        .manage(plugin_manager)
        .manage(app_state)
        .manage(state_persistence)
        .manage(action_dispatcher)
        .manage(gh3036_manager.clone())
        .manage(gh3220_manager)
        .manage(gh3220_factory.clone())
        .manage(waveform_manager)
        .manage(parser_script_manager)
        .manage(json_config_manager)
        .manage(ota_manager)
        .manage(event_bus)
        .manage(update_service)
        .setup(move |app| {
            info!("Tauri setup hook 开始执行");

            let compat_info = check_compatibility();

            if !compat_info.webview2_installed {
                error!("WebView2 运行时未安装，应用可能无法正常运行");
                error!(
                    "请从以下地址下载并安装 WebView2 运行时: {}",
                    compat::get_webview2_bootstrapper_url()
                );
            }

            let main_window = app.get_webview_window("main");
            match main_window {
                Some(window) => {
                    info!("主窗口获取成功, label: {}", window.label());

                    if !compat_info.transparent_supported {
                        warn!("系统不支持透明窗口，正在降级为非透明模式");

                        #[cfg(target_os = "windows")]
                        {
                            if let Err(e) = downgrade_window_transparency(&window) {
                                error!("窗口降级失败: {}", e);
                            } else {
                                info!("窗口已成功降级为非透明模式");
                            }
                        }
                    }

                    match window.is_visible() {
                        Ok(visible) => info!("主窗口可见状态: {}", visible),
                        Err(e) => error!("获取主窗口可见状态失败: {}", e),
                    }

                    match window.is_maximized() {
                        Ok(maximized) => info!("主窗口最大化状态: {}", maximized),
                        Err(e) => error!("获取主窗口最大化状态失败: {}", e),
                    }

                    match window.is_minimized() {
                        Ok(minimized) => info!("主窗口最小化状态: {}", minimized),
                        Err(e) => error!("获取主窗口最小化状态失败: {}", e),
                    }

                    match window.is_focused() {
                        Ok(focused) => info!("主窗口焦点状态: {}", focused),
                        Err(e) => error!("获取主窗口焦点状态失败: {}", e),
                    }
                }
                None => {
                    error!("主窗口获取失败，窗口可能未正确创建");
                }
            }

            info!("开始初始化 BLE 管理器");
            let ble_manager = ble_manager_clone.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = ble_manager.initialize().await {
                    error!("BLE 初始化失败: {}", e);
                } else {
                    info!("BLE 初始化成功");
                }
            });

            // 记录应用信息，供 CSV 信息行使用
            let package_info = app.package_info();
            gh3036_manager
                .set_app_info(package_info.name.clone(), package_info.version.to_string());
            info!(
                "设置应用信息: {} v{}",
                package_info.name, package_info.version
            );

            info!("初始化 HR 金标监听器");
            gh3036_manager.init_hr_ref_monitor();

            // GH3036 启动期初始化（带 CSV 偏好）。
            //
            // 此前 GH3036 只在页面挂到 /gh3036 或 /Protocol 时才初始化，
            // 于是任何"不开页面"的入口（MCP、调试脚本）直接调 RPC 都会撞上
            // "RPC 核心未初始化"；而且能绕开 gh3036_init 的入口还会丢掉
            // CSV 偏好（默认 enabled=false，数据静默不落盘）。这里统一在
            // 启动期完成一次，去掉"先开页面"的隐式顺序依赖。
            {
                let gh_for_bootstrap = Arc::clone(&gh3036_manager);
                let persistence_for_bootstrap =
                    app.state::<state::StatePersistenceRef>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    let csv_config = {
                        let persistence = persistence_for_bootstrap.read().await;
                        match persistence.load_preferences().await {
                            // 计划 G1-S5：两芯片共用一份 CSV 目录配置
                            Ok(prefs) => prefs.csv.to_gh3036_config(),
                            Err(e) => {
                                warn!("[GH3036] 读取偏好失败，CSV 退回默认配置: {}", e);
                                gh3036::CsvConfig::default()
                            }
                        }
                    };
                    match gh_for_bootstrap.bootstrap(csv_config) {
                        Ok(()) => info!("[GH3036] 启动期初始化完成"),
                        Err(e) => {
                            error!("[GH3036] 启动期初始化失败（首次使用时会重试）: {}", e)
                        }
                    }
                });
            }

            // GH3220 偏好：CSV 输出与调试 TCP 开关（默认关闭）
            {
                let mgr = gh3220_for_bootstrap;
                let persistence_for_gh3220 =
                    app.state::<state::StatePersistenceRef>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    let prefs = {
                        let persistence = persistence_for_gh3220.read().await;
                        persistence.load_preferences().await
                    };
                    match prefs {
                        Ok(prefs) => {
                            // 计划 G1-S5：两芯片共用一份 CSV 目录配置
                            // 计划 G1-S3：目录非法只记日志并保留默认配置，不阻塞启动
                            if let Err(e) = mgr.set_csv_config(prefs.csv.to_gh3220_config()) {
                                warn!("[GH3220] CSV 配置无效，沿用默认值: {}", e);
                            }
                            mgr.set_debug_tcp_enabled(prefs.gh3220.debug_tcp.enabled);
                            info!(
                                "[GH3220] 偏好已加载: csv={}, debug_tcp={}",
                                prefs.csv.enabled_gh3220, prefs.gh3220.debug_tcp.enabled
                            );
                        }
                        Err(e) => warn!("[GH3220] 读取偏好失败，使用默认配置: {}", e),
                    }
                });
            }

            info!("PluginManager 订阅 EventBus 事件");
            plugin_manager_clone.subscribe_to_events();

            info!("启动 EventBridge 服务");
            let app_handle = app.handle().clone();
            let filter = EventFilter::with_prefixes(vec![
                "serial:".to_string(),
                "ble:".to_string(),
                "gh3036:".to_string(),
                "gh3220:".to_string(),
                "protocol:".to_string(),
                "ota:".to_string(),
            ]);
            let mut event_bridge =
                EventBridge::new(event_bus_clone.clone(), app_handle).with_filter(filter);
            event_bridge.start();

            app.manage(std::sync::Mutex::new(event_bridge));

            info!("启动系统监控");
            commands::system::start_system_monitor();

            // MCP Server（默认关闭；需 %LOCALAPPDATA%\combridge\mcp.json 中 enabled=true）
            {
                let mcp_settings = mcp::McpSettings::load();
                if mcp_settings.enabled {
                    let handle_for_mcp = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = mcp::start(handle_for_mcp, mcp_settings).await {
                            error!("[MCP] 启动失败（不影响主程序）: {}", e);
                        }
                    });
                } else {
                    // 上次运行的 endpoint 文件必须清掉：残留的 URL + 旧 token
                    // 会让客户端以为服务还在（实际只会拿到 401）
                    mcp::clear_stale_endpoint();
                    info!("[MCP] 未启用（%LOCALAPPDATA%\\combridge\\mcp.json 中 enabled=false）");
                }
            }

            info!("Tauri setup hook 执行完成");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::serial::scan_serial_ports,
            commands::serial::open_serial_port,
            commands::serial::close_serial_port,
            commands::serial::send_serial_data,
            commands::serial::get_open_ports,
            commands::serial::is_port_open,
            commands::serial::export_serial_data,
            commands::ble::configure_ble,
            commands::ble::scan_ble_devices,
            commands::ble::stop_ble_scan,
            commands::ble::connect_ble,
            commands::ble::disconnect_ble,
            commands::ble::get_ble_connections,
            commands::ble::discover_ble_services,
            commands::ble::discover_ble_characteristics,
            commands::ble::read_ble_characteristic,
            commands::ble::write_ble_characteristic,
            commands::ble::write_ble_without_response,
            commands::ble::subscribe_ble_notify,
            commands::ble::unsubscribe_ble_notify,
            commands::ble::get_ble_rssi,
            commands::ble::get_ble_mode,
            commands::ble::is_ble_configured,
            commands::ble::set_ble_mtu,
            commands::ble::get_ble_subscriptions,
            commands::ble::get_at_config,
            commands::ble::update_at_uuid_config,
            commands::ble::get_at_tabs,
            commands::ble::get_at_tab,
            commands::ble::clear_at_tab_data,
            commands::ble::remove_at_tab,
            commands::ble::send_at_data,
            commands::protocol::load_protocol,
            commands::protocol::unload_protocol,
            commands::protocol::enable_protocol,
            commands::protocol::disable_protocol,
            commands::protocol::bind_protocol,
            commands::protocol::unbind_protocol,
            commands::protocol::list_protocols,
            commands::protocol::get_protocol,
            commands::protocol::get_bound_protocols,
            commands::system::get_system_info,
            commands::system::get_system_status,
            commands::system::configure_log,
            commands::system::get_log_config,
            commands::system::get_runtime_status,
            commands::system::get_app_version,
            commands::system::set_timezone_config,
            commands::system::get_timezone_config,
            commands::system::get_platform,
            commands::update::check_for_update,
            commands::update::download_update,
            commands::update::open_update_installer,
            commands::system::open_url,
            commands::system::show_in_folder,
            commands::mcp::get_mcp_status,
            commands::mcp::apply_mcp_settings,
            commands::mcp::rotate_mcp_token,
            commands::mcp::wire_mcp_client,
            commands::mcp::set_mcp_auto_wire,
            commands::mcp::list_mcp_confirm_requests,
            commands::mcp::resolve_mcp_confirm,
            commands::mcp::revoke_mcp_confirm_grants,
            commands::system::show_main_window,
            commands::system::get_window_status,
            #[cfg(feature = "devtools")]
            commands::system::open_devtools,
            #[cfg(feature = "devtools")]
            commands::system::close_devtools,
            commands::state::dispatch_action,
            commands::state::get_state,
            commands::state::get_channel_data,
            commands::state::restore_state,
            commands::state::save_state,
            commands::state::get_connected_devices,
            commands::state::get_window_state,
            commands::preferences::get_preferences,
            commands::preferences::save_preferences,
            commands::preferences::update_serial_preferences,
            commands::preferences::update_ble_preferences,
            commands::preferences::update_waveform_preferences,
            commands::preferences::update_gh3036_channel_preferences,
            commands::preferences::update_csv_preferences,
            commands::preferences::update_gh3036_csv_preferences,
            commands::preferences::update_gh3220_csv_preferences,
            commands::preferences::update_menu_visibility_preferences,
            commands::gh3036::gh3036_init,
            commands::gh3036::gh3036_is_initialized,
            commands::gh3036::gh3036_configure_tx_channel,
            commands::gh3036::gh3036_configure_rx_channel,
            commands::gh3036::gh3036_get_channels,
            commands::gh3036::gh3036_send_data,
            commands::gh3036::gh3036_set_csv_config,
            commands::gh3036::gh3036_get_csv_config,
            commands::gh3036::gh3036_force_new_csv_file,
            commands::gh3036::gh3036_get_rpc_commands,
            commands::gh3036::gh3036_get_version_types,
            commands::gh3036::gh3036_execute_rpc,
            commands::gh3036::gh3036_subscribe_events,
            commands::gh3036::gh3036_get_library_status,
            commands::gh3036::gh3036_load_config_file,
            commands::gh3036::gh3036_download_config_file,
            commands::waveform::waveform_create_buffer,
            commands::waveform::waveform_remove_buffer,
            commands::waveform::waveform_configure_parser,
            commands::waveform::waveform_parse_and_store,
            commands::waveform::waveform_read_data,
            commands::waveform::waveform_get_status,
            commands::waveform::waveform_clear_buffer,
            commands::waveform::waveform_list_buffers,
            dashboard::get_parser_scripts,
            dashboard::get_parser_script_content,
            dashboard::save_parser_script,
            dashboard::delete_parser_script,
            dashboard::execute_parser_script,
            dashboard::init_default_parser_scripts,
            dashboard::analyze_json_structure,
            dashboard::generate_parser_from_json,
            dashboard::get_parser_defined_fields,
            dashboard::merge_json_to_parser,
            dashboard::get_json_files,
            dashboard::save_json_file,
            dashboard::delete_json_file,
            dashboard::load_json_file,
            commands::gh3036::gh3036_factory_test_start,
            commands::gh3036::gh3036_factory_test_stop,
            commands::gh3036::gh3036_factory_test_status,
            commands::gh3036::gh3036_factory_test_continue,
            commands::gh3036::gh3036_factory_test_set_config_dir,
            commands::gh3036::gh3036_factory_test_validate_config,
            commands::gh3036::gh3036_factory_test_get_result,
            commands::gh3036::gh3036_validate_threshold_config,
            commands::gh3036::gh3036_get_threshold_config,
            commands::gh3036::gh3036_get_evaluation_result,
            commands::gh3036::gh3036_generate_threshold_yaml,
            commands::gh3036::gh3036_validate_threshold_yaml,
            commands::gh3036::gh3036_load_threshold_yaml_file,
            commands::gh3036::gh3036_save_threshold_yaml_file,
            commands::gh3036::gh3036_set_hr_ref,
            commands::gh3036::gh3036_set_hrv_ref,
            commands::gh3036::gh3036_set_spo2_ref,
            commands::gh3036::gh3036_clear_hr_ref,
            commands::gh3036::gh3036_clear_hrv_ref,
            commands::gh3036::gh3036_clear_spo2_ref,
            commands::gh3036::gh3036_clear_all_ref,
            commands::gh3036::gh3036_get_ref_data_status,
            commands::gh3036::gh3036_start_hr_ref_monitor,
            commands::gh3036::gh3036_stop_hr_ref_monitor,
            commands::gh3036::gh3036_get_hr_ref_monitor_status,
            commands::gh3220::gh3220_connect,
            commands::gh3220::gh3220_disconnect,
            commands::gh3220::gh3220_get_status,
            commands::gh3220::gh3220_get_device_info,
            commands::gh3220::gh3220_set_work_mode,
            commands::gh3220::gh3220_start,
            commands::gh3220::gh3220_stop,
            commands::gh3220::gh3220_switch_slot_func,
            commands::gh3220::gh3220_reg_read,
            commands::gh3220::gh3220_reg_write,
            commands::gh3220::gh3220_load_reg_list,
            commands::gh3220::gh3220_chip_ctrl,
            commands::gh3220::gh3220_set_fifo_thr,
            commands::gh3220::gh3220_set_report_event,
            commands::gh3220::gh3220_debug_status,
            commands::gh3220::gh3220_package_test,
            commands::gh3220::gh3220_send_raw,
            commands::gh3220::gh3220_capture_start,
            commands::gh3220::gh3220_capture_stop,
            commands::gh3220::gh3220_get_capture_status,
            commands::gh3220::gh3220_get_stats,
            commands::gh3220::gh3220_clear_stats,
            commands::gh3220::gh3220_get_preferences,
            commands::gh3220::gh3220_update_preferences,
            commands::gh3220::gh3220_get_version_types,
            commands::gh3220::gh3220_read_version,
            commands::gh3220::gh3220_factory_test_validate_config,
            commands::gh3220::gh3220_factory_test_start,
            commands::gh3220::gh3220_factory_test_stop,
            commands::gh3220::gh3220_factory_test_continue,
            commands::gh3220::gh3220_factory_test_status,
            commands::gh3220::gh3220_factory_test_get_result,
            commands::gh3220::gh3220_parse_ini,
            commands::gh3220::gh3220_factory_config_available,
            commands::gh3220::gh3220_factory_config_fetch,
            commands::gh3220::gh3220_get_command_codes,
            commands::ota::ota_list_protocols,
            commands::ota::ota_validate_package,
            commands::ota::ota_preflight,
            commands::ota::ota_start,
            commands::ota::ota_get_status,
            commands::ota::ota_cancel,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            // 静态上下文不会执行 Drop：退出前必须显式 flush + 关闭 CSV 句柄
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(manager) = app_handle.try_state::<gh3036::Gh3036ManagerRef>() {
                    manager.shutdown_csv();
                }
            }
        });
}
