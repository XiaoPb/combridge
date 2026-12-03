// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
const mocks = vi.hoisted(() => ({ start: vi.fn(), stop: vi.fn(), status: vi.fn() }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock('../../../api/gh3036', () => ({ gh3036Api: { startHrRefMonitor: mocks.start, stopHrRefMonitor: mocks.stop, getHrRefMonitorStatus: mocks.status } }));
vi.mock('../../../stores/gh3036Store', () => {
  const store = () => ({ framesData: new Map(), vitalSigns: {}, selectedFunctionId: null, setSelectedFunctionId: () => {}, ipdRawDataType: 'ipd', setIpdRawDataType: () => {}, sampleRateConfig: {}, setSampleRateConfig: () => {}, displayDurationSeconds: 10, setDisplayDurationSeconds: () => {}, setMaxFramesCount: () => {}, chartLegendSelected: {}, setChartLegendSelected: () => {}, streamStalled: false, rpcConfig: { selectedFunctions: [], isRunning: false }, toggleSampling: async () => true, samplingInFlight: false });
  Object.assign(store, { getState: store });
  return { useGh3036Store: store };
});
vi.mock('../../../pages/Waveform/MultiLineChart', () => ({ default: () => null }));
vi.mock('../../../pages/Gh3036/components/HrRefDeviceDialog', () => ({ default: ({ open, onSelect, onCancel, isMonitoring, currentHrValue, collectedCount }: { open: boolean; onSelect: (address: string) => void; onCancel: () => void; isMonitoring: boolean; currentHrValue: number | null; collectedCount: number }) => open ? <div><button onClick={() => onSelect('ble-address')}>select HR device</button><button onClick={onCancel}>close HR dialog</button><span>{String(isMonitoring)}:{currentHrValue ?? '--'}:{collectedCount}</span></div> : null }));
import Gh3036WaveformArea from './Gh3036WaveformArea';
function Harness() { const [open, setOpen] = useState(true); return <><button onClick={() => setOpen(true)}>open HR dialog</button><Gh3036WaveformArea hrRefDialogOpen={open} onHrRefDialogOpenChange={setOpen} /></>; }
afterEach(() => { cleanup(); vi.useRealTimers(); vi.clearAllMocks(); });
describe('GH3036 HR reference monitor lifecycle', () => {
  it('stops a pending start if the dialog is closed before start resolves', async () => {
    vi.useFakeTimers();
    let resolveStart!: () => void;
    let resolveStop!: () => void;
    mocks.start.mockReturnValue(new Promise<void>((resolve) => { resolveStart = resolve; }));
    mocks.stop.mockReturnValue(new Promise<void>((resolve) => { resolveStop = resolve; }));
    render(<Harness />);
    fireEvent.click(screen.getByText('select HR device'));
    await act(async () => { await Promise.resolve(); });
    fireEvent.click(screen.getByText('close HR dialog'));
    fireEvent.click(screen.getByText('open HR dialog'));
    fireEvent.click(screen.getByText('select HR device'));
    expect(mocks.start).toHaveBeenCalledTimes(1);
    await act(async () => { resolveStart(); await Promise.resolve(); });
    expect(mocks.stop).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByText('select HR device'));
    expect(mocks.start).toHaveBeenCalledTimes(1);
    await act(async () => { resolveStop(); await Promise.resolve(); });
    fireEvent.click(screen.getByText('select HR device'));
    expect(mocks.start).toHaveBeenCalledTimes(2);
  });
  it('ignores a late status result after closing and starting a new monitor', async () => {
    vi.useFakeTimers();
    let resolveOldStatus!: (value: { isRunning: boolean; currentHr: number; collectedCount: number }) => void;
    let resolveStop!: () => void;
    mocks.start.mockResolvedValue(undefined);
    mocks.stop.mockReturnValue(new Promise<void>((resolve) => { resolveStop = resolve; }));
    mocks.status.mockReturnValueOnce(new Promise((resolve) => { resolveOldStatus = resolve; })).mockResolvedValue({ isRunning: true, currentHr: 81, collectedCount: 1 });
    render(<Harness />);
    fireEvent.click(screen.getByText('select HR device'));
    await act(async () => { await Promise.resolve(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    fireEvent.click(screen.getByText('close HR dialog'));
    fireEvent.click(screen.getByText('open HR dialog'));
    fireEvent.click(screen.getByText('select HR device'));
    expect(mocks.start).toHaveBeenCalledTimes(1);
    await act(async () => { resolveOldStatus({ isRunning: true, currentHr: 60, collectedCount: 4 }); });
    expect(screen.getByText('false:--:0')).toBeTruthy();
    await act(async () => { resolveStop(); await Promise.resolve(); });
    fireEvent.click(screen.getByText('select HR device'));
    await act(async () => { await Promise.resolve(); });
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    expect(screen.getByText('true:81:1')).toBeTruthy();
    expect(mocks.stop).toHaveBeenCalledTimes(1);
  });
  it('polls backend status, displays samples, then stops and closes after four readings', async () => {
    vi.useFakeTimers();
    mocks.start.mockResolvedValue(undefined);
    mocks.stop.mockResolvedValue(undefined);
    mocks.status.mockResolvedValueOnce({ isRunning: true, currentHr: 72, collectedCount: 1 }).mockResolvedValueOnce({ isRunning: true, currentHr: 74, collectedCount: 4 });
    render(<Harness />);
    fireEvent.click(screen.getByText('select HR device'));
    await act(async () => { await Promise.resolve(); });
    expect(mocks.start).toHaveBeenCalledWith('ble-address');
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    expect(screen.getByText('true:72:1')).toBeTruthy();
    await act(async () => { await vi.advanceTimersByTimeAsync(250); });
    expect(mocks.stop).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('select HR device')).toBeNull();
  });
});
