import { describe, expect, it, vi } from 'vitest';
import type { VNode } from 'preact';
import fixtures from '../../contracts/v1-fixtures.json';

const hooks = vi.hoisted(() => ({
  states: new Map<string, unknown[]>(),
  refs: new Map<string, { current: unknown }[]>(),
  effects: new Map<string, { deps: unknown[] | undefined; run: () => void }[]>(),
  pendingEffects: [] as (() => void)[],
  path: 'root',
  stateIdx: 0,
  refIdx: 0,
  effectIdx: 0,
}));

vi.mock('preact/hooks', () => ({
  useState: (initial: unknown) => {
    const key = hooks.path;
    const idx = hooks.stateIdx++;
    let list = hooks.states.get(key);
    if (!list) {
      list = [];
      hooks.states.set(key, list);
    }
    if (!(idx in list)) list[idx] = typeof initial === 'function' ? (initial as () => unknown)() : initial;
    return [
      list[idx],
      (next: unknown) => {
        const cur = list![idx];
        list![idx] = typeof next === 'function' ? (next as (prev: unknown) => unknown)(cur) : next;
      },
    ];
  },
  useRef: (initial: unknown) => {
    const key = hooks.path;
    const idx = hooks.refIdx++;
    let list = hooks.refs.get(key);
    if (!list) {
      list = [];
      hooks.refs.set(key, list);
    }
    if (!(idx in list)) list[idx] = { current: initial };
    return list[idx];
  },
  useEffect: (fn: () => void, deps?: unknown[]) => {
    const key = hooks.path;
    const idx = hooks.effectIdx++;
    let list = hooks.effects.get(key);
    if (!list) {
      list = [];
      hooks.effects.set(key, list);
    }
    const prev = list[idx];
    const changed = !prev || !deps || !prev.deps || deps.length !== prev.deps.length
      || deps.some((d, i) => !Object.is(d, prev.deps![i]));
    if (changed) {
      list[idx] = { deps, run: fn };
      hooks.pendingEffects.push(fn);
    }
  },
}));

import { RigConnection } from '../src/connection';
import type { RigState } from '../src/connection';
import {
  REAPER_UNITY_NORM,
  formatDbTenths,
  formatPan,
  parseCommand,
  parseServerEvent,
  reaperVisibleTracks,
  serializeCommand,
} from '../src/protocol';
import type {
  ReaperFxInfo,
  ReaperFxParam,
  ReaperSnapshot,
  ReaperTrackSnapshot,
  RigCommand,
} from '../src/protocol';
import { ReaperDeck } from '../src/ui/ReaperDeck';
import { TopBar } from '../src/ui/TopBar';
import { TrackInspector, filterFxParams } from '../src/ui/TrackInspector';
import { FakeSocketAdapter } from './fake-socket';

function resetHooks() {
  hooks.states.clear();
  hooks.refs.clear();
  hooks.effects.clear();
  hooks.pendingEffects = [];
  hooks.path = 'root';
  hooks.stateIdx = 0;
  hooks.refIdx = 0;
  hooks.effectIdx = 0;
}

function flushEffects() {
  const queue = hooks.pendingEffects.splice(0);
  for (const fn of queue) fn();
}

type AnyVNode = VNode<Record<string, unknown>>;

function renderRoot<P>(Component: (props: P) => unknown, props: P): unknown {
  return expand({ type: Component, props } as unknown as AnyVNode, 'root');
}

function expand(node: unknown, path = 'root'): unknown {
  if (Array.isArray(node)) return node.map((child, i) => expand(child, `${path}.${i}`));
  if (!node || typeof node !== 'object' || !('type' in node)) return node;
  const vnode = node as AnyVNode;
  if (typeof vnode.type === 'function') {
    const prev = { path: hooks.path, stateIdx: hooks.stateIdx, refIdx: hooks.refIdx, effectIdx: hooks.effectIdx };
    hooks.path = `${path}:${vnode.type.name || 'fn'}`;
    hooks.stateIdx = 0;
    hooks.refIdx = 0;
    hooks.effectIdx = 0;
    const out = (vnode.type as (props: Record<string, unknown>) => unknown)(vnode.props ?? {});
    const expanded = expand(out, hooks.path);
    hooks.path = prev.path;
    hooks.stateIdx = prev.stateIdx;
    hooks.refIdx = prev.refIdx;
    hooks.effectIdx = prev.effectIdx;
    return expanded;
  }
  const children = vnode.props?.children;
  if (children === undefined) return vnode;
  return { ...vnode, props: { ...vnode.props, children: expand(children, `${path}/${String(vnode.type)}`) } };
}

