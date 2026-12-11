import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { open } from '@tauri-apps/plugin-dialog';
import { message } from 'antd';

import { gh3220Api } from '../../api/gh3220';
import { onTopic } from '../../api/events';
import type {
  FactoryChannelEvaluation as FactoryChannelEvaluationView,
  Gh3220FactoryProgress,
  Gh3220FactoryResult,
  Gh3220FactoryStatus,
  Gh3220ValidateReport,
} from '../../types/gh3220';
import type {
  FactoryResultModel,
  ChannelEvaluationView,
  MeasureKey,
} from '../../components/device/parts/FactoryResultPanel';
import type {
  ConfigFieldSpec,
  FactoryProgressView,
  FactoryRunStatus,
  FactoryTestAdapter,
  FactoryValidationView,
} from '../../components/device/parts/factoryAdapter';
import { formatErrorMessage } from '../../utils/errorMessage';

const TERMINAL_STATUSES: Gh3220FactoryStatus[] = ['completed', 'failed', 'stopped'];
const MEASURE_KEYS: MeasureKey[] = ['base_noise', 'ppg_noise', 'lpctr', 'lplctr'];

/** 与后端 `FACTORY_PROGRESS_TOPIC` 一致 */
const FACTORY_PROGRESS_TOPIC = 'gh3220:factory_test_progress';

/** 随包/可从仓库获取的卡控配置名（与后端白名单一致） */
const FACTORY_CONFIG_NAME = 'factory_config_GH3220.yaml';

const IDLE_PROGRESS: FactoryProgressView = { status: 'idle', progress: 0 };

/**
 * GH3220 产测适配器。
 *
 * 只做三件事：调用 `gh3220Api`、维护轮询状态、把结果映射成共享视图模型。
 * 布局与交互全部在 `FactoryTestView` 里，本文件不写任何 JSX。
 */
