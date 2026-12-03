// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
const mocks = vi.hoisted(() => ({ openSpo2: vi.fn(), profile: 'gh3036', startCapture: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => undefined) }));
vi.mock('../DeviceProvider', () => ({ useDevice: () => ({ profile: { id: mocks.profile } }) }));
vi.mock('../hooks/useDeviceMetrics', () => ({ useDeviceMetrics: () => ({ readings: [
  { key: 'hr', titleKey: 'monitor.hr', value: 70, active: true, tone: 'normal', confidence: 90, secondary: null, enumKey: null },
  { key: 'spo2', titleKey: 'monitor.spo2', value: 98, active: true, tone: 'normal', confidence: 95, secondary: null, enumKey: null },
] }) }));
vi.mock('../parts/Gh3036WaveformArea', () => ({ default: ({ hrRefDialogOpen }: { hrRefDialogOpen: boolean }) => <>{hrRefDialogOpen && <div>HR reference dialog open</div>}</> }));
vi.mock('../parts/Gh3220WaveformCard', () => ({ default: ({ capture }: { capture: { onStart: () => void } }) => <button onClick={capture.onStart}>start gh3220 capture</button> }));
vi.mock('../../../stores/gh3220Store', () => ({ useGh3220Store: (selector: (state: { status: { state: string }; capture: { active: boolean; channelsOverride: null; records: [] }; deviceInfo: null; streamStalled: boolean; frames: Map<unknown, unknown>; startCapture: typeof mocks.startCapture; stopCapture: () => void; loadDeviceInfo: () => void }) => unknown) => selector({ status: { state: 'ready' }, capture: { active: false, channelsOverride: null, records: [] }, deviceInfo: null, streamStalled: false, frames: new Map(), startCapture: mocks.startCapture, stopCapture: () => {}, loadDeviceInfo: () => {} }) }));
vi.mock('../../../stores/gh3220CommandConfig', () => ({ useGh3220CommandConfig: (selector: (state: { selectedFunctions: string[] }) => unknown) => selector({ selectedFunctions: ['hr'] }) }));
vi.mock('../../../constants/gh3220Functions', () => ({ encodeFunctionMask: () => 1, GH3220_FUNCTION_LIST: [] }));
vi.mock('../../../utils/errorMessage', () => ({ formatErrorMessage: String }));
vi.mock('../../../utils/spo2RefWindow', () => ({ openSpo2RefWindow: mocks.openSpo2 }));
import MonitorTab from './MonitorTab';
afterEach(() => { cleanup(); vi.clearAllMocks(); mocks.profile = 'gh3036'; });
describe('GH3036 reference settings entries', () => {
  it('opens the heart-rate reference dialog from the HR metric card', () => {
    render(<MonitorTab />);
    fireEvent.click(screen.getByRole('button', { name: 'monitor.hrRefConfig' }));
    expect(screen.getByText('HR reference dialog open')).toBeTruthy();
  });
  it('opens the SpO2 reference window from the SpO2 metric card with current reference', () => {
    render(<MonitorTab />);
    fireEvent.click(screen.getByRole('button', { name: 'monitor.spo2RefConfig' }));
    expect(mocks.openSpo2).toHaveBeenCalledWith(95);
  });
});
describe('GH3220 monitor capture', () => {
  it('starts capture with auto-stop and leaves CSV choice to the persisted preference', () => {
    mocks.profile = 'gh3220';
    render(<MonitorTab />);
    fireEvent.click(screen.getByText('start gh3220 capture'));
    expect(mocks.startCapture).toHaveBeenCalledWith({ autoStart: true, autoStop: true, mode: 2, slotEn: 0, funcMask: 1, channelsOverride: null, csvEnabled: null });
  });
});