function nodes(node: unknown): AnyVNode[] {
  if (Array.isArray(node)) return node.flatMap(nodes);
  if (!node || typeof node !== 'object' || !('props' in node)) return [];
  const vnode = node as AnyVNode;
  return [vnode, ...nodes(vnode.props?.children)];
}

function text(node: unknown): string {
  if (Array.isArray(node)) return node.map(text).join('');
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (node && typeof node === 'object' && 'props' in node) return text((node as AnyVNode).props?.children);
  return '';
}

function makeTrack(overrides: Partial<ReaperTrackSnapshot> & { index: number; name: string }): ReaperTrackSnapshot {
  return {
    color: null,
    folder_depth: 0,
    is_folder: false,
    parent_index: null,
    volume_norm: REAPER_UNITY_NORM,
    db_tenths: 0,
    pan: 0,
    mute: false,
    solo: false,
    rec_arm: false,
    selected: false,
    has_fx: false,
    send_count: 0,
    meter_peak: 0,
    meter_clip: false,
    ...overrides,
  };
}

function sampleSnapshot(): ReaperSnapshot {
  return {
    connected: true,
    url: 'http://127.0.0.1:8080',
    fx_bridge_ready: true,
    master: {
      volume_norm: REAPER_UNITY_NORM,
      db_tenths: 0,
      pan: 0,
      mute: false,
      meter_peak: 6,
      meter_clip: false,
    },
    tracks: [
      makeTrack({ index: 1, name: 'FOH Master Bus', is_folder: true, folder_depth: 0, color: '#e67e22', has_fx: true }),
      makeTrack({ index: 2, name: 'Drums Bus', is_folder: true, folder_depth: 1, parent_index: 1, color: '#3498db', has_fx: true, send_count: 2 }),
      makeTrack({ index: 3, name: 'Kick Drum In', folder_depth: 2, parent_index: 2, db_tenths: -64, pan: -0.5 }),
      makeTrack({ index: 4, name: 'Snare Top Mic', folder_depth: 2, parent_index: 2, db_tenths: -20, pan: 0.32 }),
      makeTrack({ index: 5, name: 'Lead Vocal Main', folder_depth: 1, parent_index: 1, db_tenths: 15, pan: 0, has_fx: true }),
      makeTrack({ index: 6, name: 'Click & Cues', folder_depth: 0, parent_index: null, db_tenths: null, volume_norm: 0, pan: 1 }),
    ],
    transport: {
      playing: true,
      paused: false,
      recording: false,
      repeat: false,
      position_str: '1:24.500',
      beats_str: '42.3.00',
    },
    markers: [
      { id: 1, name: 'Intro', position: 0, color: '#2ecc71' },
      { id: 2, name: 'Chorus 1', position: 84.5, color: '#e74c3c' },
    ],
  };
}

