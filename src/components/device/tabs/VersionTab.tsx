import React from 'react';
import { useTranslation } from 'react-i18next';
import { useDevice } from '../DeviceProvider';
import Gh3036VersionTab from '../../../pages/Gh3036/VersionTab';
import Gh3220VersionTab from '../../../pages/Gh3220/VersionTab';

/**
 * 统一版本页（计划 §5.3）。
 *
 * 两芯片的版本表列结构与交互已经高度一致（类型/取值/说明/版本/刷新），
 * 差异仅在数据来源：GH3036 由后端 `getVersionTypes()` 逐行读，
 * GH3220 由 `gh3220_get_version_types`（9 项）批量读。
 */
const VersionTab: React.FC = () => {
  const { profile } = useDevice();
  const { t } = useTranslation(profile.ns);
  void t;

  return profile.id === 'gh3220' ? <Gh3220VersionTab /> : <Gh3036VersionTab />;
};

export default VersionTab;
