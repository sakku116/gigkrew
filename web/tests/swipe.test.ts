import { describe, expect, it } from 'vitest';
import { swipeHalf } from '../src/ui/MixerDeck';

describe('Strip page swipe', () => {
  it('switches only for deliberate horizontal gestures', () => {
    expect(swipeHalf(-50, 10)).toBe(1);
    expect(swipeHalf(50, -10)).toBe(0);
    expect(swipeHalf(39, 0)).toBeNull();
    expect(swipeHalf(50, 60)).toBeNull();
  });
});
