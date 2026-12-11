import React from 'react';
import FactoryTestView from '../../components/device/parts/FactoryTestView';
import { useGh3220FactoryAdapter } from './useGh3220FactoryAdapter';

/**
 * GH3220 产测页。
 *
 * 布局与交互全部来自共享的 `FactoryTestView`；本页只负责挂载 GH3220 的适配器，
 * 因此与 GH3036 产测页在操作体验上完全一致（用户感觉不到芯片差异）。
 */
const Gh3220FactoryTestTab: React.FC = () => {
  const adapter = useGh3220FactoryAdapter();
  return <FactoryTestView adapter={adapter} />;
};

export default Gh3220FactoryTestTab;
