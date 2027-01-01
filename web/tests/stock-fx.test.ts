import { describe, expect, it } from 'vitest';
import { classifyStockFx, mapStockParams } from '../src/ui/StockFxPanel';
import type { ReaperFxParam } from '../src/protocol';

const param = (index: number, name: string): ReaperFxParam => ({ index, name, value: 0.5, display: '0' });

describe('stock FX', () => {
  it('classifies stock names and rejects other plugins', () => {
    expect(classifyStockFx('VST: ReaEQ (Cockos)')).toBe('reaeq');
    expect(classifyStockFx('REACOMP')).toBe('reacomp');
    expect(classifyStockFx('VST: ReaVerbate (Cockos)')).toBe('reaverbate');
    expect(classifyStockFx('Other FX')).toBeNull();
  });

  it('maps compressor aliases without matching unrelated parameters', () => {
    const mapped = mapStockParams('reacomp', [param(0, 'Thresh'), param(1, 'Auto MakeUp'), param(2, 'Ratio'), param(3, 'Noise')]);
    expect(mapped.map(([name, value]) => [name, value.index])).toEqual([
      ['Threshold', 0], ['Ratio', 2], ['Auto Make-up', 1],
    ]);
  });

  it('maps reverb controls', () => {
    const mapped = mapStockParams('reaverbate', [param(0, 'Room Size'), param(1, 'Damp'), param(2, 'Stereo Width'), param(3, 'Initial Delay'), param(4, 'Lowpass'), param(5, 'Highpass'), param(6, 'Wet'), param(7, 'Dry')]);
    expect(mapped.map(([name]) => name)).toEqual(['Room Size', 'Damp', 'Stereo Width', 'Initial Delay', 'Lowpass', 'Highpass', 'Wet', 'Dry']);
  });
});
