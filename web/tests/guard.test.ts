import { describe, expect, it } from 'vitest';
import { guardRule, holdConfirmed, HOLD_MS } from '../src/guard';
import type { GuardControl } from '../src/guard';

describe('Guard Mode', () => {
  const controls: GuardControl[] = ['strip_fader', 'strip_button', 'navigation', 'mute', 'master', 'transport'];
  it('allows every control when unlocked', () => {
    for (const control of controls) expect(guardRule(false, control)).toBe('allowed');
  });
  it('blocks strip controls and navigation and requires a hold for high-impact controls', () => {
    for (const control of controls.slice(0, 3)) expect(guardRule(true, control)).toBe('blocked');
    for (const control of controls.slice(3)) expect(guardRule(true, control)).toBe('hold');
  });
  it('confirms a hold at 600ms, not before', () => {
    expect(holdConfirmed(HOLD_MS - 1)).toBe(false);
    expect(holdConfirmed(HOLD_MS)).toBe(true);
  });
});
