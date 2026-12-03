import React, { useMemo, useState, useEffect, useRef } from 'react';
import { Card, Empty, Select, Space, Button, InputNumber, Tooltip, Alert, Typography, message } from 'antd';
import { ClearOutlined, SettingOutlined, ClockCircleOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;
import { useGh3036Store } from '../../../stores/gh3036Store';
import MultiLineChart from '../../../pages/Waveform/MultiLineChart';
import HrRefDeviceDialog from '../../../pages/Gh3036/components/HrRefDeviceDialog';
import { gh3036Api } from '../../../api/gh3036';
import { buildIpdPaChartData } from '../../../pages/Gh3036/monitorChartData';
import { CaptureToggle } from './WaveformCard';

const DEFAULT_SAMPLE_RATE_CONFIG: Record<number, number> = {
  0: 5,
  1: 25,
  2: 25,
  3: 25,
  4: 25,
};

/**
 * GH3036 波形区（从 `pages/Gh3036/MonitorTab.tsx:199-343` 原样抽出，外观不变）。
 *
 * 包含：流停滞 Alert、波形卡片（时长/采样率/ipd-rawdata/功能/清除）、
 * ACC 分组、以及心率金标设备选择弹窗。
 * 指标卡已上移到统一监控页，由 `profile.metrics` 驱动。
 */
const Gh3036WaveformArea: React.FC<{
  hrRefDialogOpen: boolean;
  onHrRefDialogOpenChange: (open: boolean) => void;
}> = ({ hrRefDialogOpen, onHrRefDialogOpenChange }) => {
  const { t } = useTranslation('gh3036');
  const {
    framesData,
    vitalSigns,
    selectedFunctionId,
    setSelectedFunctionId,
    ipdRawDataType,
    setIpdRawDataType,
    sampleRateConfig,
    setSampleRateConfig,
    displayDurationSeconds,
    setDisplayDurationSeconds,
    setMaxFramesCount,
    chartLegendSelected,
    setChartLegendSelected,
    streamStalled,
    rpcConfig,
    toggleSampling,
    samplingInFlight,
  } = useGh3036Store();

  /**
   * 采样启停（本轮新增）。
   *
   * 之前这个入口只在「协议 → RPC 列表」页，监控页看不到数据时无从下手。
   * 现在监控页标题栏直接提供，两个芯片的交互就此一致。
   *
   * 互斥与在途标志放在 store 层：监控页与 RPC 页是两个独立入口，
   * 组件局部 state 管不住对方。
   */
  const handleToggleSampling = async (start: boolean) => {
    if (rpcConfig.selectedFunctions.length === 0) {
      message.error(t('monitor.selectFunctionsFirst'));
      return;
    }
    const ok = await toggleSampling(start);
    if (ok) {
      message.success(start ? t('monitor.samplingStarted') : t('monitor.samplingStopped'));
    } else if (!samplingInFlight) {
      message.error(t('monitor.samplingFailed'));
    }
  };

  const [hrRefMonitoring, setHrRefMonitoring] = useState(false);
  const [hrRefCollectedCount, setHrRefCollectedCount] = useState(0);
  const [hrRefCurrentValue, setHrRefCurrentValue] = useState<number | null>(null);
  const statusTimer = useRef<number | null>(null);
  const mounted = useRef(true);
  const monitoringRef = useRef(false);
  const generation = useRef(0);
  const statusRequestInFlight = useRef(false);
  const stopRequestedGeneration = useRef<number | null>(null);
  const operationPending = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      const activeGeneration = generation.current;
      mounted.current = false;
      generation.current += 1;
      if (statusTimer.current !== null) window.clearInterval(statusTimer.current);
      if (monitoringRef.current && stopRequestedGeneration.current !== activeGeneration) {
        void gh3036Api.stopHrRefMonitor().catch(() => undefined);
      }
    };
  }, []);

  useEffect(() => {
    if (!hrRefMonitoring) return;
    const runGeneration = generation.current;
    statusTimer.current = window.setInterval(() => {
      if (statusRequestInFlight.current || runGeneration !== generation.current) return;
      statusRequestInFlight.current = true;
      void gh3036Api.getHrRefMonitorStatus().then(async (status) => {
        if (!mounted.current || runGeneration !== generation.current || !monitoringRef.current) return;
        setHrRefCurrentValue(status.currentHr >= 0 ? status.currentHr : null);
        setHrRefCollectedCount(status.collectedCount);
        if (status.collectedCount >= 4 && status.isRunning) {
          if (stopRequestedGeneration.current === runGeneration) return;
          stopRequestedGeneration.current = runGeneration;
          operationPending.current = true;
          try {
            await gh3036Api.stopHrRefMonitor();
          } finally {
            operationPending.current = false;
          }
          if (mounted.current && runGeneration === generation.current) {
            monitoringRef.current = false;
            setHrRefMonitoring(false);
            onHrRefDialogOpenChange(false);
          }
        } else if (!status.isRunning) {
          monitoringRef.current = false;
          setHrRefMonitoring(false);
          onHrRefDialogOpenChange(false);
        }
      }).catch((err) => {
        if (mounted.current && runGeneration === generation.current) {
          console.error('HR reference monitor status failed:', err);
          if (statusTimer.current !== null) window.clearInterval(statusTimer.current);
          statusTimer.current = null;
        }
      }).finally(() => { statusRequestInFlight.current = false; });
    }, 250);
    return () => {
      if (statusTimer.current !== null) {
        window.clearInterval(statusTimer.current);
        statusTimer.current = null;
      }
    };
  }, [hrRefMonitoring, onHrRefDialogOpenChange]);

  const handleHrRefDeviceSelect = async (deviceAddress: string) => {
    if (operationPending.current) return;
    const runGeneration = ++generation.current;
    operationPending.current = true;
    stopRequestedGeneration.current = null;
    setHrRefCollectedCount(0);
    setHrRefCurrentValue(null);
    try {
      await gh3036Api.startHrRefMonitor(deviceAddress);
      if (!mounted.current || runGeneration !== generation.current) {
        await gh3036Api.stopHrRefMonitor();
        return;
      }
      monitoringRef.current = true;
      setHrRefMonitoring(true);
    } catch (err) {
      if (runGeneration === generation.current) {
        monitoringRef.current = false;
        if (mounted.current) setHrRefMonitoring(false);
      }
      throw err;
    } finally {
      operationPending.current = false;
    }
  };

  const sampleRate = useMemo(() => {
    if (selectedFunctionId === null) return 25;
    return sampleRateConfig[selectedFunctionId] ?? DEFAULT_SAMPLE_RATE_CONFIG[selectedFunctionId] ?? 25;
  }, [selectedFunctionId, sampleRateConfig]);

  const handleSampleRateChange = (value: number | null) => {
    if (selectedFunctionId === null || value === null) return;
    setSampleRateConfig({ ...sampleRateConfig, [selectedFunctionId]: value });
  };

  /**
   * 修改显示时长。
   *
   * `maxFramesCount` 会裁剪**所有功能**的波形缓冲（见 gh3036Store 的
   * `mergeGh3036Frames`），所以必须按「所有功能里最大的采样率」算上限：
   * 用当前选中功能的采样率会导致切功能后改时长时，把采样率更高那些功能的
   * 历史帧误删。且该值会被持久化，错值会跨会话留存。
   */
  const handleDisplayDurationChange = (value: number | null) => {
    const seconds = value ?? 10;
    setDisplayDurationSeconds(seconds);
    const rates = { ...DEFAULT_SAMPLE_RATE_CONFIG, ...sampleRateConfig };
    const maxRate = Math.max(1, ...Object.values(rates));
    setMaxFramesCount(Math.ceil((seconds * maxRate) / 10));
  };

  const functionOptions = useMemo(
    () =>
      Array.from(framesData.entries()).map(([id, frames]) => ({
        value: id,
        label: `${frames.function_name} (ID: ${id})`,
      })),
    [framesData]
  );

  const currentFrames = useMemo(
    () => (selectedFunctionId === null ? null : framesData.get(selectedFunctionId) ?? null),
    [framesData, selectedFunctionId]
  );

  const ipdPaChartData = useMemo(
    () => buildIpdPaChartData(currentFrames, ipdRawDataType),
    [currentFrames, ipdRawDataType]
  );

  const gsensorChartData = useMemo(() => {
    const columns = ['ACC_X', 'ACC_Y', 'ACC_Z'];
    const rows: number[][] = [];
    if (!currentFrames) return { columns, rows };
    const len = Math.min(
      currentFrames.acc_x.length,
      currentFrames.acc_y.length,
      currentFrames.acc_z.length
    );
    for (let i = 0; i < len; i++) {
      rows.push([currentFrames.acc_x[i], currentFrames.acc_y[i], currentFrames.acc_z[i]]);
    }
    return { columns, rows };
  }, [currentFrames]);

  const chartGroups = useMemo(() => {
    const groups = [];
    if (ipdPaChartData.columns.length > 0 && ipdPaChartData.rows.length > 0) {
      groups.push({
        id: 'gh3036-ipd',
        name: ipdRawDataType === 'ipd' ? t('monitor.ipdPaChart') : t('monitor.rawdataChart'),
        columns: ipdPaChartData.columns,
        height: 250,
      });
    }
    if (gsensorChartData.columns.length > 0 && gsensorChartData.rows.length > 0) {
      groups.push({
        id: 'gh3036-acc',
        name: t('monitor.gsensorChart'),
        columns: gsensorChartData.columns,
        height: 200,
      });
    }
    return groups;
  }, [ipdRawDataType, gsensorChartData, t, ipdPaChartData]);

  const allChartData = useMemo(() => {
    const columns: string[] = [];
    const rows: number[][] = [];
    const sources = [ipdPaChartData, gsensorChartData].filter(
      (source) => source.columns.length > 0 && source.rows.length > 0
    );
    for (const source of sources) columns.push(...source.columns);
    if (sources.length === 0) return { columns, rows };

    // 各数据源按最短长度对齐，缺失部分不补 0（避免画出虚假平线）
    const alignedRows = Math.min(...sources.map((source) => source.rows.length));
    for (let i = 0; i < alignedRows; i++) {
      const row: number[] = [];
      for (const source of sources) row.push(...source.rows[i]);
      rows.push(row);
    }
    return { columns, rows };
  }, [ipdPaChartData, gsensorChartData]);

  // 未连接时 disabled 提示沿用原行为
  void vitalSigns;

  return (
    <>
      {streamStalled && rpcConfig.isRunning && (
        <Alert
          type="warning"
          showIcon
          title={t('monitor.streamStalledTitle')}
          description={t('monitor.streamStalledDesc')}
        />
      )}

      <Card
        size="small"
        title={
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <span style={{ whiteSpace: 'nowrap', flex: '0 0 auto' }}>{t('monitor.dataMonitor')}</span>
            {/* wrap：窗口变窄时换行而不是横向溢出把「清除数据」挤出可视区 */}
            <Space wrap size={8} style={{ justifyContent: 'flex-end' }}>
              <CaptureToggle
                running={rpcConfig.isRunning}
                busy={samplingInFlight}
                onStart={() => void handleToggleSampling(true)}
                onStop={() => void handleToggleSampling(false)}
                startLabel={t('monitor.startCapture')}
                stopLabel={t('monitor.stopCapture')}
              />
              <Tooltip title={t('monitor.displayDurationTooltip')}>
                <Space size={4}>
                  <ClockCircleOutlined />
                  <InputNumber
                    size="small"
                    min={1}
                    max={60}
                    value={displayDurationSeconds}
                    onChange={handleDisplayDurationChange}
                    style={{ width: 60 }}
                    addonAfter="s"
                    aria-label={t('monitor.displayDurationTooltip')}
                    disabled={selectedFunctionId === null}
                  />
                </Space>
              </Tooltip>
              <Tooltip title={t('monitor.sampleRateTooltip')}>
                <Space size={4}>
                  <SettingOutlined />
                  <InputNumber
                    size="small"
                    min={1}
                    max={1000}
                    value={sampleRate}
                    onChange={handleSampleRateChange}
                    style={{ width: 70 }}
                    addonAfter="Hz"
                    aria-label={t('monitor.sampleRateTooltip')}
                    disabled={selectedFunctionId === null}
                  />
                </Space>
              </Tooltip>
              <Select
                size="small"
                style={{ width: 100 }}
                value={ipdRawDataType}
                onChange={setIpdRawDataType}
                options={[
                  { value: 'ipd', label: t('monitor.ipd') },
                  { value: 'rawdata', label: t('monitor.rawdata') },
                ]}
              />
              <Select
                size="small"
                style={{ width: 150 }}
                value={selectedFunctionId}
                onChange={setSelectedFunctionId}
                options={functionOptions}
                placeholder={
                  functionOptions.length === 0
                    ? t('monitor.selectFunctionEmpty')
                    : t('monitor.selectFunction')
                }
                // 尚未收到任何功能数据时给出明确原因，而不是一个空下拉
                disabled={functionOptions.length === 0}
                notFoundContent={
                  <div style={{ padding: 8, maxWidth: 220 }}>
                    <Text type="secondary" style={{ fontSize: 12 }}>
                      {t('monitor.selectFunctionEmpty')}
                    </Text>
                  </div>
                }
                aria-label={t('monitor.selectFunction')}
              />
              <Button
                size="small"
                icon={<ClearOutlined />}
                onClick={() => useGh3036Store.getState().clearWaveformData()}
              >
                {t('monitor.clearData')}
              </Button>
            </Space>
          </div>
        }
        style={{ flex: '0 0 auto' }}
        styles={{ body: { padding: 8, height: 510 } }}
      >
        {allChartData.columns.length > 0 && allChartData.rows.length > 0 ? (
          <MultiLineChart
            columns={allChartData.columns}
            rows={allChartData.rows}
            chartGroups={chartGroups}
            sampleRate={sampleRate}
            legendScope="gh3036"
            legendSelected={chartLegendSelected}
            onLegendSelectedChange={setChartLegendSelected}
          />
        ) : (
          <Empty description={t('monitor.noData')} style={{ marginTop: 200 }} />
        )}
      </Card>

      <HrRefDeviceDialog
        open={hrRefDialogOpen}
        onSelect={handleHrRefDeviceSelect}
        onCancel={async () => {
          const activeGeneration = generation.current;
          generation.current += 1;
          onHrRefDialogOpenChange(false);
          setHrRefMonitoring(false);
          if (monitoringRef.current) {
            monitoringRef.current = false;
            if (stopRequestedGeneration.current !== activeGeneration) {
              operationPending.current = true;
              try {
                await gh3036Api.stopHrRefMonitor();
              } catch (err) {
                console.error(err);
              } finally {
                operationPending.current = false;
              }
            }
          }
        }}
        isMonitoring={hrRefMonitoring}
        currentHrValue={hrRefCurrentValue}
        collectedCount={hrRefCollectedCount}
      />

    </>
  );
};

export default Gh3036WaveformArea;