export function useGh3220FactoryAdapter(): FactoryTestAdapter {
  const { t } = useTranslation('gh3220');

  const [configPath, setConfigPath] = useState<string | null>(null);
  const [configDir, setConfigDir] = useState<string | null>(null);
  const [report, setReport] = useState<Gh3220ValidateReport | null>(null);
  const [progress, setProgress] = useState<Gh3220FactoryProgress | null>(null);
  const [result, setResult] = useState<Gh3220FactoryResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [validating, setValidating] = useState(false);
  const [starting, setStarting] = useState(false);
  const [durationMs, setDurationMs] = useState<number | null>(null);

  const inputs = useRef<{ config: string | null; dir: string | null }>({
    config: null,
    dir: null,
  });
  const alive = useRef(true);
  const inFlight = useRef(false);
  const pollTimer = useRef<number | null>(null);
  const validationVersion = useRef(0);
  const resultVersion = useRef(0);
  const activeRun = useRef(false);

  const computeMode = report?.computeMode ?? null;
  const isMcu = computeMode === 'mcu';
  const modeKnown = computeMode !== null;
  const status = progress?.status ?? 'idle';
  const running =
    starting || status === 'running' || status === 'waiting_for_environment_switch';

  const stopPolling = useCallback(() => {
    if (pollTimer.current !== null) {
      window.clearInterval(pollTimer.current);
      pollTimer.current = null;
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      stopPolling();
    };
  }, [stopPolling]);

  const loadResult = useCallback(async () => {
    const version = resultVersion.current;
    try {
      const next = await gh3220Api.factoryTestGetResult();
      if (alive.current && version === resultVersion.current && !activeRun.current) {
        setResult(next ?? null);
        setDurationMs(null);
      }
    } catch (err) {
      if (alive.current && version === resultVersion.current) {
        setError(formatErrorMessage(err, t('factory.runFailed')));
      }
    }
  }, [t]);

  /** 拉一次后端状态（在途去重，避免轮询堆积） */
  const syncStatus = useCallback(async () => {
    if (inFlight.current) return null;
    inFlight.current = true;
    try {
      const version = resultVersion.current;
      const next = await gh3220Api.factoryTestStatus();
      if (!alive.current || version !== resultVersion.current) return null;
      setProgress(next);
      if (TERMINAL_STATUSES.includes(next.status) && !activeRun.current) {
        await loadResult();
      }
      return next;
    } catch {
      // 设备断开 / 未托管时会 reject；不要每 500ms 刷一次未处理拒绝
      if (alive.current) stopPolling();
      return null;
    } finally {
      inFlight.current = false;
    }
  }, [stopPolling, loadResult]);

  /** 页签切回来时同步一次：产测可能仍在后台跑 */
  useEffect(() => {
    void syncStatus().then((next) => {
      if (!alive.current || !next) return;
      if (next.status === 'idle') void loadResult();
      // 产测在后台仍在跑：恢复轮询，否则切回来按钮全可点，
      // 点「启动」只会拿到 FACTORY_BUSY
      if (
        (next.status === 'running' || next.status === 'waiting_for_environment_switch') &&
        pollTimer.current === null
      ) {
        pollTimer.current = window.setInterval(() => {
          void syncStatus().then((s) => {
            if (s && TERMINAL_STATUSES.includes(s.status)) stopPolling();
          });
        }, 500);
      }
    });
    // 只在挂载时同步一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /**
   * 事件驱动：后端每次进度变化都会推 `gh3220:factory_test_progress`。
   *
   * 与 GH3036 保持一致（那边也是事件驱动）。轮询保留为**兜底**：
   * 页面刚挂载时用它同步一次，事件丢失时也不会永远停在旧状态。
   */
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;

    void onTopic<Gh3220FactoryProgress>(FACTORY_PROGRESS_TOPIC, (payload) => {
      if (!alive.current) return;
      setProgress(payload);
      if (TERMINAL_STATUSES.includes(payload.status) && !activeRun.current) {
        // 终态后拉一次结果（事件只带进度，不带结果体）
        void loadResult();
        stopPolling();
      }
    }).then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [loadResult, stopPolling]);

  const validate = useCallback(
    async (config: string, dir: string | null) => {
      const version = ++validationVersion.current;
      setValidating(true);
      setReport(null);
      setError(null);
      try {
        // 已知是 mcu 时**第一次就不带目录**：mcu 不读 ini，
        // 带一个可能已失效的目录只会制造假错误。
        const knownMcu = report?.computeMode === 'mcu';
        const next = await gh3220Api.factoryTestValidateConfig(
          config,
          knownMcu ? '' : dir ?? ''
        );
        if (!alive.current || version !== validationVersion.current) return null;

        // 首次校验发现是 mcu 且刚才带了目录：按无目录复核一次，
        // 保证展示的前置条件反映真实情况（只在模式切换时发生）。
        if (next.computeMode === 'mcu' && !knownMcu && (dir ?? '') !== '') {
          const clean = await gh3220Api.factoryTestValidateConfig(config, '');
          if (alive.current && version === validationVersion.current) {
            setReport(clean);
            setError(clean.errors.length > 0 ? clean.errors.join('\n') : null);
          }
          return clean;
        }

        setReport(next);
        setError(next.errors.length > 0 ? next.errors.join('\n') : null);
        return next;
      } catch (err) {
        if (!alive.current || version !== validationVersion.current) return null;
        setError(formatErrorMessage(err, t('factory.validationFailed')));
        setReport(null);
        return null;
      } finally {
        if (alive.current && version === validationVersion.current) setValidating(false);
      }
    },
    [report?.computeMode, t]
  );

  const pickConfig = useCallback(async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'YAML', extensions: ['yaml', 'yml'] }],
    });
    if (!alive.current || typeof selected !== 'string' || running) return;
    resultVersion.current += 1;
    inputs.current.config = selected;
    setConfigPath(selected);
    setResult(null);
    setDurationMs(null);
    await validate(selected, inputs.current.dir);
  }, [running, validate]);

  const pickConfigDir = useCallback(async () => {
    const selected = await open({ directory: true, multiple: false });
    if (!alive.current || typeof selected !== 'string' || running) return;
    inputs.current.dir = selected;
    setConfigDir(selected);
    if (inputs.current.config) await validate(inputs.current.config, selected);
  }, [running, validate]);

  const canStart =
    !!configPath &&
    !validating &&
    (report?.errors.length ?? 1) === 0 &&
    modeKnown &&
    (isMcu || !!configDir);

  const start = useCallback(async () => {
    if (running || activeRun.current || !canStart || !configPath) return;
    activeRun.current = true;
    resultVersion.current += 1;
    setStarting(true);
    setError(null);
    setResult(null);
    setDurationMs(null);
    setProgress({ status: 'running', currentStep: '', progress: 0, message: '' });

    const startedAt = performance.now();
    pollTimer.current = window.setInterval(() => {
      void syncStatus().then((next) => {
        if (next && TERMINAL_STATUSES.includes(next.status)) stopPolling();
      });
    }, 500);

    try {
      // mcu 模式永远传空目录：固件按内置表配置芯片，宿主不需要也不该读 ini
      const outcome = await gh3220Api.factoryTestStart(
        configPath,
        isMcu ? '' : configDir ?? ''
      );
      if (!alive.current) return;
      setResult(outcome);
      setDurationMs(performance.now() - startedAt);
      if (outcome.overallResult === 'PASS') {
        message.success(t('factory.finishedPass'));
      } else if (outcome.errorCode === 'FACTORY_BUSY') {
        message.warning(t('factory.busy'));
      } else {
        message.warning(t('factory.finishedFail'));
      }
    } catch (err) {
      if (alive.current) setError(formatErrorMessage(err, t('factory.runFailed')));
    } finally {
      stopPolling();
      if (alive.current) {
        await syncStatus();
        setStarting(false);
      }
      activeRun.current = false;
    }
  }, [running, canStart, configPath, isMcu, configDir, syncStatus, stopPolling, t]);

  const stop = useCallback(async () => {
    try {
      await gh3220Api.factoryTestStop();
      if (!alive.current) return;
      message.info(t('factory.stopRequested'));
      await syncStatus();
    } catch (err) {
      message.error(formatErrorMessage(err, t('factory.runFailed')));
    }
  }, [syncStatus, t]);

  const confirmEnvironmentSwitch = useCallback(async () => {
    try {
      await gh3220Api.factoryTestContinue();
      message.success(t('factory.continueRequested'));
      await syncStatus();
    } catch (err) {
      message.error(formatErrorMessage(err, t('factory.runFailed')));
    }
  }, [syncStatus, t]);

  const refresh = useCallback(async () => {
    const next = await syncStatus();
    if (next?.status === 'idle') await loadResult();
  }, [syncStatus, loadResult]);

  /** 从仓库获取产测配置：本地有则复用，没有则下载；拿到路径后自动校验 */
  const fetchConfig = useCallback(async (): Promise<string | null> => {
    const path = await gh3220Api.factoryConfigFetch(FACTORY_CONFIG_NAME);
    if (!alive.current) return null;
    // 下载完直接当作「已选择」处理，省掉用户再点一次选择
    resultVersion.current += 1;
    inputs.current.config = path;
    setConfigPath(path);
    setResult(null);
    setDurationMs(null);
    await validate(path, inputs.current.dir);
    return path;
  }, [validate]);

  const configFields = useCallback((): ConfigFieldSpec[] => {
    const fields: ConfigFieldSpec[] = [
      {
        key: 'yaml',
        kind: 'yaml',
        labelKey: 'factory.testItems',
        value: configPath,
        placeholderKey: 'factory.notSelected',
        actionKey: 'factory.selectFile',
        fetchKey: 'factory.fetchConfig',
        disabled: running,
        onSelect: pickConfig,
        onFetch: fetchConfig,
      },
    ];
    if (isMcu) {
      fields.push({
        key: 'mcuInfo',
        kind: 'info',
        labelKey: 'factory.configDir',
        value: null,
        hintKey: 'factory.mcuNeedsNoDir',
      });
    } else {
      fields.push({
        key: 'dir',
        kind: 'dir',
        labelKey: 'factory.configDir',
        value: configDir,
        placeholderKey: 'factory.notSelected',
        actionKey: 'factory.selectDir',
        disabled: running,
        onSelect: pickConfigDir,
      });
    }
    return fields;
  }, [configPath, configDir, isMcu, running, pickConfig, pickConfigDir]);

  const validationView: FactoryValidationView | null =
    report === null && error === null
      ? null
      : {
          valid: (report?.errors.length ?? 1) === 0 && modeKnown,
          validating,
          errors: error ? [error] : report?.errors ?? [],
          summary: report
            ? t('factory.summary', {
                total: report.totalTests,
                enabled: report.enabledTests,
              })
            : null,
          resolvedFiles: report?.resolvedFiles ?? [],
        };

  const resultModel = mapResult(result);

  return {
    ns: 'gh3220',
    supportsUid: result?.computeMode === 'mcu',
    uidFormat: result?.computeMode === 'mcu' ? 'gh3220-mcu-words' : 'bytes',
    validation: validationView,
    progress: progress
      ? {
          status: status as FactoryRunStatus,
          progress: progress.progress ?? 0,
          currentStep: progress.currentStep,
          message: progress.message,
        }
      : IDLE_PROGRESS,
    running,
    canStart,
    durationMs,
    result: resultModel,
    configFields,
    modeTag: modeKnown
      ? {
          labelKey: isMcu ? 'factory.modeMcu' : 'factory.modeApp',
          color: isMcu ? 'purple' : 'blue',
        }
      : null,
    configTitleKey: 'factory.configTitle',
    runTitleKey: 'factory.runTitle',
    start,
    stop,
    confirmEnvironmentSwitch,
    refresh,
    sync: async () => {
      await syncStatus();
    },
  };
}

