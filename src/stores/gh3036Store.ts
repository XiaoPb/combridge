import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { 
  Gh3036ChannelConfig, 
  Gh3036CsvConfig, 
  Gh3036RpcCommand,
  FactoryTestStep, 
  FactoryTestStatus, 
  FactoryTestStepResult,
  FactoryTestResult,
  ConfigValidationResult,
  FactoryTestProgressEvent,
  FactoryThresholdConfig,
  FactoryEvaluationResult,
  ThresholdConfigValidation
} from '../api/types';
import { DEFAULT_CSV_IDLE_CLOSE_SECS } from '../api/types';
import { gh3036Api, factoryTestApi } from '../api/gh3036';
import { preferencesApi, type Gh3036ChannelPreferences } from '../api/tauri';
import { decodePayload, type EventBusEvent } from '../utils/msgpack';
import type { Gh3036FramePayload, Gh3036FramesPayload, Gh3036RefDataPayload } from '../api/events';
import { getCurrentTimeString } from '../utils/helpers';
import { useConfigStore } from './configStore';
import { mergeGh3036Frames } from './gh3036FrameBuffer';
import {
  encodeGh3036FunctionBits,
  SAMPLE_CTRL_START,
  SAMPLE_CTRL_STOP,
} from '../devices/gh3036Sampling';
import { hasFactoryTestResult } from './factoryTestState';
import i18n from '../i18n';
import { formatErrorMessage } from '../utils/errorMessage';
import type { ChartGroupConfig } from '../pages/Waveform/chartGroup';

const getTs = (): string => {
  const state = useConfigStore.getState();
  const timezone = state._hasHydrated ? state.settings.timezone : 'Asia/Shanghai';
  return getCurrentTimeString(timezone);
};

export type Gh3036EventData = {
  event_type: string;
  timestamp: number;
  data: Record<string, unknown>;
};

export type Gh3036FrameEventData = Gh3036FramePayload;

export type Gh3036ChannelConfigState = {
  connectionType: string;
  serialPort: string;
  bleDevice: string;
  txChar: string;
  rxChar: string;
  txCharManuallyEdited: boolean;
  rxCharManuallyEdited: boolean;
};

interface Gh3036State {
  isInitialized: boolean;
  isLoading: boolean;
  error: string | null;
  
  channelConfig: Gh3036ChannelConfigState;
  
  txChannel: Gh3036ChannelConfig | null;
  rxChannel: Gh3036ChannelConfig | null;
  
  csvConfig: Gh3036CsvConfig;
  
  rpcCommands: Gh3036RpcCommand[];
  expandedCommand: string | null;
  
  frameData: Gh3036FramePayload[];
  maxFrameCount: number;
  
  eventData: Gh3036EventData[];
  maxEventCount: number;
  
  framesData: Map<number, Gh3036FramesPayload>;
  maxFramesCount: number;
  
  refData: {
    hrValues: number[];
    hrCount: number;
    hrValid: boolean;
    hrvValues: number[];
    hrvCount: number;
    hrvValid: boolean;
    spo2Values: number[];
    spo2Count: number;
    spo2Valid: boolean;
    timestamp: number;
  };
  
  vitalSigns: {
    hr: number | null;
    hrConfidence: number | null;
    hrSnr: number | null;
    hrRef: number[];
    spo2: number | null;
    spo2RValue: number | null;
    spo2Confidence: number | null;
    spo2ConfidenceLevel: number | null;
    spo2Ref: number[];
    hrvRri: number[];
    hrvConfidence: number | null;
    hrvRriCount: number | null;
    hrvRef: number[];
    adt: number | null;
    adtConfidence: number | null;
    gnadt: number | null;
    gnadtConfidence: number | null;
  };

  chartGroups: ChartGroupConfig[];
  selectedFunctionId: number | null;
  
  chartLegendSelected: Record<string, boolean>;
  ipdRawDataType: 'ipd' | 'rawdata';
  displayDurationSeconds: number;

  sampleRateConfig: Record<number, number>;
  
  isLinked: boolean;

  /** 帧流看门狗状态：true 表示宿主侧超过阈值未收到帧（设备可能已停止采样） */
  streamStalled: boolean;
  
  eventListeners: {
    event?: UnlistenFn;
    frame?: UnlistenFn;
    deviceDisconnected?: UnlistenFn;
    factoryTest?: UnlistenFn;
  };
  
  _factoryTestSubscribing: boolean;
  factoryTestListenerId: number;
  
  rpcConfig: {
    workMode: string;
    command: string;
    writeRegAddr: string;
    writeRegValue: string;
    readRegAddr: string;
    readRegValue: string;
    configPath: string;
    selectedFunctions: string[];
    isRunning: boolean;
    factoryMode: string;
    factoryResult: string;
    version: string;
    versionType: number;
  };
  
