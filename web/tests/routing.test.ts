import { describe, expect, it } from 'vitest';
import { guardRule } from '../src/guard';
import { defaultSendMode, hardwareChoices, hasTrackRouting, routeDeleteRule, sendTargets } from '../src/ui/RoutingPanel';

const tracks = [
  { index: 6, name: 'Drums Bus', is_folder: true },
  { index: 2, name: 'Bass', is_folder: false },
  { index: 0, name: 'Master', is_folder: false },
  { index: 4, name: 'Source', is_folder: true },
  { index: 3, name: 'Vocals Bus', is_folder: true },
  { index: 1, name: 'Guitar', is_folder: false },
];

const outputs = [
  { dst_chan: 0, stereo: true, label: 'Main L / Main R' },
  { dst_chan: 0, stereo: false, label: 'Main L' },
  { dst_chan: 1, stereo: false, label: 'Main R' },
];

describe('routing policy', () => {
  it('offers folders first, then track index within each group, excluding self and Master', () => {
    expect(sendTargets(tracks, 4).map(target => target.index)).toEqual([3, 6, 1, 2]);
  });

  it('uses Post-Fader for track sends and Master hardware, and Pre-Fader Post-FX for track hardware', () => {
    expect(defaultSendMode(4, 0)).toBe(0);
    expect(defaultSendMode(4, 1)).toBe(3);
    expect(defaultSendMode(0, 1)).toBe(0);
  });

  it('filters hardware choices without replacing their REAPER labels', () => {
    expect(hardwareChoices(outputs, true)).toEqual([outputs[0]]);
    expect(hardwareChoices(outputs, false)).toEqual(outputs.slice(1));
  });

  it('excludes the parent toggle and track sends from Master routing', () => {
    expect(hasTrackRouting(4)).toBe(true);
    expect(hasTrackRouting(0)).toBe(false);
    expect(sendTargets(tracks, 0)).toEqual([]);
  });

  it('holds Delete when unlocked and Mute when locked, and blocks Delete when locked', () => {
    expect(routeDeleteRule(false)).toBe('hold');
    expect(routeDeleteRule(true)).toBe('blocked');
    expect(guardRule(false, 'mute')).toBe('allowed');
    expect(guardRule(true, 'mute')).toBe('hold');
  });
});
