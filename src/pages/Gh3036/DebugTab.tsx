import React from 'react';
import { Card, Descriptions, Space, Tag, Typography } from 'antd';
import { useTranslation } from 'react-i18next';
import { useDevice } from '../../components/device/DeviceProvider';
import { useGh3036Store } from '../../stores/gh3036Store';

const { Text } = Typography;

/**
 * GH3036 调试页（计划 §5.3，Q4 决策：两芯片都保留 debug 页）。
 *
 * GH3036 的协议是字符串 RPC，后端已提供 RPC 命令清单元数据；
 * 这里展示「当前通道 / RPC 键集合 / 最近一次响应」等排障信息，
 * 与 GH3220 调试页的 4 分区保持同一视觉语汇。
 */
const Gh3036DebugTab: React.FC = () => {
  const { profile } = useDevice();
  // 显式传 ns：本组件挂在统一设备页下，若写死 'gh3036' 则切换到 GH3220 后
  // 仍用 gh3036 命名空间，界面会出现 debug.sections.raw 这类字面量。
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns: profile.ns, defaultValue: key, ...options });

  const rpcConfig = useGh3036Store((s) => s.rpcConfig);
  const txChannel = useGh3036Store((s) => s.txChannel);
  const rxChannel = useGh3036Store((s) => s.rxChannel);
  const isInitialized = useGh3036Store((s) => s.isInitialized);

  const transport = profile.transport;

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Space direction="vertical" size={8} style={{ width: '100%' }}>
        <Card size="small" title={t('debug.sections.raw')} styles={{ body: { padding: 8 } }}>
          <Descriptions size="small" column={2} bordered>
            <Descriptions.Item label={t('debug.initialized')}>
              <Tag color={isInitialized ? 'success' : 'default'}>
                {isInitialized ? t('debug.yes') : t('debug.no')}
              </Tag>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.running')}>
              <Tag color={rpcConfig.isRunning ? 'warning' : 'default'}>
                {rpcConfig.isRunning ? t('debug.yes') : t('debug.no')}
              </Tag>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.txChannel')}>
              <Text code>{txChannel ? txChannel.channel_type : '--'}</Text>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.rxChannel')}>
              <Text code>{rxChannel ? rxChannel.channel_type : '--'}</Text>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.rpcKeys')} span={2}>
              <Space size={[4, 4]} wrap>
                {transport.kind === 'rpc'
                  ? transport.rpcKeys.map((key) => (
                      <Tag key={key}>
                        <Text code>{key}</Text>
                      </Tag>
                    ))
                  : null}
              </Space>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.workMode')}>
              <Text code>{rpcConfig.workMode}</Text>
            </Descriptions.Item>
            <Descriptions.Item label={t('debug.selectedFunctions')}>
              <Text code>{rpcConfig.selectedFunctions.join(', ') || '--'}</Text>
            </Descriptions.Item>
          </Descriptions>
        </Card>
      </Space>
    </div>
  );
};

export default Gh3036DebugTab;
