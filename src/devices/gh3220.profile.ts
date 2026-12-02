/**
 * GH3220 芯片描述文件。
 *
 * 数据出处：
 * - 指标索引：厂商表 `.superpowers/app_output_data_format_20241105.xlsx`（见 `catalog/gh3220.metrics.ts`）
 * - 功能位：`src/constants/gh3220Functions.ts:47-63`
 * - 命令：`src/constants/gh3220CommandSchema.ts`（V3 已有描述层）
 * - CSV：与 GH3036 同构（`catalog/gh3220.functionNames.ts`）
 */

import { ThunderboltOutlined } from '@ant-design/icons';
import type { ChipProfile } from './types';
import { buildDeviceTabs } from './tabs';
import { GH3220_FUNCTION_LIST } from '../constants/gh3220Functions';
import { GH3220_COMMAND_CATALOG } from '../constants/gh3220CommandSchema';
import { GH3220_METRICS } from './catalog/gh3220.metrics';
import { GH3220_FUNCTION_NAMES } from './catalog/gh3220.functionNames';
import { useGh3220Store } from '../stores/gh3220Store';

export const GH3220_PROFILE: ChipProfile = {
  id: 'gh3220',
  ns: 'gh3220',
  labelKey: 'sidebar:menu.gh3220',
  shortLabel: 'GH3220',
  icon: ThunderboltOutlined,

  transport: {
    kind: 'typed',
    links: [
      { value: 'ble', labelKey: 'config.linkBle' },
      { value: 'tcp', labelKey: 'config.linkTcp' },
    ],
    // 订阅后必须等首帧再发命令（docs/architecture/backend/gh3220-module.md 约束 4）
    connectPrep: 'discover-then-subscribe',
    bleDefaults: {
      service: '0000190e-0000-1000-8000-00805f9b34fb',
      write: '00000004-0000-1000-8000-00805f9b34fb',
      notify: '00000003-0000-1000-8000-00805f9b34fb',
    },
    debugTcp: true,
  },

  tabs: buildDeviceTabs('gh3220', 'gh3220'),
  commands: GH3220_COMMAND_CATALOG,
  functions: GH3220_FUNCTION_LIST.map((info) => ({
    id: info.id,
    key: info.key,
    abbr: info.abbr,
    nameZh: info.nameZh,
    nameEn: info.nameEn,
    mask: info.mask,
    maxChannels: info.maxChannels,
  })),
  metrics: GH3220_METRICS,

  charts: [
    {
      id: 'gh3220-wave',
      nameKey: 'monitor.rawGroup',
      modes: [
        { value: 'raw', labelKey: 'monitor.rawMode' },
        { value: 'agc', labelKey: 'monitor.agcMode' },
      ],
      defaultMode: 'raw',
      height: 250,
    },
    { id: 'gh3220-acc', nameKey: 'monitor.accGroup', modes: [], defaultMode: 'acc', height: 200 },
  ],

  version: {
    titleKey: 'version.title',
    // 后端 `gh3220_get_version_types` 已有 9 项，改为后端驱动（原前端硬编码 4 行）
    reads: [
      { key: 'fw', typeValue: 0x01, titleKey: 'version.types.fw', descriptionKey: 'version.types.fwDesc' },
      { key: 'protocol', typeValue: 0x05, titleKey: 'version.types.protocol' },
      { key: 'chip', typeValue: 0x08, titleKey: 'version.types.chip' },
      { key: 'drv', typeValue: 0x07, titleKey: 'version.types.drv' },
    ],
    strategy: 'batch',
  },

  csv: {
    prefsKey: 'gh3220.csv',
    updateCommand: 'update_gh3220_csv_preferences',
    defaultDirMode: 'exe_data',
    subdirMode: 'function-name',
    functionNameTable: GH3220_FUNCTION_NAMES,
    fileNameTemplate: '{dir}/gh3220_{functionName}_{YYYYMMDD}-{HHmmss}_{index}.csv',
    infoRow: true,
    supportsForceNewFile: false,
    supportsIdleClose: true,
    supportsChannelOverride: true,
  },

  debugSections: [
    { key: 'capture', titleKey: 'debug.sections.capture', commandKeys: ['captureStart', 'captureStop'], panel: 'capture-summary', defaultOpen: true },
    { key: 'control', titleKey: 'debug.sections.control', commandKeys: ['setWorkMode', 'start', 'stop', 'switchSlotFunc', 'chipCtrl', 'setFifoThr', 'setReportEvent', 'regRead', 'regWrite', 'loadRegList'] },
    { key: 'events', titleKey: 'debug.sections.events', commandKeys: [], panel: 'events' },
    { key: 'channel', titleKey: 'debug.sections.channel', commandKeys: ['debugStatus', 'packageTest', 'sendRaw'], panel: 'tcp' },
  ],

  factory: {
    // 计划 G5-S4：产测已接入（YAML 测项 + 厂商 ini 下发 + 9 类执行器）。
    // 阈值仍走 GH3036 的阈值配置页（尚未拆出 GH3220 专属编辑器）。
    test: 'full',
    threshold: 'full',
    // GH3220 的真实前置条件（计划 G2-S4 / 上游 §5.1）：
    // 测项阈值用 YAML，芯片配置用厂商「功能配置工具」导出的 ini，
    // 经 0xA1 LOAD_REG_LIST 下发；没有 GH3036 那样的 TEST1/TEST2 硬件模式。
    prerequisites: [
      { labelKey: 'factory.prereqThreshold', value: 'factory_config_GH3220.yaml' },
      { labelKey: 'factory.prereqChipIni', value: '*.ini（功能配置工具导出）' },
      { labelKey: 'factory.prereqWorkMode', value: 'WORK_MODE + START（无硬件噪声模式）' },
      { labelKey: 'factory.prereqResult', value: '<CSV 目录>/factory/factory_gh3220_*.csv' },
    ],
  },
  deviceNameHints: ['GH3220', 'GH3X2X'],

  // 统一设备页挂载期间订阅芯片事件（计划 G0-S1）。
  // 原订阅点在已删除的 `pages/Gh3220/index.tsx` 中，导致指标/波形/错误全部不刷新。
  // GH3036 不填：它由 `services/eventListeners.ts` 在 App 启动时常驻订阅。
  eventSubscription: {
    subscribe: () => useGh3220Store.getState().subscribeEvents(),
    unsubscribe: () => useGh3220Store.getState().unsubscribeEvents(),
  },
};

