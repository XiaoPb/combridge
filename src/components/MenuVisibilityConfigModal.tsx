import React, { useEffect, useMemo, useState } from 'react';
import { Button, Checkbox, Divider, Modal, Space, Tree, Typography } from 'antd';
import type { TreeProps } from 'antd';
import { useTranslation } from 'react-i18next';
import {
  cloneDefaultMenuVisibility,
  useMenuVisibilityStore,
  type HomeMenuKey,
  type SidebarMenuKey,
} from '../stores/menuVisibilityStore';
import type { MenuVisibilityPreferences } from '../api/tauri';

const { Text } = Typography;

interface MenuVisibilityConfigModalProps {
  open: boolean;
  onClose: () => void;
}

/**
 * 统一后 GH3036 / GH3220 合并为「设备」一项（计划 §5.4）。
 * 页签可见性仍按芯片分别存储在 `home.gh3036.tabs` / `home.gh3220.tabs`，
 * 因为两芯片的页签开关是独立的；但菜单树只呈现一次「设备」。
 */
const HOME_MENU_KEYS: Array<HomeMenuKey | 'device'> = [
  'connection',
  'dashboard',
  'device',
  'ota',
  'protocol',
  'waveform',
  'system',
];

const SIDEBAR_MENU_KEYS: SidebarMenuKey[] = [
  'home',
  'serial',
  'ble',
  'dashboard',
  'gh3036',
  'gh3220',
  'ota',
  'protocol',
  'waveform',
  'system',
];

/** 两芯片统一后的 tab 集合（计划 §5.3/§5.5：key 与顺序完全相同） */
const DEVICE_TAB_KEYS = ['config', 'monitor', 'version', 'factory', 'threshold', 'debug'];

const HOME_TAB_KEYS: Record<HomeMenuKey | 'device', string[]> = {
  connection: ['serial', 'ble'],
  dashboard: ['dashboard', 'console', 'settings', 'jsonEditor'],
  // 「设备」组的页签在 gh3036 与 gh3220 两份配置里各存一份，这里展示其中一份
  device: DEVICE_TAB_KEYS,
  gh3036: DEVICE_TAB_KEYS,
  gh3220: DEVICE_TAB_KEYS,
  ota: ['upgrade', 'history'],
  protocol: ['editor', 'bind'],
  waveform: ['realtime', 'csvLoader'],
  system: ['info', 'logs', 'settings'],
};

const cloneMenuVisibility = (
  prefs: MenuVisibilityPreferences
): MenuVisibilityPreferences => JSON.parse(JSON.stringify(prefs));

