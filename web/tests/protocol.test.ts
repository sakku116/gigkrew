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
  const event = fixtures.events[0];
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, strips: [] } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, timecode: 'short' } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, assignment: 'X' } }))).toBeNull();
  expect(parseServerEvent(JSON.stringify({ ...event, snapshot: { ...event.snapshot, transport: {} } }))).toBeNull();
});