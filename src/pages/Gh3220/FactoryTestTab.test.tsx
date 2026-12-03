// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
const mocks = vi.hoisted(() => ({ open: vi.fn(), validate: vi.fn(), start: vi.fn(), stop: vi.fn(), status: vi.fn(), result: vi.fn() }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: mocks.open }));
vi.mock('../../api/gh3220', () => ({ gh3220Api: { factoryTestValidateConfig: mocks.validate, factoryTestStart: mocks.start, factoryTestStop: mocks.stop, factoryTestStatus: mocks.status, factoryTestGetResult: mocks.result } }));
vi.mock('../../components/device/parts/FactoryResultPanel', () => ({ default: ({ result }: { result: { overallResult: string } | null }) => <div>{result?.overallResult}</div> }));
import FactoryTestTab from './FactoryTestTab';
const report = (computeMode: 'mcu' | 'app', errors: string[] = []) => ({ computeMode, errors, totalTests: 4, enabledTests: 4, resolvedFiles: [] });
function deferred<T>() { let resolve!: (value: T) => void; const promise = new Promise<T>(r => { resolve = r; }); return { promise, resolve }; }
describe('GH3220 factory configuration and cancellation', () => {
  beforeEach(() => { vi.resetAllMocks(); mocks.status.mockResolvedValue({ status: 'idle', progress: 0 }); mocks.result.mockResolvedValue(null); });
  afterEach(cleanup);
  it('does not enable start while the newly selected YAML is still validating', async () => {
    mocks.open.mockResolvedValueOnce('first.yaml').mockResolvedValueOnce('second.yaml');
    const pending = deferred<ReturnType<typeof report>>();
    mocks.validate.mockResolvedValueOnce(report('mcu')).mockReturnValueOnce(pending.promise);
    render(<FactoryTestTab />);
    fireEvent.click(screen.getByText('factory.selectFile'));
    await waitFor(() => expect((screen.getByText('factory.start').closest('button') as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('second.yaml');
    expect((screen.getByText('factory.start').closest('button') as HTMLButtonElement).disabled).toBe(true);
    pending.resolve(report('app'));
  });
  it.each(['yaml-first', 'directory-first'])('validates the current input pair when dialogs resolve %s', async (order) => {
    const yaml = deferred<string>();
    const directory = deferred<string>();
    mocks.open.mockResolvedValueOnce('old.yaml').mockReturnValueOnce(directory.promise).mockReturnValueOnce(yaml.promise);
    mocks.validate.mockImplementation(async (config: string) => report(config === 'old.yaml' ? 'app' : 'mcu'));
    render(<FactoryTestTab />);
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('factory.modeApp');
    fireEvent.click(screen.getByText('factory.selectDir'));
    fireEvent.click(screen.getByText('factory.selectFile'));
    if (order === 'yaml-first') {
      await act(async () => { yaml.resolve('new.yaml'); });
      await act(async () => { directory.resolve('new-dir'); });
    } else {
      await act(async () => { directory.resolve('new-dir'); });
      await act(async () => { yaml.resolve('new.yaml'); });
    }
    expect(mocks.validate).toHaveBeenLastCalledWith('new.yaml', 'new-dir');
    expect(screen.getByText('factory.modeMcu')).toBeTruthy();
  });
  it('keeps start disabled when validation reports errors', async () => {
    mocks.open.mockResolvedValue('invalid.yaml'); mocks.validate.mockResolvedValue(report('mcu', ['invalid thresholds']));
    render(<FactoryTestTab />); fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('invalid thresholds');
    expect((screen.getByText('factory.start').closest('button') as HTMLButtonElement).disabled).toBe(true);
  });
  it('does not release configuration or start controls until a cancelled invocation finishes', async () => {
    mocks.open.mockResolvedValue('mcu.yaml'); mocks.validate.mockResolvedValue(report('mcu'));
    const pending = deferred<never>(); mocks.start.mockReturnValue(pending.promise); mocks.stop.mockResolvedValue(undefined);
    render(<FactoryTestTab />); fireEvent.click(screen.getByText('factory.selectFile'));
    await waitFor(() => expect((screen.getByText('factory.start').closest('button') as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByText('factory.start'));
    expect(mocks.start).toHaveBeenCalledWith('mcu.yaml', '');
    fireEvent.click(screen.getByText('factory.stop'));
    await waitFor(() => expect(mocks.stop).toHaveBeenCalled());
    expect((screen.getByText('factory.start').closest('button') as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByText('factory.selectFile').closest('button') as HTMLButtonElement).disabled).toBe(true);
  });
  it('ignores an older validation response after another YAML has been selected', async () => {
    const older = deferred<ReturnType<typeof report>>();
    mocks.open.mockResolvedValueOnce('older.yaml').mockResolvedValueOnce('latest.yaml');
    mocks.validate.mockReturnValueOnce(older.promise).mockResolvedValueOnce(report('mcu'));
    render(<FactoryTestTab />);
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('older.yaml');
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('factory.modeMcu');
    await act(async () => { older.resolve(report('app', ['stale error'])); });
    expect(screen.queryByText('stale error')).toBeNull();
    expect(screen.getByText('factory.modeMcu')).toBeTruthy();
  });
  it('ignores a restored result that arrives after selecting a new configuration', async () => {
    const oldResult = deferred<{ overallResult: string; steps: [] }>();
    mocks.result.mockReturnValue(oldResult.promise);
    mocks.open.mockResolvedValue('new.yaml');
    mocks.validate.mockResolvedValue(report('mcu'));
    render(<FactoryTestTab />);
    await waitFor(() => expect(mocks.result).toHaveBeenCalled());
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('new.yaml');
    await act(async () => { oldResult.resolve({ overallResult: 'OLD_RESULT', steps: [] }); });
    expect(screen.queryByText('OLD_RESULT')).toBeNull();
  });
  it('fetches the completed result when a restored background run terminates', async () => {
    mocks.status.mockResolvedValueOnce({ status: 'running', progress: 0 }).mockResolvedValue({ status: 'completed', progress: 1 });
    mocks.result.mockResolvedValue({ overallResult: 'RESTORED_RESULT', steps: [] });
    render(<FactoryTestTab />);
    await screen.findByText('factory.status.running');
    expect(mocks.result).not.toHaveBeenCalled();
    await screen.findByText('RESTORED_RESULT', {}, { timeout: 2000 });
    expect(mocks.result).toHaveBeenCalledTimes(1);
  });
});
