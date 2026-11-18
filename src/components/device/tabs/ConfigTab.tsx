import React, { useCallback } from 'react';
import { Collapse } from 'antd';
import { CodeOutlined, SettingOutlined } from '@ant-design/icons';
import { useTranslation } from 'react-i18next';
import { useDevice } from '../DeviceProvider';

/**
 * 统一的配置页（计划 §5.3）。
 *
 * 骨架与原先 GH3036 / GH3220 完全一致：两个 Collapse 分区
 * ① 通道配置  ② 命令收发。差异由 profile 与各芯片的既有面板提供。
 */

// 两芯片的既有面板（实现保持不动，只在这里按芯片装配）
import Gh3036ChannelConfig from '../../../pages/Protocol/Gh3036ChannelConfig';
import Gh3036RpcList from '../../../pages/Protocol/Gh3036RpcList';
import Gh3220ChannelConfig from '../../../pages/Gh3220/Gh3220ChannelConfig';
import Gh3220CommandConsole from '../../../pages/Gh3220/Gh3220CommandConsole';

const ConfigTab: React.FC = () => {
  const { profile } = useDevice();
  const isGh3220 = profile.id === 'gh3220';

  // ⚠️ 不能用 useTranslation(<动态表达式>)：ns 只在挂载时解析一次，
  // 切换芯片后仍用上一个芯片的命名空间，界面会出现 `config.commandsTitle` 这类字面量。
  // 改为根 t + 每次调用显式传 ns。
  const { t: tRoot } = useTranslation();
  const tDevice = useCallback(
    (key: string, options?: Record<string, unknown>) =>
      tRoot(key, { ns: isGh3220 ? 'gh3220' : 'protocol', defaultValue: key, ...options }),
    [tRoot, isGh3220]
  );

  const action = isGh3220 ? <Gh3220ChannelConfig /> : <Gh3036ChannelConfig />;
  const commands = isGh3220 ? <Gh3220CommandConsole /> : <Gh3036RpcList />;

  const collapseItems = [
    {
      key: 'channel',
      label: (
        <span>
          <SettingOutlined style={{ marginRight: 8 }} />
          {tDevice(isGh3220 ? 'config.channelTitle' : 'gh3036.channelConfig')}
        </span>
      ),
      children: action,
    },
    {
      key: 'commands',
      label: (
        <span>
          <CodeOutlined style={{ marginRight: 8 }} />
          {tDevice(isGh3220 ? 'config.commandsTitle' : 'gh3036.rpcCommands')}
        </span>
      ),
      children: commands,
    },
  ];

  return (
    <div style={{ height: '100%', overflow: 'auto', padding: '8px 0' }}>
      <Collapse defaultActiveKey={['channel', 'commands']} items={collapseItems} size="small" />
    </div>
  );
};

export default ConfigTab;

