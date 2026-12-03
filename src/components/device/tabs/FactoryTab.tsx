import React from 'react';
import { useDevice } from '../DeviceProvider';
import FactoryPlaceholder from '../parts/FactoryPlaceholder';
import Gh3036FactoryTestTab from '../../../pages/Gh3036/FactoryTestTab';
import Gh3220FactoryTestTab from '../../../pages/Gh3220/FactoryTestTab';

/**
 * 产测页（计划 §5.5 / G5-S4）。
 *
 * - GH3036：`FactoryTestTab`（eFuse UID + TEST1/TEST2 硬件模式）
 * - GH3220：`Gh3220FactoryTestTab`（YAML 测项 + 厂商 ini 下发 + 9 类执行器）
 *
 * 两芯片共用同一个结果面板 `FactoryResultPanel`；差异只在「怎么跑」，
 * 所以这里按 profile.id 分派而不是按能力开关。
 */
const FactoryTab: React.FC = () => {
  const { profile } = useDevice();

  if (profile.factory.test === 'full') {
    return profile.id === 'gh3220' ? <Gh3220FactoryTestTab /> : <Gh3036FactoryTestTab />;
  }
  return (
    <FactoryPlaceholder
      chipLabel={profile.shortLabel}
      kind="test"
      prerequisites={profile.factory.prerequisites}
      ns={profile.ns}
    />
  );
};

export default FactoryTab;
