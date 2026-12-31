import { describe, expect, it } from 'vitest';
import { feedbackLoop } from '../src/ui/SetupModal';

describe('MIDI setup', () => {
  it('rejects only matching non-empty port names', () => {
    expect(feedbackLoop('', '')).toBe(false);
    expect(feedbackLoop('DAW-to-GigKrew', 'DAW-to-GigKrew')).toBe(true);
    expect(feedbackLoop('DAW-to-GigKrew', 'GigKrew-to-DAW')).toBe(false);
  });
});
