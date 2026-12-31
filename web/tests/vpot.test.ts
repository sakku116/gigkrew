import { expect, it } from 'vitest';
import type { VpotSnapshot } from '../src/protocol';
import { ringLedOn } from '../src/ui/Vpot';

it('lights the right LEDs for each ring mode and leaves zero dark', () => {
  const leds = Array.from({ length: 11 }, (_, i) => i + 1);
  const cases: [VpotSnapshot['mode'], number, number[]][] = [
    ['single', 11, [11]],
    ['boost_cut', 2, [2, 3, 4, 5, 6]],
    ['boost_cut', 8, [6, 7, 8]],
    ['wrap', 3, [1, 2, 3]],
    ['spread', 2, [5, 6, 7]],
  ];
  for (const [mode, value, lit] of cases) {
    expect(leds.filter(led => ringLedOn({ mode, value, center_led: false }, led))).toEqual(lit);
    expect(leds.some(led => ringLedOn({ mode, value: 0, center_led: true }, led))).toBe(false);
  }
});
