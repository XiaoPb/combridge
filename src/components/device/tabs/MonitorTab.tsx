import React, { useMemo } from 'react';
import { Alert, Button, Card, Col, Empty, Row, Space, Tag, Tooltip } from 'antd';
import {
  ApartmentOutlined,
  ClearOutlined,
  DashboardOutlined,
  HeartOutlined,
  PlayCircleOutlined,
  ReloadOutlined,
  StopOutlined,
  ThunderboltOutlined,
} from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { useDevice } from '../DeviceProvider';
import { useDeviceMetrics } from '../hooks/useDeviceMetrics';
import MetricCard from '../parts/MetricCard';
import RawAlgoTable from '../parts/RawAlgoTable';
import Gh3220WaveformCard from '../parts/Gh3220WaveformCard';
import Gh3036WaveformArea from '../parts/Gh3036WaveformArea';
import { buildAlgoRows } from '../../../devices/metricProjection';
import { GH3220_ALGO_SPEC_MAP } from '../../../devices/catalog/gh3220.metrics';
import { useGh3220Store } from '../../../stores/gh3220Store';
import { useGh3220CommandConfig } from '../../../stores/gh3220CommandConfig';
import {
  encodeFunctionMask,
  GH3220_FUNCTION_LIST,
  resolveGh3220Lang,
} from '../../../constants/gh3220Functions';
import { formatErrorMessage } from '../../../utils/errorMessage';


/** 指标卡行的图标顺序：与 profile.metrics 的声明顺序一致 */
const METRIC_ICONS = [HeartOutlined, ThunderboltOutlined, DashboardOutlined, ApartmentOutlined];

/**
 * 统一监控页（计划 §5.2）。
 *
 * 两个芯片共用同一结构：
 *   ① 指标卡 Row（由 `profile.metrics` 决定内容，最多 4 张）
 *   ② 芯片专属工具条 / 状态区
 *   ③ 波形卡片
 *
 * GH3220 的关键补齐（W3）：
 *   - 指标卡出现真实 HR/SpO2/RRI/ADT 数值（此前 UI 完全不消费 `record.algo`）
 *   - 增加启动/停止采样入口（此前 Monitor 页无入口 → 停在这里永远无数据）
 *   - 「全部 ALGO_RESULT」展开表（无专门指标卡的功能也能看到数据）
 *   - 流停滞告警（后端 5s watchdog → `gh3220:stream:stalled`）
 */
const MonitorTab: React.FC = () => {
  const { profile } = useDevice();
  return profile.id === 'gh3220' ? <Gh3220Monitor /> : <Gh3036Monitor />;
};

/* -------------------------------------------------------------------------- */
/* 共用：指标卡行                                                              */
/* -------------------------------------------------------------------------- */

const MetricCardRow: React.FC<{
  readings: ReturnType<typeof useDeviceMetrics>['readings'];
  ns: string;
}> = ({ readings, ns }) => {
  // 显式传 ns：切芯片时 ns 会变，而 useTranslation(ns) 的 ns 只在挂载时解析
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns, defaultValue: key, ...options });

  return (
    <Row gutter={8}>
      {readings.map((reading, index) => {
        const Icon = METRIC_ICONS[index] ?? DashboardOutlined;
        return (
          <Col key={reading.key} xs={12} sm={6}>
            <MetricCard
              reading={reading}
              title={t(reading.titleKey, { defaultValue: reading.key })}
              icon={<Icon />}
              enumLabel={
                reading.enumKey ? t(reading.enumKey, { defaultValue: reading.enumKey }) : undefined
              }
              confidenceLabel={t('monitor.confidence', { defaultValue: 'Confidence' })}
            />
          </Col>
        );
      })}
      {/* 指标不足 4 个时补空位，保持栅格对齐 */}
      {Array.from({ length: Math.max(0, 4 - readings.length) }).map((_, i) => (
        <Col key={`placeholder-${i}`} xs={12} sm={6} />
      ))}
    </Row>
  );
};

