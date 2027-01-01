import { describe, expect, it } from 'vitest';
import { classifyStockFx, stockFxLayout, mapStockParams, parseReaEqBands, parseFrequency, parseDb, formatShortBandType, formatShortFreq, freqToX, xToFreq, dbToY, yToDb, eqResponse } from '../src/ui/StockFxPanel';
import type { ReaperFxParam } from '../src/protocol';

const param = (index: number, name: string): ReaperFxParam => ({ index, name, value: 0.5, display: '0' });

describe('stock FX', () => {
  it('classifies stock names and rejects other plugins', () => {
    expect(classifyStockFx('VST: ReaEQ (Cockos)')).toBe('reaeq');
    expect(classifyStockFx('REACOMP')).toBe('reacomp');
    expect(classifyStockFx('VST: ReaVerbate (Cockos)')).toBe('reaverbate');
    expect(classifyStockFx('Other FX')).toBeNull();
  });

  it('parses numbered and named EQ bands including numbered shelf and pass bands', () => {
    const labels = ['Low Shelf', 'Band 2', 'Band12', 'High Shelf 4', 'High Pass 5', 'Low Pass 6', 'Notch 7', 'Band Pass 8', 'All Pass 9', 'Alt 2 10'];
    const params = labels.flatMap((label, index) => [param(index * 3, `Freq-${label}`), param(index * 3 + 1, `Gain-${label}`), param(index * 3 + 2, `BW-${label}`)]);
    params.push(param(30, 'Enabled-Band 2'), param(31, 'Bypass-Band 2'), param(32, 'Type-Band 2'));
    const bands = parseReaEqBands(params);
    expect(bands.map(band => band.label)).toEqual(['Low Shelf', 'Band 2', 'Band 12', 'High Shelf 4', 'High Pass 5', 'Low Pass 6', 'Notch 7', 'Band Pass 8', 'All Pass 9', 'Alt 2 10']);
    expect(bands[1].enabled?.index).toBe(30);
    expect(bands[1].bypass?.index).toBe(31);
    expect(bands[1].type?.index).toBe(32);
    expect(bands[1].bw?.index).toBe(5);
    expect(stockFxLayout('ReaEQ', params)).toBe('reaeq');
    expect(stockFxLayout('ReaEQ', [param(0, 'Output')])).toBeNull();
    expect(stockFxLayout('Other plugin', params)).toBeNull();
  });

  it('parses formatted frequency and gain values including bare REAPER numbers', () => {
    expect(parseFrequency('250.0 Hz')).toBe(250);
    expect(parseFrequency('2.4 kHz')).toBe(2400);
    expect(parseFrequency('137.5')).toBe(137.5);
    expect(parseFrequency('invalid')).toBeNull();
    expect(parseDb('+3.5 dB')).toBe(3.5);
    expect(parseDb('-6.2')).toBe(-6.2);
    expect(parseDb('0.0')).toBe(0);
    expect(parseDb('-inf dB')).toBe(-Infinity);
    expect(parseDb('-inf')).toBe(-Infinity);
    expect(parseDb('unknown')).toBeNull();
  });

  it('round trips and clamps logarithmic coordinates matching ReaEQ 30 Hz to 24 kHz', () => {
    for (const hz of [30, 100, 1000, 10000, 20000, 24000]) expect(xToFreq(freqToX(hz))).toBeCloseTo(hz, 6);
    for (const db of [-18, -12, 0, 12, 18]) expect(yToDb(dbToY(db))).toBeCloseTo(db, 6);
    expect(freqToX(1)).toBe(0);
    expect(freqToX(30000)).toBe(1);
    expect(xToFreq(-1)).toBe(30);
    expect(dbToY(100)).toBe(0);
    expect(yToDb(2)).toBe(-18);
  });

  it('sums EQ responses and ignores disabled bands', () => {
    const f = { ...param(0, 'Freq-Band 1'), display: '1 kHz' };
    const g = { ...param(1, 'Gain-Band 1'), display: '0 dB' };
    const bw = { ...param(2, 'BW-Band 1'), display: '1.50 oct' };
    const flat = parseReaEqBands([f, g, bw]);
    expect(eqResponse(flat, 1000)).toBeCloseTo(0);
    const boosted = parseReaEqBands([f, { ...g, display: '+6 dB' }, bw]);
    expect(eqResponse(boosted, 1000)).toBeCloseTo(6);
    expect(eqResponse([...boosted, ...boosted], 1000)).toBeCloseTo(12);
    expect(eqResponse(boosted, 1000)).toBeGreaterThan(eqResponse(boosted, 100));
    const disabled = parseReaEqBands([f, { ...g, display: '+6 dB' }, { ...param(3, 'Enabled-Band 1'), value: 0 }]);
    expect(eqResponse(disabled, 1000)).toBe(0);
    const highPass = parseReaEqBands([{ ...f, name: 'Freq-High Pass' }]);
    expect(eqResponse(highPass, 500)).toBeCloseTo(-12);
  });

  it('maps compressor aliases without matching unrelated parameters', () => {
    const mapped = mapStockParams('reacomp', [param(0, 'Thresh'), param(1, 'Auto MakeUp'), param(2, 'Ratio'), param(3, 'Noise')]);
    expect(mapped.map(([name, value]) => [name, value.index])).toEqual([
      ['Threshold', 0], ['Ratio', 2], ['Auto Make-up', 1],
    ]);
  });

  it('formats compact EQ chip labels', () => {
    expect(formatShortBandType('Low Shelf', 0)).toBe('LS');
    expect(formatShortBandType('High Shelf 4', 1)).toBe('HS');
    expect(formatShortBandType('Band 2', 8)).toBe('B');
    expect(formatShortBandType('High Pass 5', 4)).toBe('HP');
    expect(formatShortBandType('Low Pass 6', null)).toBe('LP');
    expect(formatShortFreq('137.5', 100)).toBe('138');
    expect(formatShortFreq('4935.4', 1000)).toBe('4.9k');
  });

  it('maps reverb controls', () => {
    const mapped = mapStockParams('reaverbate', [param(0, 'Room Size'), param(1, 'Damp'), param(2, 'Stereo Width'), param(3, 'Initial Delay'), param(4, 'Lowpass'), param(5, 'Highpass'), param(6, 'Wet'), param(7, 'Dry')]);
    expect(mapped.map(([name]) => name)).toEqual(['Room Size', 'Damp', 'Stereo Width', 'Initial Delay', 'Lowpass', 'Highpass', 'Wet', 'Dry']);
  });
});
