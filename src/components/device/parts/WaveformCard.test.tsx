// @vitest-environment happy-dom
import { describe, expect, it, vi, afterEach } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import WaveformCard, { CaptureToggle } from './WaveformCard';

// 本项目的 vitest 未开启自动 cleanup，用例间 DOM 会累积，这里显式清理
afterEach(cleanup);

vi.mock('../../../pages/Waveform/MultiLineChart', () => ({
  default: () => <div data-testid="chart" />,
}));

const baseProps = {
  title: '数据监视',
  duration: {
    value: 10,
    onChange: vi.fn(),
    min: 1,
    max: 60,
    unit: 's',
    tooltip: '显示时长',
  },
  sampleRate: {
    value: 25,
    onChange: vi.fn(),
    min: 1,
    max: 1000,
    unit: 'Hz',
    tooltip: '采样率',
  },
  functionSelect: {
    value: 1,
    onChange: vi.fn(),
    options: [{ value: 1, label: 'HR (ID: 1)' }],
    placeholder: '选择功能',
    emptyHint: '暂无功能数据',
  },
  onClear: vi.fn(),
  clearLabel: '清除数据',
  emptyLabel: '暂无数据',
  columns: ['CH0'],
  rows: [[1], [2]],
  chartGroups: [{ id: 'g1', name: 'raw', columns: ['CH0'], height: 250 }],
  sampleRateValue: 25,
  legendScope: 'gh3220',
  legendSelected: undefined,
  onLegendSelectedChange: vi.fn(),
};

describe('WaveformCard（共用波形卡）', () => {
  it('有数据时渲染图表，无数据时渲染空态文案', () => {
    const { unmount } = render(<WaveformCard {...baseProps} />);
    expect(screen.getByTestId('chart')).toBeTruthy();
    unmount();

    render(<WaveformCard {...baseProps} columns={[]} rows={[]} />);
    expect(screen.queryByTestId('chart')).toBeNull();
    expect(screen.getByText('暂无数据')).toBeTruthy();
  });

  it('渲染调用方传入的清除/空态文案，而不是自己查 i18n', () => {
    render(<WaveformCard {...baseProps} clearLabel="CLEAR!" emptyLabel="EMPTY!" />);
    expect(screen.getByText('CLEAR!')).toBeTruthy();
  });

  it('extraLeading 插在标题栏（GH3220 的采集按钮走这里）', () => {
    render(
      <WaveformCard
        {...baseProps}
        extraLeading={<button data-testid="capture">开始采样</button>}
      />
    );
    expect(screen.getByTestId('capture')).toBeTruthy();
  });

  it('modeSelect 可选：不传时不渲染模式下拉', () => {
    const { container, unmount } = render(<WaveformCard {...baseProps} />);
    // 只剩功能下拉一个 Select
    expect(container.querySelectorAll('.ant-select').length).toBe(1);
    unmount();

    const withMode = render(
      <WaveformCard
        {...baseProps}
        modeSelect={{
          value: 'raw',
          onChange: vi.fn(),
          options: [
            { value: 'raw', label: 'RAW' },
            { value: 'agc', label: 'AGC' },
          ],
        }}
      />
    );
    expect(withMode.container.querySelectorAll('.ant-select').length).toBe(2);
  });

  it('没有预置档位时退化为纯数值输入（GH3036 外观）', () => {
    const { container } = render(<WaveformCard {...baseProps} />);
    // 两个 InputNumber（时长 + 采样率），没有下拉
    expect(container.querySelectorAll('.ant-input-number').length).toBe(2);
  });

  it('捕获按钮根据运行状态切换开始/停止', () => {
    const onStart = vi.fn();
    const onStop = vi.fn();

    const first = render(
      <CaptureToggle
        running={false}
        onStart={onStart}
        onStop={onStop}
        startLabel="开始采样"
        stopLabel="停止采样"
      />
    );
    expect(screen.getAllByText('开始采样').length).toBeGreaterThan(0);
    expect(screen.queryByText('停止采样')).toBeNull();
    first.unmount();

    const second = render(
      <CaptureToggle
        running
        onStart={onStart}
        onStop={onStop}
        startLabel="开始采样"
        stopLabel="停止采样"
      />
    );
    expect(screen.getAllByText('停止采样').length).toBeGreaterThan(0);
    expect(screen.queryByText('开始采样')).toBeNull();
    second.unmount();
  });
});
