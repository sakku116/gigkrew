import { describe, expect, it, vi } from 'vitest';
import fixtures from '../../contracts/v1-fixtures.json';
import { RigConnection } from '../src/connection';
import type { RigState } from '../src/connection';
import { parseCommand, parseServerEvent } from '../src/protocol';
import type { RigCommand } from '../src/protocol';
import { FakeSocketAdapter } from './fake-socket';

const initial = parseServerEvent(JSON.stringify(fixtures.events[0]));
if (initial?.type !== 'snapshot') throw new Error('Missing Mixer Snapshot fixture');
const seed = initial.snapshot;

function setup() {
  const adapter = new FakeSocketAdapter();
  const scheduled: (() => void)[] = [];
  const rig = new RigConnection(adapter, callback => scheduled.push(callback));
  const states: RigState[] = [];
  const unsubscribe = rig.subscribe(state => states.push(state));
  rig.connect('ws://test/ws');
  return {
    rig, adapter, states, unsubscribe,
    frame() { for (const callback of scheduled.splice(0)) callback(); },
    get latest() { return states.at(-1)!; },
    get commands() { return adapter.latest.sent.map(parseCommand); },
    open() {
      adapter.latest.handlers.open();
      adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'snapshot', snapshot: seed }));
    },
  };
}

const move = (fader: number, position: number): RigCommand => ({ type: 'fader_move', fader, position });
const touch = (fader: number, touched: boolean): RigCommand => ({ type: 'fader_touch', fader, touched });
const mute: RigCommand = { type: 'button', button: { kind: 'mute', strip: 1 } };
const bankRight: RigCommand = { type: 'button', button: { kind: 'bank_right' } };

describe('RigConnection', () => {
  it('delivers connection state and the first Mixer Snapshot to subscribers', () => {
    const test = setup();
    expect(test.latest.status).toBe('connecting');
    expect(test.adapter.latest.url).toBe('ws://test/ws');
    test.open();
    expect(test.latest).toEqual({ status: 'connected', snapshot: seed, error: null });
    test.unsubscribe();
    test.rig.disconnect();
    expect(test.latest.status).toBe('connected');
  });

  it('sends only the latest move per fader on the next animation frame', () => {
    const test = setup();
    test.open();
    test.rig.send(move(1, 2));
    test.rig.send(move(8, 3));
    test.rig.send(move(1, 4));
    test.rig.send(move(8, 5));
    expect(test.commands).toEqual([]);
    test.frame();
    expect(test.commands).toEqual([move(1, 4), move(8, 5)]);
    test.frame();
    expect(test.commands).toHaveLength(2);
  });

  it('never coalesces touch or button commands and flushes moves before a release or bank bang', () => {
    const test = setup();
    test.open();
    const commands = [touch(1, true), touch(8, true), move(1, 3), move(1, 4), touch(1, false),
      mute, mute, move(8, 6), bankRight, touch(8, false)];
    for (const command of commands) test.rig.send(command);
    const expected = commands.filter(command => !(command.type === 'fader_move' && command.position === 3));
    expect(test.commands).toEqual(expected);
    test.frame();
    expect(test.commands).toEqual(expected);
  });

  it('flushes queued fader moves before Send selection, Flip or a modified panel action', () => {
    const test = setup();
    test.open();
    const commands: RigCommand[] = [
      move(0, 200), { type: 'send_select', slot: 3 },
      move(0, 300), { type: 'button', button: { kind: 'flip' } },
      { type: 'modified', modifier: 'option', action: { type: 'vpot_press', strip: 0 } },
      { type: 'modified', modifier: 'control', action: { type: 'button', button: { kind: 'function_key', index: 3 } } },
    ];
    for (const command of commands) test.rig.send(command);
    test.frame();
    expect(test.commands).toEqual(commands);
  });

  it('keeps a held fader optimistic without hiding other fader, scribble or LED updates', () => {
    const test = setup();
    test.open();
    test.rig.send(touch(0, true));
    test.rig.send(move(0, 4_000));
    test.frame();
    expect(test.latest.snapshot?.strips[0].fader.position).toBe(4_000);
    const remote = {
      ...seed,
      strips: seed.strips.map((strip, index) => index === 0
        ? { ...strip, fader: { position: 1_000, db_tenths: -552 }, mute: 'on', scribble_top: 'New    ' }
        : strip),
      master: { position: 8_000, db_tenths: -210 },
    };
    const incoming = JSON.stringify({ v: 'v1', type: 'snapshot', snapshot: remote });
    test.adapter.latest.handlers.message(incoming);
    expect(test.latest.snapshot?.strips[0]).toMatchObject({
      fader: { position: 4_000, db_tenths: 0 }, mute: 'on', scribble_top: 'New    ',
    });
    expect(test.latest.snapshot?.master.position).toBe(8_000);
    test.rig.send(touch(0, false));
    expect(test.latest.snapshot?.strips[0].fader.position).toBe(4_000);
    test.adapter.latest.handlers.message(incoming);
    expect(test.latest.snapshot?.strips[0].fader).toEqual({ position: 1_000, db_tenths: -552 });
  });

  it('patches meters without replacing the mixer state or clearing a held fader', () => {
    const test = setup();
    const meters = fixtures.events[2];
    const feedback = JSON.stringify(meters);
    test.adapter.latest.handlers.message(feedback);
    expect(test.latest.snapshot).toBeNull();
    test.open();
    test.rig.send(touch(0, true));
    test.rig.send(move(0, 7_000));
    test.frame();
    test.adapter.latest.handlers.message(feedback);
    const strips = test.latest.snapshot?.strips;
    expect(strips?.map(strip => strip.meter)).toEqual(meters.meters);
    expect(strips?.[0]).toEqual({ ...seed.strips[0], meter: meters.meters![0],
      fader: { ...seed.strips[0].fader, position: 7_000 } });
    expect(test.latest.snapshot?.master).toEqual(seed.master);
    test.rig.send(touch(0, false));
    expect(test.commands).toEqual([touch(0, true), move(0, 7_000), touch(0, false)]);
    expect(test.latest.snapshot?.strips[0].fader.position).toBe(7_000);
  });

  it('refreshes a stationary touch only for as long as the finger holds the fader', () => {
    vi.useFakeTimers();
    try {
      const test = setup();
      test.open();
      test.rig.send(touch(0, true));
      vi.advanceTimersByTime(1_000);
      test.rig.send(touch(0, false));
      vi.advanceTimersByTime(2_000);
      expect(test.commands).toEqual([touch(0, true), touch(0, true), touch(0, false)]);
    } finally {
      vi.useRealTimers();
    }
  });

  it('drops queued moves and stale socket callbacks across reconnect', () => {
    const test = setup();
    test.open();
    test.rig.send(touch(0, true));
    test.rig.send(move(0, 5_000));
    const old = test.adapter.latest;
    old.handlers.close();
    expect(test.latest.status).toBe('reconnecting');
    test.rig.send(mute);
    test.rig.connect('ws://test/ws');
    test.open();
    old.handlers.message(JSON.stringify(fixtures.events[1]));
    test.frame();
    expect(test.latest).toEqual({ status: 'connected', snapshot: seed, error: null });
    expect(test.commands).toEqual([]);
    expect(old.sent.map(parseCommand)).toEqual([touch(0, true)]);
  });

  it('reports malformed events and Bridge errors without replacing a valid snapshot', () => {
    const test = setup();
    test.open();
    test.adapter.latest.handlers.message('{');
    expect(test.latest.error).toMatch(/Unexpected message/);
    test.adapter.latest.handlers.message(JSON.stringify(fixtures.events[1]));
    expect(test.latest.error).toBe(fixtures.events[1].message);
    expect(test.latest.snapshot).toEqual(seed);
  });
});


