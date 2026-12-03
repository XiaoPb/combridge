import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Alert, Button, Card, Select, Space, Table, Tag, Typography, message, theme } from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { CheckCircleOutlined, CloseCircleOutlined, ReloadOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { useGh3220Store } from '../../stores/gh3220Store';
import { useGh3220CommandConfig } from '../../stores/gh3220CommandConfig';
import { gh3220Api } from '../../api/gh3220';
import type { Gh3220DeviceInfo } from '../../types/gh3220';
import { formatErrorMessage } from '../../utils/errorMessage';
import { resolveGh3220Lang, GH3220_VERSION_TYPES } from '../../constants/gh3220Functions';

/**
 * GH3220 版本页（计划 G2-S2）。
 *
 * 行 = 后端目录 `gh3220_get_version_types`（与 `gh_uprotocol::ver_type` 逐项一致），
 * 不再前端硬编码 `ROW_TEMPLATE`；那样会与后端目录数值不一致，导致下拉选中的
 * 类型永远高亮不到任何行（一直显示「类型未找到」）。
 *
 * 单项刷新走 `gh3220_read_version(type)`，不再为了读一项去执行 `device_info()`
 * 的 7 条命令。
 */

interface VersionRow {
  key: string;
  nameZh: string;
  nameEn: string;
  typeValue: number;
  version: string;
}

const Gh3220VersionTab: React.FC = () => {
  const { t, i18n } = useTranslation('gh3220');
  const lang = resolveGh3220Lang(i18n.language);
  const { token } = theme.useToken();
  const { status, deviceInfo, loadDeviceInfo } = useGh3220Store();

  const [rows, setRows] = useState<VersionRow[]>([]);
  const [refreshingKey, setRefreshingKey] = useState<string | null>(null);
  const [loadingAll, setLoadingAll] = useState(false);
  const [catalogError, setCatalogError] = useState<string | null>(null);

  const connected = status.state !== 'disconnected' && status.state !== 'connecting';

  /** 后端目录拉取失败时回落到常量层（数值与协议库一致） */
  const loadCatalog = useCallback(async (): Promise<VersionRow[]> => {
    try {
      const dto = await gh3220Api.getVersionTypes();
      setCatalogError(null);
      return dto.map((item) => ({
        key: item.key,
        nameZh: item.nameZh,
        nameEn: item.nameEn,
        typeValue: Number(item.value),
        version: '--',
      }));
    } catch (err) {
      setCatalogError(formatErrorMessage(err, t('version.catalogFallback')));
      return GH3220_VERSION_TYPES.map((item) => ({
        key: item.key,
        nameZh: item.nameZh,
        nameEn: item.nameEn,
        typeValue: Number(item.value),
        version: '--',
      }));
    }
  }, [t]);

  // 目录只加载一次；版本值在连接后按需刷新
  useEffect(() => {
    let cancelled = false;
    void loadCatalog().then((list) => {
      if (!cancelled) setRows(list);
    });
    return () => {
      cancelled = true;
    };
  }, [loadCatalog]);

  /** `device_info()` 只覆盖 FW/PROTOCOL/CHIP/DRV 四项，其余保持 `--` */
  const mergedFromDeviceInfo = useCallback(
    (list: VersionRow[], info: Gh3220DeviceInfo | null): VersionRow[] => {
      if (!info) return list;
      const byKey: Record<string, string> = {
        fw: info.fwVersion,
        protocol: info.protocolVersion,
        chip: info.chipVersion,
        drv: info.driverVersion,
      };
      return list.map((row) =>
        byKey[row.key] ? { ...row, version: byKey[row.key] || '--' } : row
      );
    },
    []
  );

  useEffect(() => {
    if (!deviceInfo) return;
    setRows((current) => mergedFromDeviceInfo(current, deviceInfo));
  }, [deviceInfo, mergedFromDeviceInfo]);

  const handleRefreshOne = async (row: VersionRow) => {
    if (!connected) {
      message.warning(t('version.noDevice'));
      return;
    }
    setRefreshingKey(row.key);
    try {
      const version = await gh3220Api.readVersion(row.typeValue);
      setRows((current) =>
        current.map((item) => (item.key === row.key ? { ...item, version: version || '--' } : item))
      );
    } catch (err) {
      message.error(formatErrorMessage(err, t('version.readFailed')));
      setRows((current) =>
        current.map((item) =>
          item.key === row.key ? { ...item, version: t('version.readFailed') } : item
        )
      );
    } finally {
      setRefreshingKey(null);
    }
  };

  const handleRefreshAll = async () => {
    if (!connected) {
      message.warning(t('version.noDevice'));
      return;
    }
    setLoadingAll(true);
    try {
      const catalog = rows.length > 0 ? rows : await loadCatalog();
      const results = await Promise.all(
        catalog.map(async (row) => {
          try {
            const version = await gh3220Api.readVersion(row.typeValue);
            return { key: row.key, version: version || '--' };
          } catch {
            return { key: row.key, version: t('version.readFailed') };
          }
        })
      );
      const byKey = new Map(results.map((item) => [item.key, item.version]));
      setRows((current) =>
        current.map((item) => ({ ...item, version: byKey.get(item.key) ?? item.version }))
      );
      // 顺带刷新设备信息（开放功能位 / MAX_LEN 等摘要）
      void loadDeviceInfo();
      message.success(t('version.refreshSuccess'));
    } catch (err) {
      message.error(formatErrorMessage(err, t('version.readFailed')));
    } finally {
      setLoadingAll(false);
    }
  };

  const selectedType = useGh3220CommandConfig((s) => s.versionType);
  const setVersionType = useGh3220CommandConfig((s) => s.setConfig);

  const matchedRow = useMemo(
    () => rows.find((row) => `0x${row.typeValue.toString(16).padStart(2, '0')}` === selectedType),
    [rows, selectedType]
  );

  const columns: ColumnsType<VersionRow> = [
    {
      title: t('version.typeName'),
      dataIndex: 'typeName',
      key: 'typeName',
      width: 140,
      render: (_: unknown, record: VersionRow) => (
        <Tag color="blue">{lang === 'zh' ? record.nameZh : record.nameEn}</Tag>
      ),
    },
    {
      title: t('version.typeValue'),
      dataIndex: 'typeValue',
      key: 'typeValue',
      width: 100,
      render: (value: number) => <code>0x{value.toString(16).padStart(2, '0').toUpperCase()}</code>,
    },
    {
      title: t('version.version'),
      dataIndex: 'version',
      key: 'version',
      render: (version: string) => {
        const isOk = version !== '--' && version !== t('version.readFailed');
        return (
          <Space>
            {isOk ? (
              <CheckCircleOutlined style={{ color: token.colorSuccess }} />
            ) : (
              <CloseCircleOutlined style={{ color: token.colorTextDisabled }} />
            )}
            <Typography.Text code>{version}</Typography.Text>
          </Space>
        );
      },
    },
    {
      title: t('version.action'),
      key: 'action',
      width: 110,
      render: (_: unknown, record: VersionRow) => (
        <Button
          size="small"
          icon={<ReloadOutlined />}
          loading={refreshingKey === record.key}
          disabled={!connected}
          onClick={() => void handleRefreshOne(record)}
        >
          {t('version.refresh')}
        </Button>
      ),
    },
  ];

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Card
        size="small"
        title={t('version.title')}
        extra={
          <Space size={8}>
            <Select
              size="small"
              style={{ width: 240 }}
              value={selectedType}
              options={rows.map((row) => ({
                value: `0x${row.typeValue.toString(16).padStart(2, '0')}`,
                label: `${lang === 'zh' ? row.nameZh : row.nameEn} · 0x${row.typeValue
                  .toString(16)
                  .padStart(2, '0')
                  .toUpperCase()}`,
              }))}
              onChange={(value) => setVersionType({ versionType: value })}
            />
            <Button
              type="primary"
              icon={<ReloadOutlined />}
              onClick={() => void handleRefreshAll()}
              loading={loadingAll}
              size="small"
              disabled={!connected}
            >
              {t('version.refreshAll')}
            </Button>
          </Space>
        }
        style={{ background: token.colorBgContainer, borderRadius: token.borderRadius }}
      >
        <Space direction="vertical" size={8} style={{ width: '100%', marginBottom: 8 }}>
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            {t('version.locateHint')}
          </Typography.Text>
          {catalogError && (
            <Alert type="warning" showIcon message={catalogError} />
          )}
          {!matchedRow && (
            <Alert type="info" showIcon message={`${selectedType} · ${t('version.typeSelect')}`} />
          )}
        </Space>
        <Table<VersionRow>
          columns={columns}
          dataSource={rows}
          rowKey="key"
          size="small"
          pagination={false}
          onRow={(record) => ({
            style:
              `0x${record.typeValue.toString(16).padStart(2, '0')}` === selectedType
                ? { background: token.colorPrimaryBg, fontWeight: 600 }
                : {},
          })}
        />
      </Card>

      <Card
        size="small"
        title={t('info.title')}
        style={{
          marginTop: 8,
          background: token.colorBgContainer,
          borderRadius: token.borderRadius,
        }}
      >
        {deviceInfo ? (
          <Space size={8} wrap>
            <Tag color="blue">{`${t('info.maxLen')}: ${deviceInfo.maxLen}`}</Tag>
            <Tag color="blue">{`0x${(deviceInfo.openedFunc >>> 0).toString(16)}`}</Tag>
            <Tag color={deviceInfo.linkOk ? 'success' : 'error'}>
              {deviceInfo.linkOk ? t('info.linkOk') : t('info.linkDown')}
            </Tag>
          </Space>
        ) : (
          <Typography.Text type="secondary">{t('info.empty')}</Typography.Text>
        )}
      </Card>
    </div>
  );
};

export default Gh3220VersionTab;