  factoryTest: {
    status: FactoryTestStatus;
    currentStep: FactoryTestStep;
    progress: number;
    message: string;
    configDir: string;
    configValidation: ConfigValidationResult | null;
    stepResults: FactoryTestStepResult[];
    result: FactoryTestResult | null;
    isRunning: boolean;
    thresholdConfig: FactoryThresholdConfig | null;
    thresholdValidation: ThresholdConfigValidation | null;
    evaluationResult: FactoryEvaluationResult | null;
  };
  
  setIsInitialized: (value: boolean) => void;
  setIsLoading: (value: boolean) => void;
  setError: (error: string | null) => void;
  
  setTxChannel: (config: Gh3036ChannelConfig | null) => void;
  setRxChannel: (config: Gh3036ChannelConfig | null) => void;
  
  setCsvConfig: (config: Gh3036CsvConfig) => void;
  
  setRpcCommands: (commands: Gh3036RpcCommand[]) => void;
  setExpandedCommand: (key: string | null) => void;
  
  addFrameData: (frame: Gh3036FramePayload) => void;
  clearFrameData: () => void;
  
  addEventData: (event: Gh3036EventData) => void;
  clearEventData: () => void;
  
  addFramesData: (frames: Gh3036FramesPayload) => void;
  clearWaveformData: () => void;
  
  updateRefData: (refData: Gh3036RefDataPayload) => void;
  
  setChartGroups: (groups: ChartGroupConfig[]) => void;
  setSelectedFunctionId: (id: number | null) => void;
  setChartLegendSelected: (selected: Record<string, boolean>) => void;
  setIpdRawDataType: (type: 'ipd' | 'rawdata') => void;
  setDisplayDurationSeconds: (seconds: number) => void;
  setMaxFramesCount: (count: number) => void;
  setSampleRateConfig: (config: Record<number, number>) => void;
  
  setIsLinked: (value: boolean) => void;

  setStreamStalled: (value: boolean) => void;
  
  setRpcConfig: (config: Partial<Gh3036State['rpcConfig']>) => void;
  
  initialize: () => Promise<void>;
  loadChannels: () => Promise<void>;
  loadCsvConfig: () => Promise<void>;
  loadRpcCommands: () => Promise<void>;
  
  loadChannelConfig: () => Promise<void>;
  updateChannelConfig: (config: Partial<Gh3036ChannelConfigState>) => Promise<void>;
  
  setTxCharManuallyEdited: (edited: boolean) => void;
  setRxCharManuallyEdited: (edited: boolean) => void;
  
  configureTxChannel: (channelType: 'serial' | 'ble', deviceId: string, characteristicUuid?: string) => Promise<boolean>;
  configureRxChannel: (channelType: 'serial' | 'ble', deviceId: string, characteristicUuid?: string) => Promise<boolean>;
  
  updateCsvConfig: (enabled: boolean, outputDir: string, idleCloseSecs: number) => Promise<boolean>;
  
  sendData: (data: number[]) => Promise<boolean>;
  
  executeRpc: (commandKey: string, params: string[]) => Promise<number[]>;

  /**
   * 采样启停（本轮新增）：把 RPC `S <funcBits> <0|1>` 收敛成一个 action。
   *
   * 之前这段逻辑只存在于 `Gh3036RpcList.tsx` 的行内处理函数里，监控页无法复用。
   * 未勾选功能时不发命令、直接返回 false（与既有行为一致）。
   * 命令失败会抛错，由调用方提示。
   */
  toggleSampling: (start: boolean) => Promise<boolean>;

  /** 采样命令是否在途（互斥用，监控页与 RPC 页共享） */
  samplingInFlight: boolean;

  /**
   * 本次采样使用的功能位。
   *
   * 停止时必须复用它而不是重新读当前勾选 —— 采样期间用户可能改过功能多选，
   * 用新勾选去停会关错功能，造成「UI 已停止但设备仍在推数据」。
   */
  runningFuncBits: number | null;
  subscribeEvents: () => Promise<void>;
  unsubscribeEvents: () => void;
  loadLibraryStatus: () => Promise<void>;
  