describe('reconnect and Access Gate', () => {
  it('backs off to five seconds and resyncs after reconnect', () => {
    const adapter = new FakeSocketAdapter();
    const timers: { callback: () => void; delay: number }[] = [];
    const rig = new RigConnection(adapter, () => {}, {
      token: 'abc',
      schedule: (callback, delay) => { timers.push({ callback, delay }); return timers.length as unknown as ReturnType<typeof setTimeout>; },
      cancel: () => {},
    });
    let latest: RigState | undefined;
    rig.subscribe(state => { latest = state; });
    rig.connect('ws://test/ws');
    expect(adapter.latest.url).toBe('ws://test/ws?token=abc');
    for (const delay of [500, 1000, 2000, 4000, 5000, 5000]) {
      adapter.latest.handlers.close();
      expect(timers.at(-1)?.delay).toBe(delay);
      timers.at(-1)!.callback();
    }
    adapter.latest.handlers.open();
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'snapshot', snapshot: seed }));
    expect(latest?.status).toBe('connected');
    expect(latest?.snapshot).toEqual(seed);
    rig.disconnect();
  });

  it('stops retrying for auth and reconnects after PIN login', async () => {
    const adapter = new FakeSocketAdapter();
    const schedule = vi.fn();
    let authenticated = false;
    const fetcher = vi.fn(async (path: string | URL | Request) => {
      if (path === '/api/auth/login') {
        authenticated = true;
        return new Response(JSON.stringify({ ok: true, token: 'new-token' }));
      }
      return new Response(JSON.stringify({ auth_required: true, authenticated }));
    }) as typeof fetch;
    const rig = new RigConnection(adapter, () => {}, { fetch: fetcher, schedule });
    let latest: RigState | undefined;
    rig.subscribe(state => { latest = state; });
    rig.connect('ws://test/ws');
    await vi.waitFor(() => expect(latest?.status).toBe('auth_required'));
    expect(schedule).not.toHaveBeenCalled();
    expect(await rig.login('1234')).toBe(true);
    await vi.waitFor(() => expect(adapter.latest?.url).toBe('ws://test/ws?token=new-token'));
    adapter.latest.handlers.open();
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'snapshot', snapshot: seed }));
    expect(latest?.snapshot).toEqual(seed);
    rig.disconnect();
  });

  it('invokes browser fetch unbound so Window.fetch never throws Illegal invocation', async () => {
    const adapter = new FakeSocketAdapter();
    const schedule = vi.fn();
    async function strictWindowFetch(this: unknown): Promise<Response> {
      if (this !== undefined) throw new TypeError('Illegal invocation');
      return new Response(JSON.stringify({ auth_required: true, authenticated: false }));
    }
    const rig = new RigConnection(adapter, () => {}, { fetch: strictWindowFetch as typeof fetch, schedule });
    let latest: RigState | undefined;
    rig.subscribe(state => { latest = state; });
    rig.connect('ws://test/ws');
    await vi.waitFor(() => expect(latest?.status).toBe('auth_required'));
    expect(schedule).not.toHaveBeenCalled();
    rig.disconnect();
  });
});