describe('REAPER protocol helpers and wire parsing', () => {
  it('formats dB tenths and bipolar pan readouts cleanly', () => {
    expect(formatDbTenths(null)).toBe('-inf');
    expect(formatDbTenths(0)).toBe('+0.0 dB');
    expect(formatDbTenths(-64)).toBe('-6.4 dB');
    expect(formatDbTenths(120)).toBe('+12.0 dB');

    expect(formatPan(0)).toBe('C');
    expect(formatPan(0.004)).toBe('C');
    expect(formatPan(-0.5)).toBe('50%L');
    expect(formatPan(0.32)).toBe('32%R');
    expect(formatPan(-1)).toBe('100%L');
    expect(formatPan(1)).toBe('100%R');
  });

  it('computes visible tracks, nested folder collapse, hidden counts, and folder colors', () => {
    const tracks = sampleSnapshot().tracks;

    const all = reaperVisibleTracks(tracks, new Set());
    expect(all.map(v => v.track.index)).toEqual([1, 2, 3, 4, 5, 6]);
    expect(all.find(v => v.track.index === 3)?.folderColor).toBe('#3498db');
    expect(all.find(v => v.track.index === 5)?.folderColor).toBe('#e67e22');
    expect(all.find(v => v.track.index === 6)?.folderColor).toBeNull();

    const innerCollapsed = reaperVisibleTracks(tracks, new Set([2]));
    expect(innerCollapsed.map(v => v.track.index)).toEqual([1, 2, 5, 6]);
    expect(innerCollapsed.find(v => v.track.index === 2)).toMatchObject({ collapsed: true, hiddenCount: 2 });

    const outerCollapsed = reaperVisibleTracks(tracks, new Set([1]));
    expect(outerCollapsed.map(v => v.track.index)).toEqual([1, 6]);
    expect(outerCollapsed.find(v => v.track.index === 1)).toMatchObject({ collapsed: true, hiddenCount: 4 });

    const bothCollapsed = reaperVisibleTracks(tracks, new Set([1, 2]));
    expect(bothCollapsed.map(v => v.track.index)).toEqual([1, 6]);
    expect(bothCollapsed.find(v => v.track.index === 1)).toMatchObject({ collapsed: true, hiddenCount: 4 });
  });

  it('parses reaper_snapshot events and round-trips reaper commands', () => {
    const snap = sampleSnapshot();
    const parsed = parseServerEvent(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: snap }));
    expect(parsed).toEqual({ type: 'reaper_snapshot', snapshot: snap });

    expect(parseServerEvent(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: { ...snap, master: {} } }))).toBeNull();

    const commands: RigCommand[] = [
      { type: 'reaper', action: { type: 'set_volume', track: 0, volume_norm: 0.7079, touch_end: false } },
      { type: 'reaper', action: { type: 'set_pan', track: 3, pan: -0.5, touch_end: true } },
      { type: 'reaper', action: { type: 'toggle_mute', track: 2 } },
      { type: 'reaper', action: { type: 'toggle_solo', track: 2 } },
      { type: 'reaper', action: { type: 'toggle_rec_arm', track: 2 } },
      { type: 'reaper', action: { type: 'select_track', track: 2 } },
      { type: 'reaper', action: { type: 'transport', command: 'play' } },
      { type: 'reaper', action: { type: 'jump_marker', id: 2 } },
    ];
    for (const cmd of commands) {
      expect(parseCommand(serializeCommand(cmd))).toEqual(cmd);
    }
    expect(parseCommand(JSON.stringify({ v: 'v1', type: 'reaper', action: { type: 'set_volume', track: 1, volume_norm: 1.5, touch_end: false } }))).toBeNull();
    expect(parseCommand(JSON.stringify({ v: 'v1', type: 'reaper', action: { type: 'set_pan', track: 1, pan: -1.5, touch_end: false } }))).toBeNull();
  });
});

describe('RigConnection in REAPER mode', () => {
  it('switches cleanly between REAPER and MCU snapshots and holds optimistic volume/pan drags', () => {
    const adapter = new FakeSocketAdapter();
    const scheduled: (() => void)[] = [];
    const rig = new RigConnection(adapter, cb => scheduled.push(cb));
    const states: RigState[] = [];
    rig.subscribe(s => states.push(s));
    rig.connect('ws://test/ws');
    adapter.latest.handlers.open();

    const snap = sampleSnapshot();
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: snap }));
    expect(states.at(-1)?.reaperSnapshot).toEqual(snap);
    expect(states.at(-1)?.snapshot).toBeNull();
    expect(rig.mode).toBe('reaper');

    // Coalesce rapid volume moves and hold optimistic level against poll jitter.
    rig.send({ type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.4, touch_end: false } });
    rig.send({ type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.8, touch_end: false } });
    expect(adapter.latest.sent).toHaveLength(0);
    expect(states.at(-1)?.reaperSnapshot?.tracks.find(t => t.index === 3)?.volume_norm).toBe(0.8);

    // Incoming 20 Hz poll with stale value must not override held track 3.
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: snap }));
    expect(states.at(-1)?.reaperSnapshot?.tracks.find(t => t.index === 3)?.volume_norm).toBe(0.8);

    for (const cb of scheduled.splice(0)) cb();
    expect(adapter.latest.sent.map(parseCommand)).toEqual([
      { type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.8, touch_end: false } },
    ]);

    // Release sends touch_end: true immediately.
    rig.send({ type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.82, touch_end: true } });
    expect(adapter.latest.sent.map(parseCommand).at(-1)).toEqual(
      { type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.82, touch_end: true } },
    );

    // Switching back to MCU snapshot clears reaperSnapshot cleanly.
    adapter.latest.handlers.message(JSON.stringify(fixtures.events[0]));
    expect(states.at(-1)?.reaperSnapshot).toBeUndefined();
    expect(states.at(-1)?.snapshot).not.toBeNull();
    expect(rig.mode).toBe('demo');
    rig.disconnect();
  });
});