/** 后端结果 → 共享视图模型（含逐通道判定明细） */
export function mapResult(result: Gh3220FactoryResult | null): FactoryResultModel | null {
  if (!result) return null;
  const channels: Partial<Record<MeasureKey, ChannelEvaluationView[]>> = {};
  const units: Partial<Record<MeasureKey, string>> = {};
  for (const item of result.evaluation ?? []) {
    const key = item.testName as MeasureKey;
    if (!MEASURE_KEYS.includes(key)) continue;
    channels[key] = (item.channelResults ?? []).map(
      (row: FactoryChannelEvaluationView) => ({
        channelIndex: row.channelIndex,
        value: row.value ?? null,
        pass: row.pass,
        thresholdDisplay: row.thresholdDisplay,
      })
    );
    if (item.unit) units[key] = item.unit;
  }

  return {
    overallResult: result.overallResult,
    errorCode: result.errorCode,
    computeMode: result.computeMode,
    chipInitStatus: result.chipInitStatus,
    uuid: result.uuid,
    deviceInfo: result.deviceInfo,
    measurements: {
      base_noise: result.baseNoise,
      ppg_noise: result.ppgNoise,
      lpctr: result.lpctr,
      lplctr: result.lplctr,
    },
    channels,
    units,
    steps: result.steps.map((s) => ({
      step: s.step,
      success: s.success,
      message: s.message,
    })),
    notes: result.notes,
    csvPath: result.csvPath,
  };
}
