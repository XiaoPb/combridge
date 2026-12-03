import React from 'react';
import { useDevice } from '../DeviceProvider';
import Gh3220DebugTab from '../../../pages/Gh3220/DebugTab';
import Gh3036DebugTab from '../../../pages/Gh3036/DebugTab';

/**
 * 调试页（计划 §5.3，Q4 决策：两芯片都保留）。
 *
 * - GH3220：保留现有 4 分区（采集与 CSV / 采样命令控制 / 芯片事件 / TCP 调试通道）
 * - GH3036：新增调试分区（展示 RPC 键与收发日志）
 *
 * 两边的分区都由 profile.debugSections 描述，渲染器按芯片装配。
 */
const DebugTab: React.FC = () => {
  const { profile } = useDevice();
  return profile.id === 'gh3220' ? <Gh3220DebugTab /> : <Gh3036DebugTab />;
};

export default DebugTab;