describe('ReaperDeck UI', () => {
  it('renders Master on the LEFT, all tracks 1..N left-to-right, folder indentation/collapse, pan reset, and FX trigger', () => {
    resetHooks();
    const snap = sampleSnapshot();
    snap.tracks[0] = { ...snap.tracks[0], spacer_before: true };
    snap.tracks[5] = { ...snap.tracks[5], spacer_before: true };
    const sent: RigCommand[] = [];
    const opened: number[] = [];
    const renderDeck = () => renderRoot(ReaperDeck, {
      snapshot: snap,
      disabled: false,
      locked: false,
      send: cmd => sent.push(cmd),
      openInspector: t => opened.push(t),
    });

    let tree = renderDeck();
    const deck = nodes(tree).find(n => n.props.class === 'reaper-deck');
    expect(deck).toBeDefined();
    const deckChildren = (deck!.props.children as AnyVNode[]).filter(Boolean);
    expect(String(deckChildren[0].props.class)).toContain('reaper-master');
    expect(deckChildren[1].props.class).toBe('reaper-rail');

    const trackStrips = () => nodes(tree).filter(n => n.type === 'section' && n.props['data-track'] !== undefined);
    expect(trackStrips().map(s => s.props['data-track'])).toEqual([1, 2, 3, 4, 5, 6]);
    expect(trackStrips().map(s => s.props['data-depth'])).toEqual([0, 1, 2, 2, 1, 0]);
    expect(nodes(tree).filter(n => n.props.class === 'reaper-spacer')).toHaveLength(2);
    expect(text(tree)).toContain('\u21b3 Drums Bus');
    expect(text(tree)).toContain('Lead Vocal Main');
    expect(text(tree)).toContain('-6.4 dB');
    expect(text(tree)).toContain('50%L');
    expect(text(tree)).toContain('32%R');

    // Tap pan readout badge on track 3 (Kick Drum In) to reset pan to Center (0.0).
    const panResetBtn = nodes(tree).find(
      n => n.type === 'button' && String(n.props['aria-label'] ?? '').includes('Kick Drum In Pan'),
    );
    expect(panResetBtn).toBeDefined();
    (panResetBtn!.props.onClick as () => void)();
    expect(sent).toContainEqual({ type: 'reaper', action: { type: 'set_pan', track: 3, pan: 0, touch_end: true } });

    // Tap FX and Sends buttons on track 2 and Master (0).
    const fxTrack2 = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open FX for Drums Bus',
    );
    const sendsTrack2 = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open Sends for Drums Bus',
    );
    const fxMaster = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open FX inspector for Master',
    );
    const sendsMaster = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open Hardware Outputs for Master',
    );
    expect(fxTrack2).toBeDefined();
    expect(sendsTrack2).toBeDefined();
    expect(fxMaster).toBeDefined();
    expect(sendsMaster).toBeDefined();
    (fxTrack2!.props.onClick as () => void)();
    (fxMaster!.props.onClick as () => void)();
    expect(opened).toEqual([2, 0]);

    // Collapse Drums Bus folder (track 2) -> hides Kick (3) and Snare (4) and toggles icon-only chevron.
    const collapseDrums = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Collapse folder Drums Bus',
    );
    expect(collapseDrums).toBeDefined();
    (collapseDrums!.props.onClick as () => void)();
    tree = renderDeck();
    expect(trackStrips().map(s => s.props['data-track'])).toEqual([1, 2, 5, 6]);
    const expandDrums = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Expand folder Drums Bus',
    );
    expect(expandDrums).toBeDefined();
    expect(String(expandDrums!.props.title)).toContain('+2');
  });

  it('renders Phone Landscape compact 1-line strips where tapping track name opens actions/FX', () => {
    resetHooks();
    const snap = sampleSnapshot();
    const opened: number[] = [];
    const tree = renderRoot(ReaperDeck, {
      snapshot: snap,
      disabled: false,
      locked: false,
      layout: 'phone-landscape',
      send: () => {},
      openInspector: t => opened.push(t),
    });
    expect(nodes(tree).filter(n => String(n.props.class ?? '').includes('reaper-strip-compact'))).toHaveLength(6);
    const kickHeader = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open actions and FX for Kick Drum In',
    );
    expect(kickHeader).toBeDefined();
    (kickHeader!.props.onClick as () => void)();
    expect(opened).toEqual([3]);
  });

  it('renders Phone Portrait horizontal faders with sticky bottom Master and tap-header inline tray', () => {
    resetHooks();
    const snap = sampleSnapshot();
    snap.tracks[5] = { ...snap.tracks[5], spacer_before: true };
    const opened: number[] = [];
    const renderPortrait = () => renderRoot(ReaperDeck, {
      snapshot: snap,
      disabled: false,
      locked: false,
      layout: 'phone-portrait',
      send: () => {},
      openInspector: t => opened.push(t),
    });

    let tree = renderPortrait();
    expect(nodes(tree).filter(n => n.props.class === 'reaper-hfader')).toHaveLength(7); // 6 tracks + Master
    expect(nodes(tree).filter(n => n.props.class === 'reaper-spacer-v')).toHaveLength(1);
    expect(nodes(tree).find(n => n.props.class === 'reaper-portrait-tray')).toBeUndefined();

    const headerBtn = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Toggle controls for Kick Drum In',
    );
    expect(headerBtn).toBeDefined();
    (headerBtn!.props.onClick as () => void)();
    tree = renderPortrait();
    expect(nodes(tree).find(n => n.props.class === 'reaper-portrait-tray')).toBeDefined();

    const fxBtn = nodes(tree).find(
      n => n.type === 'button' && n.props['aria-label'] === 'Open FX and Sends for Kick Drum In',
    );
    expect(fxBtn).toBeDefined();
    (fxBtn!.props.onClick as () => void)();
    expect(opened).toEqual([3]);
  });

  it('hides Markers controls in REAPER mode TopBar', () => {
    resetHooks();
    const snap = sampleSnapshot();
    const tree = renderRoot(TopBar, {
      state: { status: 'connected', snapshot: null, reaperSnapshot: snap, error: null },
      disabled: false,
      reconnect: () => {},
      send: () => {},
      midiLabel: 'REAPER',
      openSetup: () => {},
      markersOpen: false,
      toggleMarkers: () => {},
      detailMode: null,
      panelOpen: false,
      togglePanel: () => {},
      locked: false,
      toggleLock: () => {},
    });
    expect(text(tree)).not.toContain('Markers');
    expect(nodes(tree).find(n => n.props['aria-label'] === 'Previous Marker')).toBeUndefined();
    expect(nodes(tree).find(n => n.props['aria-label'] === 'Next Marker')).toBeUndefined();
  });
});