const MenuVisibilityConfigModal: React.FC<MenuVisibilityConfigModalProps> = ({
  open,
  onClose,
}) => {
  const { t } = useTranslation(['home', 'sidebar']);
  const { menuVisibility, saveMenuVisibility, isSaving } = useMenuVisibilityStore();
  const [draft, setDraft] = useState<MenuVisibilityPreferences>(() =>
    cloneMenuVisibility(menuVisibility)
  );

  useEffect(() => {
    if (open) {
      setDraft(cloneMenuVisibility(menuVisibility));
    }
  }, [menuVisibility, open]);

  /** 「设备」组实际存储在两份配置里（gh3036 / gh3220），需要同时读写 */
  const chipKeysOf = (moduleKey: HomeMenuKey | 'device'): HomeMenuKey[] =>
    moduleKey === 'device' ? ['gh3036', 'gh3220'] : [moduleKey];

  /** 读取「设备」组的可见性：任一份配置可见即视为可见 */
  const groupVisible = (moduleKey: HomeMenuKey | 'device'): boolean =>
    chipKeysOf(moduleKey).some((key) => draft.home[key]?.visible);

  const groupTabVisible = (moduleKey: HomeMenuKey | 'device', tabKey: string): boolean =>
    chipKeysOf(moduleKey).some((key) => draft.home[key]?.tabs?.[tabKey]);

  const homeTreeData: TreeProps['treeData'] = useMemo(
    () =>
      HOME_MENU_KEYS.map((moduleKey) => ({
        key: `home.${moduleKey}`,
        title: t(`home:modules.${moduleKey}.name`),
        children: HOME_TAB_KEYS[moduleKey].map((tabKey) => ({
          key: `home.${moduleKey}.${tabKey}`,
          title: t(`home:modules.${moduleKey}.tabs.${tabKey}`),
        })),
      })),
    [t]
  );

  const checkedHomeKeys = useMemo(() => {
    const keys: string[] = [];
    HOME_MENU_KEYS.forEach((moduleKey) => {
      if (groupVisible(moduleKey)) {
        keys.push(`home.${moduleKey}`);
      }
      HOME_TAB_KEYS[moduleKey].forEach((tabKey) => {
        if (groupTabVisible(moduleKey, tabKey)) {
          keys.push(`home.${moduleKey}.${tabKey}`);
        }
      });
    });
    return keys;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft]);

  const sidebarOptions = SIDEBAR_MENU_KEYS.map((key) => ({
    label: t(`sidebar:menu.${key}`),
    value: key,
  }));

  const checkedSidebarKeys = SIDEBAR_MENU_KEYS.filter((key) => draft.sidebar[key]);

  const handleHomeCheck: TreeProps['onCheck'] = (checked) => {
    const checkedKeys = new Set(
      Array.isArray(checked) ? checked.map(String) : checked.checked.map(String)
    );
    setDraft((current) => {
      const next = cloneMenuVisibility(current);
      HOME_MENU_KEYS.forEach((moduleKey) => {
        // 「设备」组同时写 gh3036 与 gh3220 两份配置，保证两芯片行为一致
        chipKeysOf(moduleKey).forEach((chipKey) => {
          next.home[chipKey].visible = checkedKeys.has(`home.${moduleKey}`);
          HOME_TAB_KEYS[moduleKey].forEach((tabKey) => {
            next.home[chipKey].tabs[tabKey] = checkedKeys.has(
              `home.${moduleKey}.${tabKey}`
            );
          });
        });
      });
      return next;
    });
  };

  const handleSidebarChange = (values: Array<string | number | boolean>) => {
    const checkedKeys = new Set(values.map(String));
    setDraft((current) => {
      const next = cloneMenuVisibility(current);
      SIDEBAR_MENU_KEYS.forEach((key) => {
        next.sidebar[key] = checkedKeys.has(key);
      });
      return next;
    });
  };

  const handleSave = async () => {
    await saveMenuVisibility(draft);
    onClose();
  };

  return (
    <Modal
      title="菜单显示配置"
      open={open}
      onCancel={onClose}
      width={640}
      destroyOnClose
      footer={[
        <Button key="reset" onClick={() => setDraft(cloneDefaultMenuVisibility())}>
          恢复默认
        </Button>,
        <Button key="cancel" onClick={onClose}>
          取消
        </Button>,
        <Button key="save" type="primary" loading={isSaving} onClick={handleSave}>
          保存
        </Button>,
      ]}
    >
      <Space direction="vertical" style={{ width: '100%' }} size={12}>
        <div>
          <Text strong>主页面菜单</Text>
          <Tree
            checkable
            checkStrictly
            selectable={false}
            defaultExpandAll
            treeData={homeTreeData}
            checkedKeys={checkedHomeKeys}
            onCheck={handleHomeCheck}
            style={{ marginTop: 8 }}
          />
        </div>
        <Divider style={{ margin: '4px 0' }} />
        <div>
          <Text strong>侧边栏菜单</Text>
          <Checkbox.Group
            options={sidebarOptions}
            value={checkedSidebarKeys}
            onChange={handleSidebarChange}
            style={{
              display: 'grid',
              gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
              gap: 8,
              marginTop: 12,
            }}
          />
        </div>
      </Space>
    </Modal>
  );
};

export default MenuVisibilityConfigModal;
