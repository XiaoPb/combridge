// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/react';

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: { defaultValue?: string }) => options?.defaultValue ?? key,
    i18n: { language: 'zh-CN' },
  }),
}));

const getCsvPreferences = vi.fn();
const updateCsvPreferences = vi.fn();

vi.mock('../../../api/tauri', () => ({
  preferencesApi: {
    getCsvPreferences: (...args: unknown[]) => getCsvPreferences(...args),
    updateCsvPreferences: (...args: unknown[]) => updateCsvPreferences(...args),
  },
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

import CsvSettingsCard from './CsvSettingsCard';

const shared = {
  outputDir: 'D:/ComBridge/data',
  idleCloseSecs: 10,
  enabledGh3036: true,
  enabledGh3220: false,
};

describe('CsvSettingsCard（两芯片共用 CSV 配置）', () => {
  beforeEach(() => {
    getCsvPreferences.mockReset().mockResolvedValue(shared);
    updateCsvPreferences.mockReset().mockResolvedValue(undefined);
  });

  // 每个用例后清 DOM：antd 的 modal/portal 容器会跨用例残留，导致 getBy* 命中多个
  afterEach(() => cleanup());

  it('两个芯片读到同一个目录', async () => {
    const { unmount } = render(<CsvSettingsCard chipId="gh3036" />);
    await waitFor(() => expect(screen.getByDisplayValue('D:/ComBridge/data')).toBeTruthy());
    // 用同一份数据源：切换芯片后目录不应变化
    const firstCallCount = getCsvPreferences.mock.calls.length;
    unmount();
    cleanup();

    render(<CsvSettingsCard chipId="gh3220" />);
    await waitFor(() => expect(screen.getByDisplayValue('D:/ComBridge/data')).toBeTruthy());
    expect(getCsvPreferences.mock.calls.length).toBeGreaterThan(firstCallCount);
    expect(getCsvPreferences.mock.results.every((r) => r.value || r.type === 'return')).toBe(true);
  });

  it('保存时提交的是共用配置（目录一次、开关按芯片）', async () => {
    render(<CsvSettingsCard chipId="gh3220" />);
    await waitFor(() => expect(screen.getByDisplayValue('D:/ComBridge/data')).toBeTruthy());

    screen.getByRole('button', { name: 'gh3220:channel.saveCsvConfig' }).click();

    await waitFor(() => expect(updateCsvPreferences).toHaveBeenCalledTimes(1));
    expect(updateCsvPreferences).toHaveBeenCalledWith(
      expect.objectContaining({
        outputDir: 'D:/ComBridge/data',
        idleCloseSecs: 10,
        enabledGh3036: true,
        enabledGh3220: false,
      })
    );
  });

  it('单次挂载只加载一次配置', async () => {
    render(<CsvSettingsCard chipId="gh3036" />);
    await waitFor(() => expect(getCsvPreferences).toHaveBeenCalledTimes(1));
    expect(getCsvPreferences).toHaveBeenCalledTimes(1);
  });
});
