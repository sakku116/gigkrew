import { describe, expect, it } from 'vitest';
import { groupFxParams } from '../src/ui/FxParamTree';
import type { ReaperFxParam } from '../src/protocol';

const p = (index: number, name: string): ReaperFxParam => ({ index, name, value: 0.5, display: '50 %' });

describe('groupFxParams', () => {
  it('collapses single-child prefix chains into combined group headers', () => {
    const { groups, ungrouped } = groupFxParams([
      p(0, 'Roses Amp Gain'),
      p(1, 'Roses Amp Bass'),
      p(2, 'Roses Amp Middle'),
      p(3, 'Roses Amp Treble'),
      p(4, 'Amp Type'),
      p(5, 'Bypass'),
    ]);
    expect(groups).toHaveLength(1);
    expect(groups[0].name).toBe('Roses Amp');
    expect(groups[0].subgroups).toHaveLength(0);
    expect(groups[0].items.map(i => i.label)).toEqual(['Gain', 'Bass', 'Middle', 'Treble']);
    expect(ungrouped.map(i => i.label)).toEqual(['Bypass', 'Amp Type']);
  });

  it('nests multi-branch prefixes cleanly', () => {
    const { groups } = groupFxParams([
      p(0, 'Delay Left Time'),
      p(1, 'Delay Left Feedback'),
      p(2, 'Delay Right Time'),
      p(3, 'Delay Right Feedback'),
    ]);
    expect(groups).toHaveLength(1);
    expect(groups[0].name).toBe('Delay');
    expect(groups[0].subgroups.map(g => g.name)).toEqual(['Delay Left', 'Delay Right']);
    expect(groups[0].subgroups[0].items.map(i => i.label)).toEqual(['Time', 'Feedback']);
  });

  it('leaves completely flat params ungrouped', () => {
    const { groups, ungrouped } = groupFxParams([p(0, 'Threshold'), p(1, 'Ratio'), p(2, 'Attack')]);
    expect(groups).toHaveLength(0);
    expect(ungrouped.map(i => i.label)).toEqual(['Threshold', 'Ratio', 'Attack']);
  });
});