  setFactoryTestStatus: (status: FactoryTestStatus) => void;
  setFactoryTestStep: (step: FactoryTestStep) => void;
  setFactoryTestProgress: (progress: number, message: string) => void;
  setFactoryTestConfigDir: (configDir: string) => void;
  setFactoryTestConfigValidation: (validation: ConfigValidationResult | null) => void;
  addFactoryTestStepResult: (result: FactoryTestStepResult) => void;
  setFactoryTestResult: (result: FactoryTestResult | null) => void;
  resetFactoryTest: () => void;
  startFactoryTest: () => Promise<void>;
  stopFactoryTest: () => Promise<void>;
  continueFactoryTest: () => Promise<void>;
  setFactoryTestConfigDirAsync: (configDir: string) => Promise<void>;
  validateFactoryTestConfig: () => Promise<void>;
  subscribeFactoryTestEvents: (listenerId?: number) => Promise<void>;
  unsubscribeFactoryTestEvents: (listenerId?: number) => void;
  setThresholdConfig: (config: FactoryThresholdConfig | null) => void;
  setThresholdValidation: (validation: ThresholdConfigValidation | null) => void;
  setEvaluationResult: (result: FactoryEvaluationResult | null) => void;
  loadThresholdConfig: () => Promise<void>;
  validateThresholdConfig: () => Promise<void>;
  loadEvaluationResult: () => Promise<void>;
}

