import React from 'react';
import { Card, Typography, theme, Progress, Button } from 'antd';
import { SettingOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import type { MetricReading } from '../../../devices/metricProjection';

const { Text } = Typography;

/**
 * 指标卡（`VitalSignCard` 的泛化，计划 §4.4 / W3）。
 *
 * 视觉与 `pages/Gh3036/components/VitalSignCard.tsx` 完全一致：
 * 左侧 3px 状态色边框 + 标题行（icon + 次要文字）+ 大号数字 + 置信度进度条。
 * 差别只在数据来源由 `MetricReading` 提供（两芯片共用）。
 */
export interface MetricCardProps {
  reading: MetricReading;
  title: string;
  icon?: React.ReactNode;
  onConfig?: () => void;
  configLabel?: string;
  /** 置信度文案的翻译函数（默认取当前 ns 的 confidence） */
  confidenceLabel?: string;
  /** 小数位 */
  digits?: number;
  /** 枚举文案（ADT 佩戴状态） */
  enumLabel?: string | null;
}

const MetricCard: React.FC<MetricCardProps> = ({
  reading,
  title,
  icon,
  onConfig,
  configLabel,
  confidenceLabel,
  digits = 0,
  enumLabel,
}) => {
  const { token } = theme.useToken();
  const { t } = useTranslation();

  const toneColor = () => {
    if (!reading.active) return token.colorTextDisabled;
    switch (reading.tone) {
      case 'warning':
        return token.colorWarning;
      case 'error':
        return token.colorError;
      default:
        return token.colorPrimary;
    }
  };

  const confidenceColor = (conf: number) => {
    if (conf >= 80) return token.colorSuccess;
    if (conf >= 50) return token.colorWarning;
    return token.colorError;
  };

  const hasValue = reading.value !== null && reading.active;
  const displayValue = hasValue
    ? enumLabel ?? Number(reading.value).toFixed(digits)
    : '--';

  // 无障碍：数值变化不应只靠颜色传达
  const valueAriaLabel = hasValue
    ? `${title} ${displayValue}${reading.unit ? ` ${reading.unit}` : ''}`
    : `${title} ${t('common:common.noData', { defaultValue: '--' })}`;

  return (
    <Card
      size="small"
      style={{ height: '100%', borderLeft: `3px solid ${toneColor()}` }}
      styles={{
        body: {
          padding: '12px 16px',
          display: 'flex',
          flexDirection: 'column',
          justifyContent: 'space-between',
          height: 'calc(100% - 1px)',
        },
      }}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          marginBottom: 8,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          {icon && (
            <span aria-hidden="true" style={{ color: toneColor() }}>
              {icon}
            </span>
          )}
          <Text type="secondary" style={{ fontSize: 12 }}>
            {title}
          </Text>
        </div>
        {onConfig && (
          <Button
            type="text"
            size="small"
            icon={<SettingOutlined />}
            onClick={onConfig}
            aria-label={configLabel || t('common:common.configure', { defaultValue: 'Configure' })}
            title={configLabel}
            style={{ color: token.colorTextSecondary }}
          />
        )}
      </div>

      <div
        style={{ display: 'flex', alignItems: 'baseline', gap: 4 }}
        role="status"
        aria-live="polite"
        aria-label={valueAriaLabel}
      >
        <Text
          strong
          style={{
            fontSize: reading.enumKey ? 18 : 24,
            color: hasValue ? token.colorText : token.colorTextDisabled,
          }}
        >
          {displayValue}
        </Text>
        {reading.unit && hasValue && (
          <Text type="secondary" style={{ fontSize: 12 }}>
            {reading.unit}
          </Text>
        )}
        {reading.secondary && reading.secondary.value !== null && (
          <Text type="secondary" style={{ fontSize: 12, marginLeft: 8 }}>
            {t(reading.secondary.labelKey, { defaultValue: reading.secondary.labelKey })}:{' '}
            {Number(reading.secondary.value).toFixed(reading.secondary.labelKey.includes('RValue') ? 4 : 0)}
          </Text>
        )}
        {!reading.active && (
          <Text type="secondary" style={{ fontSize: 12 }}>
            {t('monitor.functionOff', { defaultValue: '未开启' })}
          </Text>
        )}
      </div>

      {reading.confidence !== null && reading.active && (
        <div style={{ marginTop: 8 }}>
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              marginBottom: 2,
            }}
          >
            <Text type="secondary" style={{ fontSize: 11 }}>
              {confidenceLabel ?? t('monitor.confidence', { defaultValue: 'Confidence' })}
            </Text>
            <Text style={{ fontSize: 11, color: confidenceColor(reading.confidence) }}>
              {reading.confidence.toFixed(0)}%
            </Text>
          </div>
          <Progress
            percent={Math.max(0, Math.min(100, reading.confidence))}
            size="small"
            showInfo={false}
            strokeColor={confidenceColor(reading.confidence)}
            trailColor={token.colorBorderSecondary}
          />
        </div>
      )}
    </Card>
  );
};

export default MetricCard;
