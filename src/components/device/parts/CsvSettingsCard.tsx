import React, { useCallback, useEffect, useState } from 'react';
import { Button, Input, Space, Switch, Typography, message } from 'antd';
import { FolderOpenOutlined } from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useTranslation } from 'react-i18next';
import { preferencesApi } from '../../../api/tauri';
import { formatErrorMessage } from '../../../utils/errorMessage';

const { Text } = Typography;

/**
 * 两芯片共用的 CSV 设置（计划 G1-S5 / 用户决策 D6）。
 *
 * 目录与空闲关闭时长只有一份（写进同一条偏好），切换芯片看到的目录一致；
 * 「本芯片是否写 CSV」的开关按芯片独立，避免关一个连带关另一个。
 *
 * 保存走 `update_csv_preferences`：后端同时同步 GH3036 与 GH3220 两个 manager
 * （目录变更会关闭旧 writer，下次按新目录重建）。
 */
export interface CsvSettingsCardProps {
  chipId: 'gh3036' | 'gh3220';
  /** 受控输入：由父组件保持布局（16:8 两栏）与样式 */
  renderField?: (body: React.ReactNode) => React.ReactNode;
}

/** 文案统一放在 gh3220 命名空间（两芯片共用一段，避免两处维护） */
const SHARED_NS = 'gh3220';

interface SharedCsvPreferences {
  outputDir: string;
  idleCloseSecs: number;
  enabledGh3036: boolean;
  enabledGh3220: boolean;
}

export const CsvSettingsCard: React.FC<CsvSettingsCardProps> = ({ chipId, renderField }) => {
  const { t: tRoot } = useTranslation();
  const t = useCallback(
    (key: string, options?: Record<string, unknown>) =>
      tRoot(key, { ns: SHARED_NS, defaultValue: key, ...options }),
    [tRoot]
  );
  const [prefs, setPrefs] = useState<SharedCsvPreferences | null>(null);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    try {
      const loaded = await preferencesApi.getCsvPreferences();
      setPrefs(loaded);
    } catch (err) {
      message.error(formatErrorMessage(err, t('gh3220:capture.preferencesSaveFailed')));
    }
  }, [t]);

  useEffect(() => {
    void load();
  }, [load]);

  const patch = (partial: Partial<SharedCsvPreferences>) =>
    setPrefs((current) => (current ? { ...current, ...partial } : current));

  const pickDirectory = async () => {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (selected && typeof selected === 'string') patch({ outputDir: selected });
    } catch (err) {
      message.error(formatErrorMessage(err, t('gh3220:channel.dirFailed')));
    }
  };

  const save = async () => {
    if (!prefs) return;
    if (!prefs.outputDir.trim()) {
      message.error(t('gh3220:capture.outputDirRequired'));
      return;
    }
    setSaving(true);
    try {
      await preferencesApi.updateCsvPreferences({
        outputDir: prefs.outputDir,
        idleCloseSecs: prefs.idleCloseSecs,
        enabledGh3036: prefs.enabledGh3036,
        enabledGh3220: prefs.enabledGh3220,
      });
      message.success(t('gh3220:channel.csvSaved'));
    } catch (err) {
      message.error(formatErrorMessage(err, t('gh3220:capture.preferencesSaveFailed')));
    } finally {
      setSaving(false);
    }
  };

  const enabled = chipId === 'gh3220' ? prefs?.enabledGh3220 : prefs?.enabledGh3036;
  const toggleEnabled = (checked: boolean) =>
    patch(chipId === 'gh3220' ? { enabledGh3220: checked } : { enabledGh3036: checked });

  const body = (
    <Space direction="vertical" style={{ width: '100%' }} size={8}>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
        <Text style={{ fontSize: 12 }}>{t('gh3220:capture.csvEnabled')}</Text>
        <Switch size="small" checked={Boolean(enabled)} onChange={toggleEnabled} />
      </div>
      <Space.Compact style={{ width: '100%' }}>
        <Input
          size="small"
          value={prefs?.outputDir ?? ''}
          placeholder={t('gh3220:capture.outputDir')}
          onChange={(e) => patch({ outputDir: e.target.value })}
        />
        <Button size="small" icon={<FolderOpenOutlined />} onClick={() => void pickDirectory()} />
      </Space.Compact>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexWrap: 'wrap',
          gap: 4,
        }}
      >
        <Text style={{ fontSize: 12 }}>{t('gh3220:capture.idleClose')}</Text>
        <Input
          size="small"
          style={{ width: 130 }}
          value={String(prefs?.idleCloseSecs ?? 0)}
          onChange={(e) => {
            const next = Number(e.target.value);
            patch({ idleCloseSecs: Number.isFinite(next) ? Math.max(0, Math.min(3600, next)) : 0 });
          }}
        />
      </div>
      <Text type="secondary" style={{ fontSize: 11 }}>
        {t('gh3220:capture.sharedDirHint')}
      </Text>
      <Button size="small" type="primary" block loading={saving} onClick={() => void save()}>
        {t('gh3220:channel.saveCsvConfig')}
      </Button>
    </Space>
  );

  return renderField ? <>{renderField(body)}</> : body;
};

export default CsvSettingsCard;