describe('TrackInspector UI', () => {
  it('shows the FX helper setup hint when fx_bridge_ready is false', () => {
    resetHooks();
    const fakeReq = vi.fn(async () => new Response(JSON.stringify({ error: 'REAPER FX helper unavailable' }), { status: 503 }));
    const tree = renderRoot(TrackInspector, {
      track: 2,
      name: 'Drums Bus',
      color: '#3498db',
      sendCount: 1,
      fxBridgeReady: false,
      tracks: [],
      locked: false,
      request: fakeReq,
      close: () => {},
    });
    expect(text(tree)).toContain('gigkrew setup --reaper-native');
  });

  it('lists plugins, filters parameters, and switches to Sends tab', async () => {
    resetHooks();
    const fxData: ReaperFxInfo[] = [
      { index: 0, name: 'ReaEQ (Cockos)', enabled: true, offline: false, param_count: 3 },
      { index: 1, name: 'ReaComp (Cockos)', enabled: false, offline: false, param_count: 2 },
    ];
    const paramsData: ReaperFxParam[] = [
      { index: 0, name: 'Low Shelf Freq', value: 0.25, display: '120 Hz' },
      { index: 1, name: 'Low Shelf Gain', value: 0.4, display: '-3.5 dB' },
      { index: 2, name: 'Wet Mix', value: 1.0, display: '100%' },
    ];
    const routing = {
      master_send: true,
      sends: [{ index: 0, dest_track: 5, dest_name: 'IEM Drummer', volume_norm: 0, db_tenths: null, pan: -0.25, mute: false, mode: 0 }],
      hw_outputs: [],
    };
    let finishFirstLevel!: (response: Response) => void;
    const firstLevel = new Promise<Response>(resolve => { finishFirstLevel = resolve; });
    const routePath = '/api/reaper/tracks/2/sends/0/0';

    const fakeReq = vi.fn(async (path: string, init?: RequestInit) => {
      if (path === '/api/reaper/tracks/2/fx') return new Response(JSON.stringify(fxData));
      if (path === '/api/reaper/tracks/2/fx/0/params') return new Response(JSON.stringify(paramsData));
      if (path === '/api/reaper/tracks/2/fx/0/bypass' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body)) as { enabled: boolean };
        return new Response(JSON.stringify({ enabled: body.enabled }));
      }
      if (path === '/api/reaper/tracks/2/routing') return new Response(JSON.stringify(routing));
      if (path === routePath) {
        const change = JSON.parse(String(init?.body));
        if (change.field === 'vol' && change.value === 0.1) return firstLevel;
        return new Response('{"ok":true}');
      }
      return new Response('not found', { status: 404 });
    });

    const renderInspector = (locked = false) => renderRoot(TrackInspector, {
      track: 2,
      name: 'Drums Bus',
      color: '#3498db',
      sendCount: 1,
      fxBridgeReady: true,
      fxBridgeVersion: 2,
      tracks: [],
      locked,
      request: fakeReq,
      close: () => {},
    });

    let tree = renderInspector();
    flushEffects();
    await vi.waitFor(() => {
      tree = renderInspector();
      expect(text(tree)).toContain('ReaEQ (Cockos)');
    });
    expect(text(tree)).toContain('ReaComp (Cockos)');

    // Toggle bypass on ReaEQ.
    const bypassBtn = nodes(tree).find(n => n.type === 'button' && n.props['aria-label'] === 'Bypass ReaEQ (Cockos)');
    expect(bypassBtn).toBeDefined();
    (bypassBtn!.props.onClick as () => void)();
    await vi.waitFor(() => expect(fakeReq).toHaveBeenCalledWith(
      '/api/reaper/tracks/2/fx/0/bypass',
      expect.objectContaining({ method: 'POST', body: JSON.stringify({ enabled: false }) }),
    ));

    // Select ReaEQ to load parameters.
    const eqBtn = nodes(tree).find(n => n.type === 'button' && text(n).includes('ReaEQ (Cockos)'));
    expect(eqBtn).toBeDefined();
    (eqBtn!.props.onClick as () => void)();
    await vi.waitFor(() => {
      tree = renderInspector();
      expect(text(tree)).toContain('120 Hz');
    });
    expect(text(tree)).toContain('-3.5 dB');

    // Filter parameters using the search box.
    const searchInput = nodes(tree).find(n => n.type === 'input' && n.props['aria-label'] === 'Filter parameters');
    expect(searchInput).toBeDefined();
    (searchInput!.props.onInput as (e: unknown) => void)({ currentTarget: { value: 'freq' } });
    tree = renderInspector();
    expect(text(tree)).toContain('Low Shelf Freq');
    expect(text(tree)).not.toContain('Wet Mix');
    expect(filterFxParams(paramsData, 'gain')).toHaveLength(1);

    // Switch to Sends tab and verify send destination & pan readout.
    const sendsTab = nodes(tree).find(n => n.type === 'button' && n.props.role === 'tab' && text(n).includes('Sends'));
    expect(sendsTab).toBeDefined();
    (sendsTab!.props.onClick as () => void)();
    renderInspector();
    flushEffects();
    await vi.waitFor(() => {
      tree = renderInspector();
      expect(text(tree)).toContain('IEM Drummer');
    });
    expect(text(tree)).toContain('25%L');
    expect(text(tree)).toContain('Master / Parent Send');
    expect(text(tree)).toContain('Hardware Outputs');
    const level = nodes(tree).find(n => n.props['aria-label'] === 'Level for IEM Drummer');
    expect(level?.props.value).toBe(0);
    expect(level?.props['aria-valuetext']).toBe('-inf dB');
    expect(nodes(tree).find(n => n.props['aria-label'] === 'Delete IEM Drummer, hold to confirm')).toBeDefined();
    tree = renderInspector(true);
    expect(nodes(tree).find(n => n.props['aria-label'] === 'Delete IEM Drummer, hold to confirm')).toBeUndefined();
    expect(nodes(tree).find(n => n.props['aria-label'] === 'Mute IEM Drummer, hold to confirm')).toBeDefined();

    // The final drag value must reach REAPER before a routing change refreshes the rows.
    tree = renderInspector();
    const levelInput = nodes(tree).find(n => n.props['aria-label'] === 'Level for IEM Drummer');
    const changeLevel = levelInput!.props.onInput as (event: unknown) => void;
    for (const valueAsNumber of [0.1, 0.2, 0.3]) changeLevel({ currentTarget: { valueAsNumber } });
    const mode = nodes(tree).find(n => n.props['aria-label'] === 'Send Mode for IEM Drummer');
    (mode!.props.onChange as (event: unknown) => void)({ currentTarget: { value: '3' } });
    const writes = () => fakeReq.mock.calls.filter(([path]) => path === routePath).map(([, init]) => JSON.parse(String(init?.body)));
    expect(writes()).toEqual([{ field: 'vol', value: 0.1 }]);
    finishFirstLevel(new Response('{"ok":true}'));
    await vi.waitFor(() => {
      expect(writes()).toEqual([{ field: 'vol', value: 0.1 }, { field: 'vol', value: 0.3 }, { field: 'mode', value: 3 }]);
      expect(fakeReq.mock.lastCall?.[0]).toBe('/api/reaper/tracks/2/routing');
    });
  });

  it('shows only Hardware Outputs on Master and adds the selected mono channel in Post-Fader mode', async () => {
    resetHooks();
    const path = '/api/reaper/tracks/0';
    const stereo = { dst_chan: 0, stereo: true, label: 'Main L / Main R' };
    const mono = { dst_chan: 1, stereo: false, label: 'Main R' };
    const request = vi.fn(async (url: string) => {
      if (url === `${path}/routing`) return Response.json({ master_send: false, sends: [], hw_outputs: [] });
      if (url === '/api/reaper/hw-outputs') return Response.json([stereo, mono]);
      return Response.json({ ok: true });
    });
    const renderInspector = (fxBridgeVersion = 2) => renderRoot(TrackInspector, {
      track: 0, name: 'Master', color: null, sendCount: 0, fxBridgeReady: true, fxBridgeVersion,
      tracks: [], locked: false, request, close: () => {},
    });
    let tree = renderInspector(1);
    const sendsTab = nodes(tree).find(n => n.props.role === 'tab' && text(n).includes('Sends'));
    (sendsTab!.props.onClick as () => void)();
    expect(text(renderInspector(1))).toContain('Routing requires REAPER FX Helper v2');
    renderInspector();
    flushEffects();
    await vi.waitFor(() => {
      tree = renderInspector();
      expect(text(tree)).toContain('Hardware Outputs');
    });
    expect(text(tree)).not.toContain('Master / Parent Send');
    expect(text(tree)).not.toContain('Track / Bus Sends');
    const add = nodes(tree).find(n => n.type === 'button' && n.props['aria-label'] === 'Add hardware output');
    (add!.props.onClick as () => void)();
    renderInspector();
    flushEffects();
    await vi.waitFor(() => {
      tree = renderInspector();
      expect(text(tree)).toContain(stereo.label);
    });
    const channelType = nodes(tree).find(n => n.type === 'select' && n.props.value === 'stereo');
    (channelType!.props.onChange as (event: unknown) => void)({ currentTarget: { value: 'mono' } });
    tree = renderInspector();
    expect(text(tree)).toContain(mono.label);
    expect(text(tree)).not.toContain(stereo.label);
    const output = nodes(tree).find(n => n.props['aria-label'] === 'Hardware output');
    (output!.props.onChange as (event: unknown) => void)({ currentTarget: { value: '1' } });
    const form = nodes(renderInspector()).find(n => n.type === 'form');
    (form!.props.onSubmit as (event: unknown) => void)({ preventDefault: () => {} });
    await vi.waitFor(() => {
      expect(request).toHaveBeenCalledWith(`${path}/hw-outputs`, expect.objectContaining({
        method: 'POST', body: JSON.stringify({ dst_chan: 1, stereo: false, mode: 0 }),
      }));
      expect(request.mock.calls.filter(([url]) => url === `${path}/routing`)).toHaveLength(2);
    });
  });

  it('binds fader drag handlers strictly to the cap box, not the range input line', () => {
    resetHooks();
    const tree = renderRoot(ReaperDeck, {
      snapshot: sampleSnapshot(),
      disabled: false,
      locked: false,
      layout: 'desktop',
      send: vi.fn(),
      openInspector: vi.fn(),
    });
    const inputs = nodes(tree).filter(n => n.type === 'input' && n.props.type === 'range');
    const caps = nodes(tree).filter(n => n.props.class === 'fader-cap');
    expect(inputs.length).toBeGreaterThan(0);
    expect(caps).toHaveLength(inputs.length);
    for (const input of inputs) {
      expect(input.props.onPointerDown).toBeUndefined();
      expect(input.props.onPointerMove).toBeUndefined();
    }
    for (const cap of caps) {
      expect(typeof cap.props.onPointerDown).toBe('function');
      expect(typeof cap.props.onPointerMove).toBe('function');
    }

    resetHooks();
    const portraitTree = renderRoot(ReaperDeck, {
      snapshot: sampleSnapshot(),
      disabled: false,
      locked: false,
      layout: 'phone-portrait',
      send: vi.fn(),
      openInspector: vi.fn(),
    });
    const hInputs = nodes(portraitTree).filter(n => n.type === 'input' && n.props.type === 'range');
    const hCaps = nodes(portraitTree).filter(n => n.props.class === 'reaper-hfader-cap');
    expect(hInputs.length).toBeGreaterThan(0);
    expect(hCaps).toHaveLength(hInputs.length);
    for (const input of hInputs) {
      expect(input.props.onPointerDown).toBeUndefined();
      expect(input.props.onPointerMove).toBeUndefined();
    }
    for (const cap of hCaps) {
      expect(typeof cap.props.onPointerDown).toBe('function');
      expect(typeof cap.props.onPointerMove).toBe('function');
    }
  });

  it('holds released REAPER fader value against stale poll snapshots until REAPER catches up', () => {
    const adapter = new FakeSocketAdapter();
    const states: RigState[] = [];
    const conn = new RigConnection(adapter, cb => cb());
    conn.subscribe(s => states.push(s));
    conn.connect('ws://127.0.0.1:8787/ws');
    adapter.latest.handlers.open();
    const base = sampleSnapshot();
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: base }));

    // Drag track 3 from 0.71 to 0.35 and release.
    conn.send({ type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.35, touch_end: false } });
    conn.send({ type: 'reaper', action: { type: 'set_volume', track: 3, volume_norm: 0.35, touch_end: true } });

    // Stale intermediate poll arrives (0.60) -> must stay pinned at 0.35!
    const stale = {
      ...base,
      tracks: base.tracks.map(t => (t.index === 3 ? { ...t, volume_norm: 0.6 } : t)),
    };
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: stale }));
    expect(states.at(-1)?.reaperSnapshot?.tracks.find(t => t.index === 3)?.volume_norm).toBe(0.35);

    // Matching poll arrives (0.35) -> settling entry clears cleanly.
    const caughtUp = {
      ...base,
      tracks: base.tracks.map(t => (t.index === 3 ? { ...t, volume_norm: 0.35 } : t)),
    };
    adapter.latest.handlers.message(JSON.stringify({ v: 'v1', type: 'reaper_snapshot', snapshot: caughtUp }));
    expect(states.at(-1)?.reaperSnapshot?.tracks.find(t => t.index === 3)?.volume_norm).toBe(0.35);
    conn.disconnect();
  });
});
