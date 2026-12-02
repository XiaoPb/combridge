import React from 'react';
import { useDevice } from '../DeviceProvider';
import FactoryPlaceholder from '../parts/FactoryPlaceholder';
import Gh3036FactoryTestTab from '../../../pages/Gh3036/FactoryTestTab';

/**
 * 产测页（计划 §5.5，Q3 决策）。
 *
 * - GH3036：完整实现（FactoryTestTab）
 * - GH3220：预留占位（列出接入前置条件）
 */
const FactoryTab: React.FC = () => {
  const { profile } = useDevice();

  if (profile.factory.test === 'full') {
    return <Gh3036FactoryTestTab />;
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

