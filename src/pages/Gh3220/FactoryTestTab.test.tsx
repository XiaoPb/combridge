// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
const mocks = vi.hoisted(() => ({ open: vi.fn(), validate: vi.fn(), start: vi.fn(), stop: vi.fn(), status: vi.fn(), result: vi.fn(), onTopic: vi.fn() }));
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: mocks.open }));
// 事件驱动：产测进度订阅在测试里换成可断言的桩
vi.mock('../../api/events', () => ({ onTopic: mocks.onTopic }));
vi.mock('../../api/gh3220', () => ({ gh3220Api: { factoryTestValidateConfig: mocks.validate, factoryTestStart: mocks.start, factoryTestStop: mocks.stop, factoryTestStatus: mocks.status, factoryTestGetResult: mocks.result } }));
vi.mock('../../components/device/parts/FactoryResultPanel', () => ({ default: ({ result }: { result: { overallResult: string } | null }) => <div>{result?.overallResult}</div> }));
import FactoryTestTab from './FactoryTestTab';
const report = (computeMode: 'mcu' | 'app', errors: string[] = []) => ({ computeMode, errors, totalTests: 4, enabledTests: 4, resolvedFiles: [] });
function deferred<T>() { let resolve!: (value: T) => void; const promise = new Promise<T>(r => { resolve = r; }); return { promise, resolve }; }
describe('GH3220 factory configuration and cancellation', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.status.mockResolvedValue({ status: 'idle', progress: 0 });
    mocks.result.mockResolvedValue(null);
    mocks.onTopic.mockResolvedValue(() => {});
  });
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
    // 最新的一次校验必须针对「当前输入的 YAML」。
    // mcu 模式不读 ini，所以目录参数按规范传空串（带目录只会制造假错误）。
    expect(mocks.validate).toHaveBeenLastCalledWith('new.yaml', '');
    expect(screen.getByText('factory.modeMcu')).toBeTruthy();
  });

  it('does not pass an ini directory to validation in mcu mode', async () => {
    // 先选一个目录（此时模式未知，会带上目录探一次），再选 mcu 的 YAML：
    // 最终生效的那次校验不能带目录 —— mcu 不读 ini，带目录只会制造假错误。
    mocks.open.mockResolvedValueOnce('app.yaml').mockResolvedValueOnce('/stale/dir').mockResolvedValueOnce('mcu.yaml');
    mocks.validate.mockImplementation(async (config: string) => report(config === 'mcu.yaml' ? 'mcu' : 'app'));
    render(<FactoryTestTab />);

    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('factory.modeApp');
    fireEvent.click(screen.getByText('factory.selectDir'));
    await act(async () => {});
    // 切到 mcu 配置
    fireEvent.click(screen.getByText('factory.selectFile'));
    await screen.findByText('factory.modeMcu');
    await act(async () => {});

    const calls = mocks.validate.mock.calls;
    const last = calls[calls.length - 1];
    expect(last[0]).toBe('mcu.yaml');
    expect(last[1]).toBe('');
    // mcu 下界面不再要求 ini 目录
    expect(screen.queryByText('factory.selectDir')).toBeNull();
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

  it('drives status from the progress event instead of polling', async () => {
    // 后端事件到达后，界面状态应立即更新（不依赖 500ms 轮询）
    let emit: ((payload: unknown) => void) | null = null;
    mocks.onTopic.mockImplementation(async (_topic: string, cb: (p: unknown) => void) => {
      emit = cb;
      return () => {};
    });
    mocks.status.mockResolvedValue({ status: 'running', progress: 0 });
    mocks.result.mockResolvedValue(null);
    render(<FactoryTestTab />);
    await waitFor(() => expect(emit).not.toBeNull());

    await act(async () => {
      emit?.({
        status: 'waiting_for_environment_switch',
        currentStep: 'environment_switch',
        progress: 0.5,
        message: 'waiting',
      });
    });
    // 视图应反映事件里的等待态
    expect(screen.getByText('factory.status.waiting_for_environment_switch')).toBeTruthy();
  });
});
