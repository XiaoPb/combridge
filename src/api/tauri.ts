import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import type { SerialConfig, SerialPortInfo } from '../types';
import type { BleDeviceInfo, BleScanOptions, BleConnection, BleService, BleCharacteristic } from '../types';
import type { PluginInfo, CacheData } from './types';
import type { SerialPreferences } from '../stores/serialStore';
import type { BlePreferences } from '../stores/bleStore';

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return tauriInvoke<T>(cmd, args);
}

export interface UpdateAsset {
  name: string;
  original_url: string;
  proxy_urls: string[];
  size: number;
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  release_name: string;
  published_at?: string | null;
  body?: string | null;
  asset: UpdateAsset;
}

export interface DownloadResult {
  path: string;
  name: string;
}

export interface DownloadProgress {
  downloaded: number;
  total?: number | null;
  percent?: number | null;
}

export const updateApi = {
  check: () => invoke<UpdateInfo | null>('check_for_update'),
  download: (asset: UpdateAsset) => invoke<DownloadResult>('download_update', { asset }),
  openInstaller: (path: string) => invoke<void>('open_update_installer', { path }),
};

export const serialApi = {
  async listPorts(): Promise<SerialPortInfo[]> {
    return invoke<SerialPortInfo[]>('scan_serial_ports');
  },

  async openPort(portName: string, config: SerialConfig): Promise<void> {
    await invoke<void>('open_serial_port', {
      config: {
        portName: portName,
        baudRate: String(config.baudRate),
        dataBits: config.dataBits,
        parity: config.parity,
        stopBits: config.stopBits,
        flowControl: config.flowControl,
        packTimeoutMs: 50,
      },
    });
  },

  async closePort(portName: string): Promise<void> {
    await invoke<void>('close_serial_port', { portName });
  },

  async sendData(portName: string, data: number[]): Promise<void> {
    await invoke<void>('send_serial_data', { portName, data });
  },

  async getOpenPorts(): Promise<string[]> {
    return invoke<string[]>('get_open_ports');
  },

  async isConnected(portName: string): Promise<boolean> {
    return invoke<boolean>('is_port_open', { portName });
  },

  async exportData(portName: string, allData: Array<{timestamp: number; data: number[]; direction: string}>, rxData: number[]): Promise<{logPath: string; datPath: string}> {
    return invoke<{logPath: string; datPath: string}>('export_serial_data', {
      portName,
      allData,
      rxData,
    });
  },

  async getCache(portName: string): Promise<CacheData> {
    return invoke<CacheData>('get_serial_cache', { portName });
  },
};

export const bleApi = {
  async configureBle(mode: 'native' | 'at', serialPort?: string): Promise<void> {
    await invoke<void>('configure_ble', {
      config: {
        mode: mode,
        portName: serialPort,
        baudRate: undefined,
        timeoutMs: undefined,
      }
    });
  },

  async scanBleDevices(options?: BleScanOptions): Promise<BleDeviceInfo[]> {
    const durationMs = options?.timeout ?? 5000;
    return invoke<BleDeviceInfo[]>('scan_ble_devices', { durationMs });
  },

  async stopBleScan(): Promise<BleDeviceInfo[]> {
    return invoke<BleDeviceInfo[]>('stop_ble_scan');
  },

  async connectBle(address: string, _timeout?: number): Promise<BleConnection> {
    return invoke<BleConnection>('connect_ble', { deviceId: address });
  },

  async disconnectBle(deviceId: string): Promise<void> {
    await invoke<void>('disconnect_ble', { deviceId });
  },

  async getConnections(): Promise<BleConnection[]> {
    return invoke<BleConnection[]>('get_ble_connections');
  },

  async discoverBleServices(deviceId: string): Promise<BleService[]> {
    return invoke<BleService[]>('discover_ble_services', { deviceId });
  },

  async discoverBleCharacteristics(deviceId: string, serviceUuid: string): Promise<BleCharacteristic[]> {
    return invoke<BleCharacteristic[]>('discover_ble_characteristics', {
      deviceId,
      serviceUuid,
    });
  },

  async readBleCharacteristic(deviceId: string, characteristicUuid: string): Promise<number[]> {
    return invoke<number[]>('read_ble_characteristic', {
      deviceId,
      characteristicUuid,
    });
  },

  async writeBleCharacteristic(deviceId: string, characteristicUuid: string, data: number[], withoutResponse?: boolean): Promise<void> {
    if (withoutResponse) {
      await invoke<void>('write_ble_without_response', {
        deviceId,
        characteristicUuid,
        data,
      });
    } else {
      await invoke<void>('write_ble_characteristic', {
        deviceId,
        characteristicUuid,
        data,
      });
    }
  },

  async writeBleWithoutResponse(deviceId: string, characteristicUuid: string, data: number[]): Promise<void> {
    await invoke<void>('write_ble_without_response', {
      deviceId,
      characteristicUuid,
      data,
    });
  },

  async subscribeBleNotify(deviceId: string, characteristicUuid: string): Promise<void> {
    await invoke<void>('subscribe_ble_notify', {
      deviceId,
      characteristicUuid,
    });
  },

  async unsubscribeBleNotify(deviceId: string, characteristicUuid: string): Promise<void> {
    await invoke<void>('unsubscribe_ble_notify', {
      deviceId,
      characteristicUuid,
    });
  },

  async getRssi(deviceId: string): Promise<number> {
    return invoke<number>('get_ble_rssi', { deviceId });
  },

  async setBleMtu(deviceId: string, mtu: number): Promise<number> {
    return invoke<number>('set_ble_mtu', { deviceId, mtu });
  },

  async getMode(): Promise<string> {
    return invoke<string>('get_ble_mode');
  },

  async isConfigured(): Promise<boolean> {
    return invoke<boolean>('is_ble_configured');
  },

  async getCache(characteristicUuid: string): Promise<CacheData> {
    return invoke<CacheData>('get_ble_cache', { characteristicUuid });
  },

  async getSubscriptions(deviceId: string): Promise<string[]> {
    return invoke<string[]>('get_ble_subscriptions', { deviceId });
  },
};

