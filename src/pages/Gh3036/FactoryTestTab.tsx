import React from 'react';
import FactoryTestView from '../../components/device/parts/FactoryTestView';
import { useGh3036FactoryAdapter } from './useGh3036FactoryAdapter';

/**
 * GH3036 产测页。
 *
 * 布局与交互全部来自共享的 `FactoryTestView`；本页只负责挂载 GH3036 的适配器。
 * 与 GH3220 产测页共用同一套视图，用户感觉不到芯片差异。
 */
const Gh3036FactoryTestTab: React.FC = () => {
  const adapter = useGh3036FactoryAdapter();
  return <FactoryTestView adapter={adapter} />;
};

export default Gh3036FactoryTestTab;