/* -------------------------------------------------------------------------- */
/* GH3220                                                                      */
/* -------------------------------------------------------------------------- */

const Gh3220Monitor: React.FC = () => {
  const { profile } = useDevice();
  const { t, i18n } = useTranslation('gh3220');
  const lang = resolveGh3220Lang(i18n.language);

  const { readings, carriers } = useDeviceMetrics(profile);

  const status = useGh3220Store((s) => s.status);
  const capture = useGh3220Store((s) => s.capture);
  const stats = useGh3220Store((s) => s.stats);
  const deviceInfo = useGh3220Store((s) => s.deviceInfo);
  const streamStalled = useGh3220Store((s) => s.streamStalled);
  const frames = useGh3220Store((s) => s.frames);
  const selectedFunctionId = useGh3220Store((s) => s.selectedFunctionId);
  const startCapture = useGh3220Store((s) => s.startCapture);
  const stopCapture = useGh3220Store((s) => s.stopCapture);
  const clearWaveformData = useGh3220Store((s) => s.clearWaveformData);
  const loadDeviceInfo = useGh3220Store((s) => s.loadDeviceInfo);
  const selectedFunctions = useGh3220CommandConfig((s) => s.selectedFunctions);

  const [localHint, setLocalHint] = React.useState<string | null>(null);

  const activeFunctionId = useMemo(() => {
    if (selectedFunctionId !== null && frames.has(selectedFunctionId)) return selectedFunctionId;
    const first = frames.keys().next();
    return first.done ? null : first.value;
  }, [selectedFunctionId, frames]);

  const algoRows = useMemo(() => {
    if (activeFunctionId === null) return [];
    const spec = GH3220_ALGO_SPEC_MAP[activeFunctionId];
    return buildAlgoRows(activeFunctionId, carriers, spec?.slots ?? []);
  }, [activeFunctionId, carriers]);

  const isRunning = capture.active;
  const busy = status.state === 'connecting';

  /**
   * 启动采样用的功能位（计划 G0-S3）。
   *
   * 旧实现只看 `deviceInfo.openedFunc`，而 `loadDeviceInfo()` 只在通道配置页/版本页
   * 触发 —— 连接后直接进监控页会永远提示「无已开启功能」。改为三级回落：
   *   ① 用户在配置页勾选的功能（语义值 → mask）
   *   ② 设备回读的 openedFunc
   *   ③ 已经收到过数据的功能
   */
  const selectedMask = useMemo(
    () => encodeFunctionMask(selectedFunctions),
    [selectedFunctions]
  );
  const observedMask = useMemo(() => {
    let mask = 0;
    for (const id of frames.keys()) {
      const info = GH3220_FUNCTION_LIST.find((fn) => fn.id === id);
      if (info) mask |= info.mask;
    }
    return mask >>> 0;
  }, [frames]);
  const funcMask = useMemo(() => {
    if (selectedMask) return selectedMask;
    if (deviceInfo?.openedFunc) return deviceInfo.openedFunc >>> 0;
    return observedMask;
  }, [selectedMask, deviceInfo, observedMask]);

  const handleStart = () => {
    if (funcMask === 0) {
      setLocalHint(t('monitor.noOpenedFunctions'));
      return;
    }
    setLocalHint(null);
    void startCapture({
      autoStart: true,
      autoStop: false,
      mode: 2,
      slotEn: 0,
      funcMask,
      channelsOverride: capture.channelsOverride ?? null,
      csvEnabled: true,
    });
  };

  const handleRefreshDeviceInfo = async () => {
    try {
      await loadDeviceInfo();
      setLocalHint(null);
    } catch (err) {
      setLocalHint(formatErrorMessage(err, t('version.readFailed')));
    }
  };

  return (
    <div
      style={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        gap: 8,
        overflow: 'auto',
      }}
    >
      {streamStalled && (
        <Alert
          type="warning"
          showIcon
          message={t('monitor.streamStalledTitle')}
          description={t('monitor.streamStalledDesc')}
        />
      )}
      {localHint && (
        <Alert
          type="info"
          showIcon
          closable
          message={localHint}
          onClose={() => setLocalHint(null)}
          action={
            <Button size="small" icon={<ReloadOutlined />} onClick={() => void handleRefreshDeviceInfo()}>
              {t('monitor.refreshDeviceInfo')}
            </Button>
          }
        />
      )}

      <MetricCardRow readings={readings} ns="gh3220" />

      {/* 采集工具条：此前 Monitor 页没有启动入口（W3 核心修复） */}
      <Card size="small" styles={{ body: { padding: 8 } }}>
        <Space wrap size={8}>
          <Tag color={isRunning ? 'warning' : 'default'}>
            {isRunning ? t('monitor.active') : t('monitor.idle')}
          </Tag>
          <Tag>{status.link ? status.link.toUpperCase() : t('monitor.idle')}</Tag>
          <Tooltip title={t('monitor.recordCount')}>
            <Tag color="blue">{`${t('monitor.recordCount')} ${capture.records}`}</Tag>
          </Tooltip>
          <Tag color={stats.crcErrors > 0 ? 'error' : 'success'}>{`CRC ${stats.crcErrors}`}</Tag>
          <Tag color={stats.lostFrames > 0 ? 'error' : 'success'}>{`LOST ${stats.lostFrames}`}</Tag>

          {isRunning ? (
            <Button
              danger
              size="small"
              icon={<StopOutlined />}
              loading={busy}
              onClick={() => void stopCapture()}
            >
              {t('monitor.stopCapture')}
            </Button>
          ) : (
            <Button
              type="primary"
              size="small"
              icon={<PlayCircleOutlined />}
              disabled={status.state === 'disconnected'}
              loading={busy}
              onClick={handleStart}
            >
              {t('monitor.startCapture')}
            </Button>
          )}
          <Button size="small" icon={<ClearOutlined />} onClick={clearWaveformData}>
            {t('monitor.clearData')}
          </Button>
        </Space>
      </Card>

      {/* 当前功能全部算法结果：无专门指标卡的功能也能看到数据（§4.4.5 rawTable） */}
      <Card
        size="small"
        title={t('monitor.algoResults')}
        extra={
          deviceInfo ? (
            <Tooltip title={t('monitor.openedFunctions')}>
              <Tag color="blue">{`0x${deviceInfo.openedFunc.toString(16).toUpperCase()}`}</Tag>
            </Tooltip>
          ) : null
        }
        styles={{ body: { padding: 8 } }}
      >
        {algoRows.length === 0 ? (
          <Empty
            image={Empty.PRESENTED_IMAGE_SIMPLE}
            description={t('monitor.noAlgoData')}
          />
        ) : algoRows.every((row) => row.value === null) ? (
          <Empty
            image={Empty.PRESENTED_IMAGE_SIMPLE}
            description={t('monitor.noAlgoData')}
          />
        ) : (
          <RawAlgoTable rows={algoRows} lang={lang} />
        )}
      </Card>

      <Gh3220WaveformCard />
    </div>
  );
};

/* -------------------------------------------------------------------------- */
/* GH3036                                                                      */
/* -------------------------------------------------------------------------- */

const Gh3036Monitor: React.FC = () => {
  const { profile } = useDevice();
  const { readings } = useDeviceMetrics(profile);

  return (
    <div
      style={{
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        gap: 8,
        overflow: 'auto',
      }}
    >
      <MetricCardRow readings={readings} ns="gh3036" />
      {/* 波形 + 金标配置入口 + HRV/佩戴状态等专属交互全部保留在既有实现里 */}
      <Gh3036WaveformArea />
    </div>
  );
};

export default MonitorTab;