export const useGh3036Store = create<Gh3036State>()(
  persist(
    (set, get) => ({
      isInitialized: false,
      isLoading: false,
      error: null,
      
      channelConfig: {
        connectionType: 'ble',
        serialPort: '',
        bleDevice: '',
        txChar: '00000004-0000-1000-8000-00805f9b34fb',
        rxChar: '00000003-0000-1000-8000-00805f9b34fb',
        txCharManuallyEdited: false,
        rxCharManuallyEdited: false,
      },
      
      txChannel: null,
      rxChannel: null,
      
      csvConfig: {
        enabled: true,
        output_dir: '.',
        idle_close_secs: DEFAULT_CSV_IDLE_CLOSE_SECS,
      },
  
  rpcCommands: [],
  expandedCommand: null,
  
  frameData: [],
  maxFrameCount: 1000,
  
  eventData: [],
  maxEventCount: 500,
  
  framesData: new Map(),
  maxFramesCount: 100,

  refData: {
    hrValues: [],
    hrCount: 0,
    hrValid: false,
    hrvValues: [],
    hrvCount: 0,
    hrvValid: false,
    spo2Values: [],
    spo2Count: 0,
    spo2Valid: false,
    timestamp: 0,
  },
  
  vitalSigns: {
    hr: null,
    hrConfidence: null,
    hrSnr: null,
    hrRef: [],
    spo2: null,
    spo2RValue: null,
    spo2Confidence: null,
    spo2ConfidenceLevel: null,
    spo2Ref: [],
    hrvRri: [],
    hrvConfidence: null,
    hrvRriCount: null,
    hrvRef: [],
    adt: null,
    adtConfidence: null,
    gnadt: null,
    gnadtConfidence: null,
  },

  chartGroups: [],
  selectedFunctionId: null,
  chartLegendSelected: {},
  ipdRawDataType: 'ipd',
  displayDurationSeconds: 10,

  sampleRateConfig: {
    0: 5,
    1: 25,
    2: 25,
    3: 25,
    4: 25,
  },
  
  isLinked: false,

  streamStalled: false,
  
  eventListeners: {},
  
  _factoryTestSubscribing: false,
  factoryTestListenerId: 0,
  
  rpcConfig: {
    workMode: '0',
    command: 'idle',
    writeRegAddr: '0000',
    writeRegValue: '0000',
    readRegAddr: '0000',
    readRegValue: '0000',
    configPath: '',
    selectedFunctions: [],
    isRunning: false,
    factoryMode: '',
    factoryResult: '-',
    version: '-',
    versionType: 1,
  },

  samplingInFlight: false,
  runningFuncBits: null,
  
  factoryTest: {
    status: 'idle',
    currentStep: 'idle',
    progress: 0,
    message: '',
    configDir: '',
    configValidation: null,
    stepResults: [],
    result: null,
    isRunning: false,
    thresholdConfig: null,
    thresholdValidation: null,
    evaluationResult: null,
  },
  
  setIsInitialized: (value) => set({ isInitialized: value }),
  setIsLoading: (value) => set({ isLoading: value }),
  setError: (error) => set({ error }),
  
  setTxChannel: (config) => set({ txChannel: config }),
  setRxChannel: (config) => set({ rxChannel: config }),
  
  setCsvConfig: (config) => set({ csvConfig: config }),
  
  setRpcCommands: (commands) => set({ rpcCommands: commands }),
  setExpandedCommand: (key) => set({ expandedCommand: key }),
  
  addFrameData: (frame) => {
    const { frameData, maxFrameCount } = get();
    const newData = [...frameData, frame];
    if (newData.length > maxFrameCount) {
      newData.splice(0, newData.length - maxFrameCount);
    }
    set({ frameData: newData });
  },
  
  clearFrameData: () => set({ frameData: [] }),
  
  addEventData: (event) => {
    const { eventData, maxEventCount } = get();
    const newData = [...eventData, event];
    if (newData.length > maxEventCount) {
      newData.splice(0, newData.length - maxEventCount);
    }
    set({ eventData: newData });
  },
  
  clearEventData: () => set({ eventData: [] }),
  
  addFramesData: (frames) => {
    const { framesData, maxFramesCount, vitalSigns } = get();
    const newFramesData = new Map(framesData);

    const existing = newFramesData.get(frames.function_id);
    newFramesData.set(
      frames.function_id,
      mergeGh3036Frames(existing, frames, maxFramesCount)
    );

    let newVitalSigns = { ...vitalSigns };
    if (frames.algo_results.length > 0 && frames.algo_results[0].length > 0) {
      const lastAlgoResult = frames.algo_results[frames.algo_results.length - 1];
      switch (frames.function_id) {
        case 1:
          newVitalSigns = { 
            ...newVitalSigns, 
            hr: lastAlgoResult[0] ?? null,
            hrConfidence: lastAlgoResult[1] ?? null,
            hrSnr: lastAlgoResult[2] ?? null,
          };
          break;
        case 2:
          newVitalSigns = { 
            ...newVitalSigns, 
            spo2: lastAlgoResult[0] ?? null,
            spo2RValue: lastAlgoResult[1] ?? null,
            spo2Confidence: lastAlgoResult[2] ?? null,
            spo2ConfidenceLevel: lastAlgoResult[3] ?? null,
          };
          break;
        case 3: {
          const rriCount = lastAlgoResult[5] ?? 0;
          const rriValues = [
            lastAlgoResult[0] ?? 0,
            lastAlgoResult[1] ?? 0,
            lastAlgoResult[2] ?? 0,
            lastAlgoResult[3] ?? 0,
          ];
          const hrvRri = rriValues.map((val, idx) => idx < rriCount ? val : 0);
          newVitalSigns = { 
            ...newVitalSigns, 
            hrvRri,
            hrvConfidence: lastAlgoResult[4] ?? null,
            hrvRriCount: rriCount,
          };
          break;
        }
        case 0:
          newVitalSigns = { 
            ...newVitalSigns, 
            adt: lastAlgoResult[0] ?? null,
            adtConfidence: lastAlgoResult[1] ?? null,
          };
          break;
        case 4:
          newVitalSigns = { 
            ...newVitalSigns, 
            gnadt: lastAlgoResult[0] ?? null,
            gnadtConfidence: lastAlgoResult[1] ?? null,
          };
          break;
      }
    }

    set({
      framesData: newFramesData,
      vitalSigns: newVitalSigns,
      selectedFunctionId: get().selectedFunctionId ?? frames.function_id
    });
  },
  
  clearWaveformData: () => set({
    framesData: new Map(),
    chartGroups: [],
    selectedFunctionId: null,
    vitalSigns: {
      hr: null,
      hrConfidence: null,
      hrSnr: null,
      hrRef: [],
      spo2: null,
      spo2RValue: null,
      spo2Confidence: null,
      spo2ConfidenceLevel: null,
      spo2Ref: [],
      hrvRri: [],
      hrvConfidence: null,
      hrvRriCount: null,
      hrvRef: [],
      adt: null,
      adtConfidence: null,
      gnadt: null,
      gnadtConfidence: null,
    },
    refData: {
      hrValues: [],
      hrCount: 0,
      hrValid: false,
      hrvValues: [],
      hrvCount: 0,
      hrvValid: false,
      spo2Values: [],
      spo2Count: 0,
      spo2Valid: false,
      timestamp: 0,
    },
  }),
  
  updateRefData: (refData) => {
    const { vitalSigns } = get();
    const newVitalSigns = { ...vitalSigns };
    
    if (refData.hr_valid && refData.hr_count > 0) {
      newVitalSigns.hrRef = refData.hr_values.slice(0, refData.hr_count);
    } else {
      newVitalSigns.hrRef = [];
    }
    
    if (refData.hrv_valid && refData.hrv_count > 0) {
      newVitalSigns.hrvRef = refData.hrv_values.slice(0, refData.hrv_count);
    } else {
      newVitalSigns.hrvRef = [];
    }
    
    if (refData.spo2_valid && refData.spo2_count > 0) {
      newVitalSigns.spo2Ref = refData.spo2_values.slice(0, refData.spo2_count);
    } else {
      newVitalSigns.spo2Ref = [];
    }
    
    set({ 
      refData: {
        hrValues: refData.hr_values,
        hrCount: refData.hr_count,
        hrValid: refData.hr_valid,
        hrvValues: refData.hrv_values,
        hrvCount: refData.hrv_count,
        hrvValid: refData.hrv_valid,
        spo2Values: refData.spo2_values,
        spo2Count: refData.spo2_count,
        spo2Valid: refData.spo2_valid,
        timestamp: refData.timestamp,
      },
      vitalSigns: newVitalSigns,
    });
  },
  
  setChartGroups: (groups) => set({ chartGroups: groups }),
  setSelectedFunctionId: (id) => set({ selectedFunctionId: id }),
  setChartLegendSelected: (selected) => set({ chartLegendSelected: selected }),
  setIpdRawDataType: (type) => set({ ipdRawDataType: type }),
  setDisplayDurationSeconds: (seconds) => set({ displayDurationSeconds: seconds }),
  setMaxFramesCount: (count) => set({ maxFramesCount: count }),

  setSampleRateConfig: (config) => set({ sampleRateConfig: config }),
  
  setIsLinked: (value) => set({ isLinked: value }),

  setStreamStalled: (value) => set({ streamStalled: value }),
  
  setRpcConfig: (config) => set((state) => ({
    rpcConfig: { ...state.rpcConfig, ...config },
  })),
  
  initialize: async () => {
    const { isInitialized, isLoading } = get();
    if (isInitialized || isLoading) {
      return;
    }
    
    set({ isLoading: true, error: null });
    try {
      await gh3036Api.init();
      set({ isInitialized: true });
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.initialize'));
      set({ error: errorMsg });
    } finally {
      set({ isLoading: false });
    }
  },
  
  loadChannels: async () => {
    try {
      const { tx, rx } = await gh3036Api.getChannels();
      set({ txChannel: tx, rxChannel: rx });
    } catch (err) {
      console.error('加载通道配置失败:', err);
    }
  },
  
  loadCsvConfig: async () => {
    try {
      const prefs = await preferencesApi.get();
      const gh3036Csv = prefs.gh3036Csv;
      if (gh3036Csv) {
        set({
          csvConfig: {
            enabled: gh3036Csv.enabled ?? true,
            output_dir: gh3036Csv.outputDir || '.',
            idle_close_secs: gh3036Csv.idleCloseSecs ?? DEFAULT_CSV_IDLE_CLOSE_SECS,
          },
        });
      }
    } catch (err) {
      console.error('加载CSV配置失败:', err);
    }
  },
  
  loadRpcCommands: async () => {
    try {
      const commands = await gh3036Api.getRpcCommands();
      set({ rpcCommands: commands });
    } catch (err) {
      console.error('加载RPC命令失败:', err);
    }
  },
  
  loadChannelConfig: async () => {
    try {
      const prefs = await preferencesApi.get();
      const gh3036Channel = prefs.gh3036_channel;
      if (gh3036Channel) {
        set({
          channelConfig: {
            connectionType: gh3036Channel.connection_type || 'serial',
            serialPort: gh3036Channel.serial_port || '',
            bleDevice: gh3036Channel.ble_device || '',
            txChar: gh3036Channel.tx_char || '00000004-0000-1000-8000-00805f9b34fb',
            rxChar: gh3036Channel.rx_char || '00000003-0000-1000-8000-00805f9b34fb',
            txCharManuallyEdited: false,
            rxCharManuallyEdited: false,
          },
        });
      }
    } catch (err) {
      console.error('加载通道配置失败:', err);
    }
  },
  
  updateChannelConfig: async (config) => {
    try {
      const currentConfig = get().channelConfig;
      const newConfig = { ...currentConfig, ...config };
      
      const prefs: Gh3036ChannelPreferences = {
        connection_type: newConfig.connectionType,
        serial_port: newConfig.serialPort,
        ble_device: newConfig.bleDevice,
        tx_char: newConfig.txChar,
        rx_char: newConfig.rxChar,
      };
      
      await preferencesApi.updateGh3036Channel(prefs);
      set({ channelConfig: newConfig });
    } catch (err) {
      console.error('保存通道配置失败:', err);
    }
  },
  
  setTxCharManuallyEdited: (edited) => set((state) => ({
    channelConfig: { ...state.channelConfig, txCharManuallyEdited: edited }
  })),
  
  setRxCharManuallyEdited: (edited) => set((state) => ({
    channelConfig: { ...state.channelConfig, rxCharManuallyEdited: edited }
  })),
  
  configureTxChannel: async (channelType, deviceId, characteristicUuid) => {
    set({ isLoading: true, error: null });
    try {
      await gh3036Api.configureTxChannel(channelType, deviceId, characteristicUuid);
      set({ 
        txChannel: {
          channel_type: channelType === 'serial' ? 'Serial' : 'Ble',
          device_id: deviceId,
          characteristic_uuid: characteristicUuid || null,
        }
      });
      return true;
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.configureTx'));
      set({ error: errorMsg });
      return false;
    } finally {
      set({ isLoading: false });
    }
  },
  
  configureRxChannel: async (channelType, deviceId, characteristicUuid) => {
    set({ isLoading: true, error: null });
    try {
      await gh3036Api.configureRxChannel(channelType, deviceId, characteristicUuid);
      set({ 
        rxChannel: {
          channel_type: channelType === 'serial' ? 'Serial' : 'Ble',
          device_id: deviceId,
          characteristic_uuid: characteristicUuid || null,
        }
      });
      return true;
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.configureRx'));
      set({ error: errorMsg });
      return false;
    } finally {
      set({ isLoading: false });
    }
  },
  
  updateCsvConfig: async (enabled, outputDir, idleCloseSecs) => {
    set({ isLoading: true, error: null });
    try {
      await preferencesApi.updateGh3036Csv({
        enabled,
        outputDir: outputDir,
        idleCloseSecs,
      });
      set({ 
        csvConfig: { enabled, output_dir: outputDir, idle_close_secs: idleCloseSecs }
      });
      return true;
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.updateCsv'));
      set({ error: errorMsg });
      return false;
    } finally {
      set({ isLoading: false });
    }
  },
  
  sendData: async (data) => {
    set({ error: null });
    try {
      await gh3036Api.sendData(data);
      return true;
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.sendData'));
      set({ error: errorMsg });
      return false;
    }
  },
  
  executeRpc: async (commandKey, params) => {
    set({ isLoading: true, error: null });
    try {
      return await gh3036Api.executeRpc(commandKey, params);
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.executeRpc'));
      set({ error: errorMsg });
      // 不吞错：把格式化后的错误抛给调用方。
      // 原先这里 return null，导致"命令执行异常"和"设备返回空数组"无法区分，
      // 排查链路问题时极易误判为设备没响应。
      throw new Error(errorMsg);
    } finally {
      set({ isLoading: false });
    }
  },
  
  toggleSampling: async (start) => {
    const { rpcConfig, executeRpc, samplingInFlight, runningFuncBits } = get();
    // 互斥：连点两次或监控页与 RPC 页同时点，都会下发重复的 S 命令，
    // 后到的那条会覆盖 isRunning，且失败顺序不确定
    if (samplingInFlight) return false;

    // 停止时必须用「当初启动的那组功能位」：RPC 页的功能多选在采样期间可编辑，
    // 若用当前勾选去停，会去关一组从未开启的功能，真正在跑的那组继续推数据，
    // 而 UI 已经显示已停止 —— 状态与设备脱节。
    const funcBits = start
      ? encodeGh3036FunctionBits(rpcConfig.selectedFunctions)
      : (runningFuncBits ?? encodeGh3036FunctionBits(rpcConfig.selectedFunctions));
    if (funcBits === 0) {
      // 与既有行为一致：没勾选功能就不发命令
      return false;
    }

    set({ samplingInFlight: true });
    try {
      await executeRpc('S', [
        funcBits.toString(),
        start ? SAMPLE_CTRL_START : SAMPLE_CTRL_STOP,
      ]);
      set((state) => ({
        rpcConfig: { ...state.rpcConfig, isRunning: start },
        runningFuncBits: start ? funcBits : null,
      }));
      return true;
    } catch {
      // executeRpc 已经把格式化后的错误写进 state.error 并抛出
      return false;
    } finally {
      set({ samplingInFlight: false });
    }
  },

  subscribeEvents: async () => {
    const { eventListeners } = get();
    
    if (eventListeners.deviceDisconnected) {
      console.debug('[Gh3036Store] 事件已订阅，跳过重复订阅');
      return;
    }
    
    try {
      const deviceDisconnectedUnlisten = await listen<EventBusEvent>('event-bus', (event) => {
        const { topic } = event.payload;
        
        if (topic === 'serial:disconnected' || topic === 'ble:disconnected') {
          try {
            type DeviceDisconnectedPayload = { port_name?: string; address?: string };
            const parsed = decodePayload<DeviceDisconnectedPayload>(event.payload);
            const deviceId = parsed.port_name || parsed.address;
            
            if (deviceId) {
              const { txChannel, rxChannel } = get();
              
              if (txChannel?.device_id === deviceId) {
                set({ txChannel: null });
              }

              if (rxChannel?.device_id === deviceId) {
                set({ rxChannel: null });
              }
            }
          } catch (err) {
            console.error('[Gh3036Store] Failed to decode device disconnected payload:', err);
          }
        }
      });
      
      set({ 
        eventListeners: { 
          deviceDisconnected: deviceDisconnectedUnlisten,
        } 
      });
    } catch (err) {
      console.error('订阅事件失败:', err);
    }
  },
  
  unsubscribeEvents: () => {
    const { eventListeners } = get();
    
    if (eventListeners.deviceDisconnected) {
      eventListeners.deviceDisconnected();
    }
    if (eventListeners.factoryTest) {
      eventListeners.factoryTest();
    }
    
    set({ eventListeners: {} });
  },
  
  loadLibraryStatus: async () => {
    try {
      const status = await gh3036Api.getLibraryStatus();
      set({ 
        isLinked: status.isLinked, 
        isInitialized: status.isInitialized 
      });
    } catch (err) {
      console.error('加载库状态失败:', err);
    }
  },
  
  setFactoryTestStatus: (status) => set((state) => ({
    factoryTest: { ...state.factoryTest, status },
  })),
  
  setFactoryTestStep: (step) => set((state) => ({
    factoryTest: { ...state.factoryTest, currentStep: step },
  })),
  
  setFactoryTestProgress: (progress, message) => set((state) => ({
    factoryTest: { ...state.factoryTest, progress, message },
  })),
  
  setFactoryTestConfigDir: (configDir) => set((state) => ({
    factoryTest: { ...state.factoryTest, configDir },
  })),
  
  setFactoryTestConfigValidation: (validation) => set((state) => ({
    factoryTest: { ...state.factoryTest, configValidation: validation },
  })),
  
  addFactoryTestStepResult: (result) => set((state) => ({
    factoryTest: {
      ...state.factoryTest,
      stepResults: [...state.factoryTest.stepResults, result],
    },
  })),
  
  setFactoryTestResult: (result) => set((state) => ({
    factoryTest: { ...state.factoryTest, result },
  })),
  
  resetFactoryTest: () => {
    set((state) => ({
      factoryTest: {
        ...state.factoryTest,
        status: 'idle',
        currentStep: 'idle',
        progress: 0,
        message: '',
        stepResults: [],
        result: null,
        isRunning: false,
      },
    }));
  },
  
  startFactoryTest: async () => {
    set((state) => ({
      factoryTest: {
        ...state.factoryTest,
        status: 'running',
        isRunning: true,
        stepResults: [],
        result: null,
        message: '正在启动产测...',
      },
    }));

    try {
      await factoryTestApi.start();
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.startFactoryTest'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          status: 'failed',
          isRunning: false,
          message: errorMsg,
        },
      }));
    }
  },
  
  stopFactoryTest: async () => {
    try {
      await factoryTestApi.stop();
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          status: 'stopped',
          isRunning: false,
          message: '产测已停止',
        },
      }));
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.stopFactoryTest'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          message: errorMsg,
        },
      }));
    }
  },
  
  continueFactoryTest: async () => {
    try {
      await factoryTestApi.continue();
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          status: 'running',
          message: '继续产测...',
        },
      }));
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.continueFactoryTest'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          status: 'failed',
          message: errorMsg,
        },
      }));
    }
  },
  
  setFactoryTestConfigDirAsync: async (configDir) => {
    try {
      await factoryTestApi.setConfigDir(configDir);
      set((state) => ({
        factoryTest: { 
          ...state.factoryTest, 
          configDir,
          thresholdConfig: null,
          thresholdValidation: null,
        },
      }));
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.setConfigDir'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          message: errorMsg,
        },
      }));
    }
  },
  
  validateFactoryTestConfig: async () => {
    try {
      const validation = await factoryTestApi.validateConfig();
      set((state) => ({
        factoryTest: { ...state.factoryTest, configValidation: validation },
      }));
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.validateConfig'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          configValidation: {
            base_noise_config: null,
            ppg_noise_config: null,
            lpctr_config: null,
            lplctr_config: null,
            errors: [errorMsg],
            is_valid: false,
          },
        },
      }));
    }
  },
  
  subscribeFactoryTestEvents: async (listenerId?: number) => {
    const { eventListeners, _factoryTestSubscribing } = get();
    const subscribeId = listenerId ?? get().factoryTestListenerId + 1;
    
    if (eventListeners.factoryTest) {
      return;
    }

    if (_factoryTestSubscribing) {
      return;
    }
    
    set({ _factoryTestSubscribing: true, factoryTestListenerId: subscribeId });

    try {
      const factoryTestUnlisten = await listen<EventBusEvent>('event-bus', (event) => {
        const recvTs = getTs();
        const topic = event.payload.topic;

        if (topic === 'gh3036:factory_test_progress') {
          try {
            const progressEvent = decodePayload<FactoryTestProgressEvent>(event.payload);
            
            set((state) => ({
              factoryTest: {
                ...state.factoryTest,
                currentStep: progressEvent.current_step,
                status: progressEvent.status,
                progress: progressEvent.progress,
                message: progressEvent.message,
              },
            }));
            
            if (progressEvent.step_result) {
              get().addFactoryTestStepResult(progressEvent.step_result);
            }
            
            if (hasFactoryTestResult(progressEvent.status)) {
              set((state) => ({
                factoryTest: {
                  ...state.factoryTest,
                  isRunning: false,
                },
              }));
              
              Promise.all([
                factoryTestApi.getResult(),
                factoryTestApi.getEvaluationResult(),
              ]).then(([result, evaluationResult]) => {
                set((state) => ({
                  factoryTest: {
                    ...state.factoryTest,
                    result,
                    evaluationResult,
                  },
                }));
              }).catch((err) => {
                console.error(`[${getTs()}] [Gh3036Store] 获取产测终态结果失败:`, err);
              });
            }
          } catch (err) {
            console.error(`[${recvTs}] [Gh3036Store] 产测进度事件解码失败:`, err, 'raw payload:', event.payload);
          }
        }
      });
      
      if (!get()._factoryTestSubscribing || get().factoryTestListenerId !== subscribeId) {
        factoryTestUnlisten();
        return;
      }

      set((state) => ({
        eventListeners: {
          ...state.eventListeners,
          factoryTest: factoryTestUnlisten,
        },
        _factoryTestSubscribing: false,
      }));
    } catch (err) {
      set({ _factoryTestSubscribing: false });
      console.error(`[${getTs()}] [Gh3036Store] 订阅产测事件失败:`, err);
    }
  },
  
  unsubscribeFactoryTestEvents: (listenerId?: number) => {
    const { eventListeners, factoryTestListenerId } = get();
    
    if (listenerId !== undefined && listenerId !== factoryTestListenerId) {
      return;
    }

    set({ _factoryTestSubscribing: false });

    if (eventListeners.factoryTest) {
      eventListeners.factoryTest();
      set((state) => ({
        eventListeners: {
          ...state.eventListeners,
          factoryTest: undefined,
        },
        factoryTestListenerId: 0,
      }));
    }
  },
  
  setThresholdConfig: (config) => set((state) => ({
    factoryTest: { ...state.factoryTest, thresholdConfig: config },
  })),
  
  setThresholdValidation: (validation) => set((state) => ({
    factoryTest: { ...state.factoryTest, thresholdValidation: validation },
  })),
  
  setEvaluationResult: (result) => set((state) => ({
    factoryTest: { ...state.factoryTest, evaluationResult: result },
  })),
  
  loadThresholdConfig: async () => {
    try {
      const config = await factoryTestApi.getThresholdConfig();
      set((state) => ({
        factoryTest: { ...state.factoryTest, thresholdConfig: config },
      }));
    } catch (err) {
      console.error('[Gh3036Store] 加载卡控配置失败:', err);
    }
  },
  
  validateThresholdConfig: async () => {
    try {
      const validation = await factoryTestApi.validateThresholdConfig();
      set((state) => ({
        factoryTest: { ...state.factoryTest, thresholdValidation: validation },
      }));
    } catch (err) {
      const errorMsg = formatErrorMessage(err, i18n.t('gh3036:errors.validateThreshold'));
      set((state) => ({
        factoryTest: {
          ...state.factoryTest,
          thresholdValidation: {
            is_valid: false,
            errors: [errorMsg],
            warnings: [],
            tests_status: {
              base_noise: { enabled: false, has_global_threshold: false, channel_rules_count: 0 },
              ppg_noise: { enabled: false, has_global_threshold: false, channel_rules_count: 0 },
              lpctr: { enabled: false, has_global_threshold: false, channel_rules_count: 0 },
              lplctr: { enabled: false, has_global_threshold: false, channel_rules_count: 0 },
            },
          },
        },
      }));
    }
  },
  
  loadEvaluationResult: async () => {
    try {
      const result = await factoryTestApi.getEvaluationResult();
      set((state) => ({
        factoryTest: { ...state.factoryTest, evaluationResult: result },
      }));
    } catch (err) {
      console.error('[Gh3036Store] 加载判断结果失败:', err);
    }
  },
}),
{
  name: 'gh3036-chart-settings',
  partialize: (state) => ({
    chartLegendSelected: state.chartLegendSelected ? { ...state.chartLegendSelected } : {},
    ipdRawDataType: state.ipdRawDataType || 'ipd',
    displayDurationSeconds: state.displayDurationSeconds || 10,
    maxFramesCount: state.maxFramesCount || 100,
    sampleRateConfig: state.sampleRateConfig || { 0: 5, 1: 25, 2: 25, 3: 25, 4: 25 },
  }),
  merge: (persisted, current) => ({
    ...current,
    chartLegendSelected: (persisted as { chartLegendSelected?: Record<string, boolean> })?.chartLegendSelected || {},
    ipdRawDataType: (persisted as { ipdRawDataType?: 'ipd' | 'rawdata' })?.ipdRawDataType || 'ipd',
    displayDurationSeconds: (persisted as { displayDurationSeconds?: number })?.displayDurationSeconds || 10,
    maxFramesCount: (persisted as { maxFramesCount?: number })?.maxFramesCount || 100,
    sampleRateConfig: (persisted as { sampleRateConfig?: Record<number, number> })?.sampleRateConfig || { 0: 5, 1: 25, 2: 25, 3: 25, 4: 25 },
  }),
}
  )
);
