/**
 * GH3036 芯片描述文件。
 *
 * 数据出处：
 * - 采样率/功能位：`src/pages/Protocol/Gh3036RpcList.tsx:39-82`
 * - 指标索引语义：`src/stores/gh3036Store.ts:422-471`（本次原样搬入，行为不变）
 * - CSV：`src-tauri/src/gh3036/csv_writer.rs:174-183`
 */

import { HeartOutlined } from '@ant-design/icons';
import type { ChipProfile, MetricDef } from './types';
import { buildDeviceTabs } from './tabs';

/**
 * GH3036 指标：索引语义来自 `gh3036Store.ts:422-471`。
 * 与 GH3220 的差别只在 `store` / `algo` 的数据来源形态；
 * 索引约定两边一致（HR 0/1/2、SpO2 0/1/2/3、HRV 0..5）。
 */
export const GH3036_METRICS: MetricDef[] = [
  {
    key: 'hr',
    titleKey: 'monitor.hr',
    unit: 'bpm',
    source: { kind: 'store', path: 'vitalSigns.hr' },
    confidence: { kind: 'store', path: 'vitalSigns.hrConfidence' },
    secondary: { labelKey: 'monitor.hrSnr', source: { kind: 'store', path: 'vitalSigns.hrSnr' } },
    thresholds: { warnBelow: 50, errorBelow: 30, warnAbove: 100, errorAbove: 120 },
  },
  {
    key: 'spo2',
    titleKey: 'monitor.spo2',
    unit: '%',
    source: { kind: 'store', path: 'vitalSigns.spo2' },
    confidence: { kind: 'store', path: 'vitalSigns.spo2Confidence' },
    secondary: {
      labelKey: 'monitor.spo2RValue',
      source: { kind: 'store', path: 'vitalSigns.spo2RValue' },
    },
    thresholds: { warnBelow: 95, errorBelow: 90 },
  },
  {
    key: 'hrv',
    titleKey: 'monitor.hrv',
    unit: 'ms',
    source: { kind: 'store', path: 'vitalSigns.hrvRri' },
    confidence: { kind: 'store', path: 'vitalSigns.hrvConfidence' },
    secondary: {
      labelKey: 'monitor.hrvRriCount',
      source: { kind: 'store', path: 'vitalSigns.hrvRriCount' },
    },
  },
  {
    key: 'adt',
    titleKey: 'monitor.adt',
    source: { kind: 'store', path: 'vitalSigns.adt' },
    confidence: { kind: 'store', path: 'vitalSigns.adtConfidence' },
    format: {
      enumKeys: {
        0: 'monitor.adtDefault',
        1: 'monitor.adtWorn',
        2: 'monitor.adtOff',
        3: 'monitor.adtNotAlive',
      },
    },
  },
];

/** GH3036 功能位（RPC `S` 命令的 bitMap，见 Gh3036RpcList.tsx:72-82） */
export const GH3036_FUNCTIONS = [
  { id: 0, key: 'adt', abbr: 'ADT', nameZh: '佩戴检测', nameEn: 'ADT', mask: 0x001, maxChannels: 8 },
  { id: 1, key: 'hr', abbr: 'HR', nameZh: '心率', nameEn: 'Heart Rate', mask: 0x002, maxChannels: 8 },
  { id: 2, key: 'spo2', abbr: 'SPO2', nameZh: '血氧', nameEn: 'SpO2', mask: 0x004, maxChannels: 8 },
  { id: 3, key: 'hrv', abbr: 'HRV', nameZh: 'HRV', nameEn: 'HRV', mask: 0x008, maxChannels: 8 },
  { id: 4, key: 'gnadt', abbr: 'GNADT', nameZh: '在体检测', nameEn: 'GNADT', mask: 0x010 },
  { id: 5, key: 'irnadt', abbr: 'IRNADT', nameZh: '红外在体', nameEn: 'IRNADT', mask: 0x020 },
  { id: 6, key: 'test1', abbr: 'TEST1', nameZh: '测试1', nameEn: 'TEST1', mask: 0x040 },
  { id: 7, key: 'test2', abbr: 'TEST2', nameZh: '测试2', nameEn: 'TEST2', mask: 0x080 },
  { id: 8, key: 'slot', abbr: 'SLOT', nameZh: '槽位', nameEn: 'Slot', mask: 0x100 },
];

export const GH3036_PROFILE: ChipProfile = {
  id: 'gh3036',
  ns: 'gh3036',
  labelKey: 'sidebar:menu.gh3036',
  shortLabel: 'GH3036',
  icon: HeartOutlined,

  transport: {
    kind: 'rpc',
    links: [
      { value: 'serial', labelKey: 'channel.serial' },
      { value: 'ble', labelKey: 'channel.ble' },
    ],
    rpcKeys: ['V', 'W', 'R', 'B', 'C', 'D', 'L', 'S', 'P', 'M', 'TS', 'TM', 'FS', 'FG'],
    bleDefaults: {
      service: '',
      write: '00000004-0000-1000-8000-00805f9b34fb',
      notify: '00000003-0000-1000-8000-00805f9b34fb',
    },
    debugTcp: false,
  },

  tabs: buildDeviceTabs('gh3036', 'gh3036'),
  commands: [], // GH3036 命令由后端 rpcCommands 动态提供（见 Gh3036RpcList）
  functions: GH3036_FUNCTIONS,
  metrics: GH3036_METRICS,

  charts: [
    {
      id: 'gh3036-ipd',
      nameKey: 'monitor.ipdPaChart',
      modes: [
        { value: 'ipd', labelKey: 'monitor.ipd' },
        { value: 'rawdata', labelKey: 'monitor.rawdata' },
      ],
      defaultMode: 'ipd',
      height: 250,
    },
    { id: 'gh3036-acc', nameKey: 'monitor.gsensorChart', modes: [], defaultMode: 'acc', height: 200 },
  ],

  version: {
    titleKey: 'version.title',
    // 行由后端 getVersionTypes() 提供（14 项）
    reads: [],
    strategy: 'per-row',
  },

  csv: {
    prefsKey: 'gh3036_csv',
    updateCommand: 'update_gh3036_csv_preferences',
    defaultDirMode: 'exe_data',
    subdirMode: 'function-name',
    // 由后端 `GhFuncFixIdx::name()` 决定，前端仅用于预览展示
    functionNameTable: {
      0: 'ADT',
      1: 'HR',
      2: 'SPO2',
      3: 'HRV',
      4: 'GNADT',
      5: 'IRNADT',
    },
    fileNameTemplate: '{dir}/gh3036_{functionName}_{YYYYMMDD}-{HHmmss}_{index}.csv',
    infoRow: true,
    supportsForceNewFile: true,
    supportsIdleClose: true,
    supportsChannelOverride: false,
  },

  debugSections: [
    {
      key: 'raw',
      titleKey: 'debug.sections.raw',
      commandKeys: [],
      defaultOpen: true,
    },
  ],

  factory: {
    test: 'full',
    threshold: 'full',
    // 与 `config/factory/factory_config_GH3036.yaml` + 寄存器文件约定一致
    prerequisites: [
      { labelKey: 'factory.prereqThreshold', value: 'factory_config_*.yaml' },
      { labelKey: 'factory.prereqRegisters', value: '*.config / *.ini' },
      { labelKey: 'factory.prereqDir', value: 'config/factory' },
    ],
  },
  deviceNameHints: ['GH3036', 'GH3X2X'],
};

