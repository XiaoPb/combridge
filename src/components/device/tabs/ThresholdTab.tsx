import React from 'react';
import { useDevice } from '../DeviceProvider';
import FactoryPlaceholder from '../parts/FactoryPlaceholder';
import Gh3036ThresholdConfigTab from '../../../pages/Gh3036/ThresholdConfigTab';

/**
 * 产测配置生成页（计划 §5.5，Q3 决策）。
 *
 * - GH3036：完整实现（ThresholdConfigTab，编辑 factory_config_*.yaml）
 * - GH3220：预留占位
 */
const ThresholdTab: React.FC = () => {
  const { profile } = useDevice();

  if (profile.factory.threshold === 'full') {
    return <Gh3036ThresholdConfigTab />;
  }
  return (
    <FactoryPlaceholder
      chipLabel={profile.shortLabel}
      kind="threshold"
      prerequisites={profile.factory.prerequisites}
      ns={profile.ns}
    />
  );
};

export default ThresholdTab;

