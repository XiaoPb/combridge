import React from 'react';
import { Card, Descriptions, Divider, Empty, Space, Typography } from 'antd';
import { ExperimentOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import type { FactoryPrerequisite } from '../../../devices/types';

const { Text } = Typography;

/**
 * 产测位置占位（计划 §5.5 / G2-S4）。
 *
 * 不是空白页：列出「接入需要什么」，让用户知道这是预留位而非故障。
 * 前置条件**由芯片 profile 提供**：GH3220 的芯片配置是厂商功能配置工具导出的
 * ini，与 GH3036 的 YAML + 寄存器文件约定不同，写死会给出误导信息。
 */
export const FactoryPlaceholder: React.FC<{
  chipLabel: string;
  kind: 'test' | 'threshold';
  prerequisites: FactoryPrerequisite[];
  /** 文案命名空间；缺省 gh3036（占位文案就放在那里） */
  ns?: string;
}> = ({ chipLabel, kind, prerequisites, ns = 'gh3036' }) => {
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
          {prerequisites.map((item) => (
            <Descriptions.Item key={item.labelKey} label={t(item.labelKey)}>
              <Text code>{item.value}</Text>
            </Descriptions.Item>
          ))}
        </Descriptions>
      </Card>
    </div>
  );
};

export default FactoryPlaceholder;
