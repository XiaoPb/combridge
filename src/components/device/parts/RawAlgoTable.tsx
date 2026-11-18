import React from 'react';
import { Table, Tag, Typography } from 'antd';
import { useTranslation } from 'react-i18next';
import type { AlgoRow } from '../../../devices/metricProjection';

const { Text } = Typography;

/**
 * 「全部 ALGO_RESULT」展开表（计划 §4.4.5 rawTable）。
 *
 * 目的：即使某功能没有专门指标卡（HSM 表内标注暂无 / PWA/PWTT/LEAD_DET 未定义），
 * 用户也能看到**确实收到了数据**，而不是一片空白。
 *
 * 约定：设备只上报置位项，缺失的 index 显示 `--`，**不补 0**（避免伪造数据）。
 */
const RawAlgoTable: React.FC<{ rows: AlgoRow[]; lang: string }> = ({ rows, lang }) => {
  const { t } = useTranslation();

  const columns = [
    {
      title: t('monitor.algoIndex', { defaultValue: 'Index' }),
      dataIndex: 'index',
      width: 90,
      render: (index: number) => <Text code>ALGO_RESULT{index}</Text>,
    },
    {
      title: t('monitor.algoMeaning', { defaultValue: '含义' }),
      dataIndex: 'name',
      render: (_: unknown, row: AlgoRow) => {
        if (row.ignored) {
          return <Text type="secondary">{t('monitor.algoIgnored', { defaultValue: '忽略' })}</Text>;
        }
        return lang === 'zh' ? row.nameZh : row.nameEn;
      },
    },
    {
      title: t('monitor.algoValue', { defaultValue: '值' }),
      dataIndex: 'value',
      width: 140,
      align: 'right' as const,
      render: (value: number | null) =>
        value === null ? <Text type="secondary">--</Text> : <Text strong>{value}</Text>,
    },
    {
      title: t('monitor.algoUnit', { defaultValue: '单位' }),
      dataIndex: 'unit',
      width: 110,
      render: (unit?: string) => (unit ? <Tag>{unit}</Tag> : null),
    },
  ];

  return (
    <Table<AlgoRow>
      size="small"
      rowKey="index"
      pagination={false}
      dataSource={rows}
      columns={columns}
      scroll={{ y: 240 }}
    />
  );
};

export default RawAlgoTable;
