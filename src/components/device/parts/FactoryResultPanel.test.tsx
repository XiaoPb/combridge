// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
import FactoryResultPanel from './FactoryResultPanel';
const result = { overallResult: 'PASS', measurements: {}, uuid: [3, 1, 1, 9, 0, 7] };
afterEach(cleanup);
describe('factory UID formats', () => {
  it('keeps byte UIDs as raw bytes regardless of length', () => {
    render(<FactoryResultPanel result={result} ns="gh3220" supportsUid uidFormat="bytes" />);
    expect(screen.getByText('030101090007')).toBeTruthy();
    expect(screen.queryByText(/productH=/)).toBeNull();
  });
  it('decodes the explicitly selected GH3220 MCU word format in big endian order', () => {
    render(<FactoryResultPanel result={result} ns="gh3220" supportsUid uidFormat="gh3220-mcu-words" />);
    expect(screen.getByText('productH=0x0301')).toBeTruthy();
    expect(screen.getByText('productL=0x0109')).toBeTruthy();
    expect(screen.getByText('chipId=0x0007')).toBeTruthy();
  });
  it('does not fabricate fields from invalid bytes', () => {
    render(<FactoryResultPanel result={{ ...result, uuid: [3, 1, -1, 9, 0, 7] }} ns="gh3220" supportsUid uidFormat="gh3220-mcu-words" />);
    expect(screen.queryByText(/productH=/)).toBeNull();
    expect(screen.getAllByText('--').length).toBeGreaterThan(0);
  });
});
