import { expect, it } from 'vitest';
import fixtures from '../../contracts/v1-fixtures.json';
import { parseCommand, parseServerEvent, serializeCommand } from '../src/protocol';

it('round-trips the shared v1 command fixtures', () => {
  for (const fixture of fixtures.commands) {
    const command = parseCommand(JSON.stringify(fixture));
    expect(command).not.toBeNull();
    expect(JSON.parse(serializeCommand(command!))).toEqual(fixture);
  }
});

it('parses every shared v1 event fixture', () => {
  for (const { v, ...event } of fixtures.events) {
    expect(parseServerEvent(JSON.stringify({ v, ...event }))).toEqual(event);
  }
});

it('rejects wrong versions, out-of-range commands and incomplete snapshots', () => {
  expect(parseCommand(JSON.stringify({ ...fixtures.commands[0], v: 'v2' }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'fader_move', fader: 0, position: 16384 }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'button', button: { kind: 'rec', strip: 8 } }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'vpot_turn', strip: 0, delta: 0 }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'vpot_turn', strip: 0, delta: 128 }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'vpot_press', strip: 8 }))).toBeNull();
  expect(parseCommand(JSON.stringify({ v: 'v1', type: 'select_press', strip: 0, pressed: 1 }))).toBeNull();
  const event = fixtures.events[0];
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, strips: [] } }))).toBeNull();
  const strips = event.snapshot!.strips.map(strip => ({ ...strip, vpot: { ...strip.vpot, value: 12 } }));
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, strips } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, timecode: 'short' } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, assignment: 'X' } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, transport: {} } }))).toBeNull();
});

it('rejects malformed meter arrays, including out-of-range peaks and non-boolean clips', () => {
  const event = fixtures.events[2];
  for (const invalid of [[], Array(8).fill({ peak: 13, clip: false }), Array(8).fill({ peak: 4, clip: 1 })]) {
    expect(parseServerEvent(JSON.stringify({ ...event, meters: invalid }))).toBeNull();
  }
});