export const systemApi = {
  async getSystemInfo() {
    return invoke<{
      os: string;
      arch: string;
      version: string;
      hostname: string;
      cpu_count: number;
      total_memory: number;
      used_memory: number;
    }>('get_system_info');
  },

  async getSystemStatus() {
    return invoke<{
      cpu_usage: number;
      memory_usage: number;
      disk_usage: number;
      uptime: number;
    }>('get_system_status');
  },

  async getAppVersion(): Promise<string> {
    return invoke<string>('get_app_version');
  },

  async getPlatform(): Promise<string> {
    return invoke<string>('get_platform');
  },

  async openUrl(url: string): Promise<void> {
    await invoke<void>('open_url', { url });
  },

  async showInFolder(path: string): Promise<void> {
    await invoke<void>('show_in_folder', { path });
  },

  async configureLog(config: LogConfig): Promise<void> {
    await invoke<void>('configure_log', { config });
  },

  async getLogConfig(): Promise<LogConfig> {
    return invoke<LogConfig>('get_log_config');
  },

  async setTimezone(timezone: string): Promise<void> {
    await invoke<void>('set_timezone_config', { config: { timezone } });
  },

  async getTimezone(): Promise<string> {
    return invoke<string>('get_timezone_config');
  },
};

export type LogLevel = 'error' | 'warn' | 'info' | 'debug' | 'trace';

export interface LogModuleConfig {
  name: string;
  enabled: boolean;
  level: LogLevel;
}

export interface LogConfig {
  level: LogLevel;
  maxFiles: number;
  maxSizeMb: number;
  consoleEnabled: boolean;
  fileEnabled: boolean;
  filePath: string;
  modules: LogModuleConfig[];
}

export const protocolApi = {
  async loadProtocol(pluginId: string, path: string): Promise<PluginInfo> {
    return invoke<PluginInfo>('load_protocol', { pluginId, path });
  },

  async unloadProtocol(pluginId: string): Promise<void> {
    await invoke<void>('unload_protocol', { pluginId });
  },

  async enableProtocol(pluginId: string): Promise<void> {
    await invoke<void>('enable_protocol', { pluginId });
  },

  async disableProtocol(pluginId: string): Promise<void> {
    await invoke<void>('disable_protocol', { pluginId });
  },

  async bindProtocol(pluginId: string, deviceId: string): Promise<void> {
    await invoke<void>('bind_protocol', { pluginId, deviceId });
  },

  async unbindProtocol(pluginId: string, deviceId: string): Promise<void> {
    await invoke<void>('unbind_protocol', { pluginId, deviceId });
  },

  async listProtocols(): Promise<PluginInfo[]> {
    return invoke<PluginInfo[]>('list_protocols');
  },

  async getProtocol(pluginId: string): Promise<PluginInfo> {
    return invoke<PluginInfo>('get_protocol', { pluginId });
  },

  async getBoundProtocols(deviceId: string): Promise<PluginInfo[]> {
    return invoke<PluginInfo[]>('get_bound_protocols', { deviceId });
  },
};

