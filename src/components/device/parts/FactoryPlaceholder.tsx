import React from 'react';
import { Card, Descriptions, Divider, Empty, Space, Typography } from 'antd';
import { ExperimentOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';

const { Text } = Typography;

/**
 * 产测位置占位（计划 §5.5，Q3 决策：GH3220 预留产测位置）。
 *
 * 不是空白页：列出「接入需要什么」，让用户知道这是预留位而非故障。
 * 将来实现 GH3220 产测时只需替换 tab 的 render，tab 结构零改动。
 */
export const FactoryPlaceholder: React.FC<{
  chipLabel: string;
  kind: 'test' | 'threshold';
  /** 文案命名空间；缺省 gh3036（占位文案就放在那里） */
  ns?: string;
}> = ({ chipLabel, kind, ns = 'gh3036' }) => {
  // 显式传 ns：本组件被两个芯片复用，若用 useTranslation(ns) 会在切芯片后
  // 停留在旧命名空间，导致界面直接显示 factory.placeholderTitle 这类字面量。
  const { t: tRoot } = useTranslation();
  const t = (key: string, options?: Record<string, unknown>) =>
    tRoot(key, { ns, defaultValue: key, ...options });

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Card
        size="small"
        title={
          <Space size={4}>
            <ExperimentOutlined />
            {t(kind === 'test' ? 'tabs.factory' : 'tabs.threshold')}
          </Space>
        }
      >
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description={
            <Space direction="vertical" size={4}>
              <Text strong>{t('factory.placeholderTitle', { chip: chipLabel })}</Text>
              <Text type="secondary">{t('factory.placeholderHint')}</Text>
            </Space>
          }
        />
        <Divider style={{ margin: '12px 0' }} />
        <Descriptions size="small" column={1} bordered title={t('factory.prerequisites')}>
          <Descriptions.Item label={t('factory.prereqThreshold')}>
            <Text code>factory_config_*.yaml</Text>
          </Descriptions.Item>
          <Descriptions.Item label={t('factory.prereqRegisters')}>
            <Text code>*.config</Text> / <Text code>*.ini</Text>
          </Descriptions.Item>
          <Descriptions.Item label={t('factory.prereqDir')}>
            <Text code>config/factory</Text>
          </Descriptions.Item>
        </Descriptions>
      </Card>
    </div>
  );
};

export default FactoryPlaceholder;
