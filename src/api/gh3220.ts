import { invoke } from './tauri';
import type {
  Gh3220CaptureConfig,
  Gh3220CaptureStatus,
  Gh3220DebugStatus,
  Gh3220DeviceInfo,
  Gh3220LinkConfig,
  Gh3220Preferences,
  Gh3220Stats,
  Gh3220Status,
  Gh3220CommandCodeDto,
  Gh3220NamedValueDto,
  Gh3220FactoryProgress,
  Gh3220FactoryResult,
  Gh3220ValidateReport,
} from '../types/gh3220';

export const gh3220Api = {
  connect(config: Gh3220LinkConfig): Promise<Gh3220Status> {
    return invoke<Gh3220Status>('gh3220_connect', { config });
  },

  disconnect(): Promise<void> {
    return invoke<void>('gh3220_disconnect');
  },

  getStatus(): Promise<Gh3220Status> {
    return invoke<Gh3220Status>('gh3220_get_status');
  },

  getDeviceInfo(): Promise<Gh3220DeviceInfo> {
    return invoke<Gh3220DeviceInfo>('gh3220_get_device_info');
  },

  setWorkMode(mode: number, funcMask: number): Promise<number> {
    return invoke<number>('gh3220_set_work_mode', { mode, funcMask });
  },

  start(funcMask: number, slotEn = 0): Promise<number> {
    return invoke<number>('gh3220_start', { funcMask, slotEn });
  },

  stop(funcMask: number): Promise<number> {
    return invoke<number>('gh3220_stop', { funcMask });
  },

  switchSlotFunc(slot: number, extra: number, funcMask: number, on: boolean): Promise<number> {
    return invoke<number>('gh3220_switch_slot_func', { slot, extra, funcMask, on });
  },

  regRead(addr: number, count: number): Promise<number[]> {
    return invoke<number[]>('gh3220_reg_read', { addr, count });
  },

  regWrite(addr: number, values: number[]): Promise<void> {
    return invoke<void>('gh3220_reg_write', { addr, values });
  },

  loadRegList(filePath: string): Promise<number> {
    return invoke<number>('gh3220_load_reg_list', { filePath });
  },

  chipCtrl(action: string): Promise<number> {
    return invoke<number>('gh3220_chip_ctrl', { action });
  },

  setFifoThr(value: number): Promise<number> {
    return invoke<number>('gh3220_set_fifo_thr', { value });
  },

  setReportEvent(mask: number): Promise<number> {
    return invoke<number>('gh3220_set_report_event', { mask });
  },

  debugStatus(kind: string): Promise<Gh3220DebugStatus> {
    return invoke<Gh3220DebugStatus>('gh3220_debug_status', { kind });
  },

  packageTest(hex: string): Promise<number[]> {
    return invoke<number[]>('gh3220_package_test', { hex });
  },

  sendRaw(hex: string): Promise<void> {
    return invoke<void>('gh3220_send_raw', { hex });
  },

  captureStart(config: Gh3220CaptureConfig): Promise<void> {
    return invoke<void>('gh3220_capture_start', { config });
  },

  captureStop(): Promise<void> {
    return invoke<void>('gh3220_capture_stop');
  },

  getCaptureStatus(): Promise<Gh3220CaptureStatus> {
    return invoke<Gh3220CaptureStatus>('gh3220_get_capture_status');
  },

  getStats(): Promise<Gh3220Stats> {
    return invoke<Gh3220Stats>('gh3220_get_stats');
  },

  clearStats(): Promise<void> {
    return invoke<void>('gh3220_clear_stats');
  },

  getPreferences(): Promise<Gh3220Preferences> {
    return invoke<Gh3220Preferences>('gh3220_get_preferences');
  },

  updatePreferences(prefs: Gh3220Preferences): Promise<void> {
    return invoke<void>('gh3220_update_preferences', { prefs });
  },

  /**
   * 单独保存 CSV 偏好（对齐 `update_gh3036_csv_preferences`）。
   *
   * 计划 W4：整包 `updatePreferences` 会带上其它字段，容易把未修改项覆盖成默认；
   * 这个入口只改 CSV 三项，并立即同步到后端 manager（含目录变更重建 writer）。
   */
  updateCsvPreferences(params: {
    enabled: boolean;
    outputDir: string;
    idleCloseSecs?: number;
  }): Promise<void> {
    return invoke<void>('update_gh3220_csv_preferences', {
      enabled: params.enabled,
      outputDir: params.outputDir,
      idleCloseSecs: params.idleCloseSecs,
    });
  },

  /** §6.6 方案 B：后端目录（旧版本二进制没有这两个命令，调用方需容错回退） */
  getVersionTypes(): Promise<Gh3220NamedValueDto[]> {
    return invoke<Gh3220NamedValueDto[]>('gh3220_get_version_types');
  },

  /** 单读某一类版本（计划 G2-S2：版本页单项刷新） */
  readVersion(verType: number): Promise<string> {
    return invoke<string>('gh3220_read_version', { verType });
  },

  getCommandCodes(): Promise<Gh3220CommandCodeDto[]> {
    return invoke<Gh3220CommandCodeDto[]>('gh3220_get_command_codes');
  },
  /* ----------------------------- 产测（S7） ----------------------------- */

  /**
   * 校验卡控 YAML + 各测项 ini 是否齐备（只读）。
   *
   * `compute_mode=mcu` 时不需要 ini，`configDir` 传空串即可。
   */
  factoryTestValidateConfig(
    configPath: string,
    configDir: string
  ): Promise<Gh3220ValidateReport> {
    return invoke<Gh3220ValidateReport>('gh3220_factory_test_validate_config', {
      configPath,
      configDir,
    });
  },

  /** 解析单个 ini 并返回摘要（只读，预览用） */
  parseIni(path: string): Promise<Gh3220ValidateReport> {
    return invoke<Gh3220ValidateReport>('gh3220_parse_ini', { path });
  },

  /** 启动一轮产测；`configDir` 在 `compute_mode=mcu` 时可传空串 */
  factoryTestStart(
    configPath: string,
    configDir: string
  ): Promise<Gh3220FactoryResult> {
    return invoke<Gh3220FactoryResult>('gh3220_factory_test_start', {
      configPath,
      configDir,
    });
  },

  factoryTestStop(): Promise<void> {
    return invoke<void>('gh3220_factory_test_stop');
  },

  /** 确认已切换测试环境，继续（对应 GH3036 的 environment_switch 等待点） */
  factoryTestContinue(): Promise<void> {
    return invoke<void>('gh3220_factory_test_continue');
  },

  factoryTestStatus(): Promise<Gh3220FactoryProgress> {
    return invoke<Gh3220FactoryProgress>('gh3220_factory_test_status');
  },

  factoryTestGetResult(): Promise<Gh3220FactoryResult | null> {
    return invoke<Gh3220FactoryResult | null>('gh3220_factory_test_get_result');
  },

  /* ---------------------- 产测配置获取（运行时下载） ---------------------- */

  /** 本地是否已有该产测配置 */
  factoryConfigAvailable(name: string): Promise<boolean> {
    return invoke<boolean>('gh3220_factory_config_available', { name });
  },

  /**
   * 确保产测配置在本地可用：本地有则直接返回路径，否则从仓库下载。
   *
   * 返回落盘后的绝对路径，可直接传给 `factoryTestStart`。
   */
  factoryConfigFetch(name: string): Promise<string> {
    return invoke<string>('gh3220_factory_config_fetch', { name });
  },
};