export interface WaveformPreferences {
  display_rows: number;
  refresh_interval: number;
  sidebar_collapsed: boolean;
}

export interface Gh3036ChannelPreferences {
  connection_type: string;
  serial_port: string;
  ble_device: string;
  tx_char: string;
  rx_char: string;
}

export interface Gh3036CsvPreferences {
  enabled: boolean;
  outputDir: string;
  /** 空闲关闭时长（秒），缺省由后端回落默认值 */
  idleCloseSecs?: number;
}

export interface MenuGroupVisibility {
  visible: boolean;
  tabs: Record<string, boolean>;
}

export interface HomeMenuVisibility {
  connection: MenuGroupVisibility;
  dashboard: MenuGroupVisibility;
  gh3036: MenuGroupVisibility;
  gh3220: MenuGroupVisibility;
  ota: MenuGroupVisibility;
  protocol: MenuGroupVisibility;
  waveform: MenuGroupVisibility;
  system: MenuGroupVisibility;
}

export interface SidebarMenuVisibility {
  home: boolean;
  serial: boolean;
  ble: boolean;
  dashboard: boolean;
  gh3036: boolean;
  gh3220: boolean;
  ota: boolean;
  protocol: boolean;
  waveform: boolean;
  system: boolean;
}

export interface MenuVisibilityPreferences {
  home: HomeMenuVisibility;
  sidebar: SidebarMenuVisibility;
}

/** 两芯片共用的 CSV 输出配置（计划 G1-S5 / 决策 D6） */
export interface SharedCsvPreferences {
  outputDir: string;
  idleCloseSecs: number;
  enabledGh3036: boolean;
  enabledGh3220: boolean;
}

export interface Preferences {
  serial: SerialPreferences;
  ble: BlePreferences;
  waveform?: WaveformPreferences;
  gh3036_channel?: Gh3036ChannelPreferences;
  csv?: SharedCsvPreferences;
  gh3036Csv?: Gh3036CsvPreferences;
  gh3220?: import('../types/gh3220').Gh3220Preferences;
  menuVisibility?: MenuVisibilityPreferences;
}

export interface McpStatus {
  /** 配置文件里的启用意图 */
  enabled: boolean;
  /** 实际是否在监听 */
  running: boolean;
  /** 生效档位 */
  tier: string;
  /** 配置档位 */
  configTier: string;
  configPort: number;
  /** 实际监听端口（未运行为 0） */
  port: number;
  url: string;
  token: string;
  startedAt: number;
  /** 配置端口被占用、实际换了端口 */
  portFallback: boolean;
  toolCount: number;
  configPath: string;
  dataDir: string;
  auditDir: string | null;
  auditFile: string | null;
  auditRecords: number;
  /** 启动时自动写入本地 MCP 客户端配置 */
  autoWire: boolean;
  /** 客户端 mcp.json 路径（未检测到客户端为空串） */
  clientConfigPath: string;
  /** 自动接入状态：wired | missing | stale | noClient | failed */
  clientWireState: string;
  clientWireDetail: string | null;
  /** 当前生效的临时放行（本机确认通道里的"本次会话内允许"） */
  confirmGrants: McpConfirmGrant[];
  lastError: string | null;
}

/** 一条等待用户确认的危险操作 */
export interface McpConfirmRequest {
  id: string;
  /** 发起的工具名 */
  tool: string;
  /** 风险标签，如"串口写入" */
  risk: string;
  /** 授权范围（人读），如"COM3" */
  scopeLabel: string;
  /** 具体内容 */
  detail: string;
  /** 是否展示"本次会话内放行"勾选框 */
  grantable: boolean;
  /** 勾选后的有效期（秒） */
  grantTtlSecs: number;
  createdAt: number;
  deadlineAt: number;
  remainingMs: number;
}

/** 一条已生效的临时放行 */
export interface McpConfirmGrant {
  tool: string;
  scope: string;
  scopeLabel: string;
  risk: string;
  grantedAt: number;
  expiresAt: number;
  remainingSecs: number;
}

export const mcpApi = {
  async getStatus(): Promise<McpStatus> {
    return tauriInvoke<McpStatus>('get_mcp_status');
  },

  async applySettings(enabled: boolean, port: number, tier: string): Promise<McpStatus> {
    return tauriInvoke<McpStatus>('apply_mcp_settings', { enabled, port, tier });
  },

  async rotateToken(): Promise<McpStatus> {
    return tauriInvoke<McpStatus>('rotate_mcp_token');
  },

  /** 立即把当前地址写进客户端配置（自动接入关闭时的兜底） */
  async wireClient(): Promise<McpStatus> {
    return tauriInvoke<McpStatus>('wire_mcp_client');
  },

  async setAutoWire(enabled: boolean): Promise<McpStatus> {
    return tauriInvoke<McpStatus>('set_mcp_auto_wire', { enabled });
  },

  /** 补拉待确认请求（事件丢失时的兜底） */
  async listConfirms(): Promise<McpConfirmRequest[]> {
    return tauriInvoke<McpConfirmRequest[]>('list_mcp_confirm_requests');
  },

  /** 应答一条确认请求；`remember` 只在允许"本次会话内放行"时生效 */
  async resolveConfirm(id: string, accepted: boolean, remember = false): Promise<boolean> {
    return tauriInvoke<boolean>('resolve_mcp_confirm', { id, accepted, remember });
  },

  /** 撤销全部临时放行 */
  async revokeGrants(): Promise<number> {
    return tauriInvoke<number>('revoke_mcp_confirm_grants');
  },
};

export const preferencesApi = {
  async get(): Promise<Preferences> {
    return invoke<Preferences>('get_preferences');
  },

  async save(prefs: Preferences): Promise<void> {
    await invoke<void>('save_preferences', { prefs });
  },

  async updateSerial(prefs: SerialPreferences): Promise<void> {
    await invoke<void>('update_serial_preferences', {
      displayFormat: prefs.displayFormat,
      displayMode: prefs.displayMode,
      sendFormat: prefs.sendFormat,
      appendNewline: prefs.appendNewline,
      newlineType: prefs.newlineType,
      autoScroll: prefs.autoScroll,
    });
  },

  async updateBle(prefs: BlePreferences): Promise<void> {
    await invoke<void>('update_ble_preferences', {
      displayFormat: prefs.displayFormat,
      autoScroll: prefs.autoScroll,
      inputFormat: prefs.inputFormat,
      withoutResponse: prefs.withoutResponse,
      configCollapsed: prefs.configCollapsed,
      gattCollapsed: prefs.gattCollapsed,
      panelCollapsed: prefs.panelCollapsed,
    });
  },

  async updateWaveform(prefs: WaveformPreferences): Promise<void> {
    await invoke<void>('update_waveform_preferences', {
      displayRows: prefs.display_rows,
      refreshInterval: prefs.refresh_interval,
      sidebarCollapsed: prefs.sidebar_collapsed,
    });
  },

  async updateGh3036Channel(prefs: Gh3036ChannelPreferences): Promise<void> {
    await invoke<void>('update_gh3036_channel_preferences', {
      connectionType: prefs.connection_type,
      serialPort: prefs.serial_port,
      bleDevice: prefs.ble_device,
      txChar: prefs.tx_char,
      rxChar: prefs.rx_char,
    });
  },

  async updateGh3036Csv(prefs: Gh3036CsvPreferences): Promise<void> {
    await invoke<void>('update_gh3036_csv_preferences', {
      enabled: prefs.enabled,
      outputDir: prefs.outputDir,
      idleCloseSecs: prefs.idleCloseSecs,
    });
  },

  /** 读取两芯片共用的 CSV 配置（目录 + 空闲时长 + 各芯片写入开关） */
  async getCsvPreferences(): Promise<SharedCsvPreferences> {
    const prefs = await this.get();
    const csv = prefs.csv;
    const idleDefault = prefs.gh3036Csv?.idleCloseSecs ?? 10;
    return {
      outputDir: csv?.outputDir ?? prefs.gh3036Csv?.outputDir ?? '',
      idleCloseSecs: csv?.idleCloseSecs ?? idleDefault,
      enabledGh3036: csv?.enabledGh3036 ?? prefs.gh3036Csv?.enabled ?? true,
      enabledGh3220: csv?.enabledGh3220 ?? true,
    };
  },

  /** 保存共用 CSV 配置；后端会同时同步 GH3036 与 GH3220 两个 manager */
  async updateCsvPreferences(prefs: SharedCsvPreferences): Promise<void> {
    await invoke<void>('update_csv_preferences', {
      outputDir: prefs.outputDir,
      idleCloseSecs: prefs.idleCloseSecs,
      enabledGh3036: prefs.enabledGh3036,
      enabledGh3220: prefs.enabledGh3220,
    });
  },

  async updateMenuVisibility(prefs: MenuVisibilityPreferences): Promise<void> {
    await invoke<void>('update_menu_visibility_preferences', {
      menuVisibility: prefs,
    });
  },
};
