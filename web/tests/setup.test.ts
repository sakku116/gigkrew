import { describe, expect, it, vi } from 'vitest';
import type { VNode } from 'preact';

const hooks = vi.hoisted(() => ({ states: [] as unknown[], index: 0 }));
vi.mock('preact/hooks', () => ({
  useEffect: () => {},
  useRef: () => ({ current: null }),
  useState: (initial: unknown) => {
    const index = hooks.index++;
    if (!(index in hooks.states)) hooks.states[index] = initial;
    return [hooks.states[index], (value: unknown) => { hooks.states[index] = value; }];
  },
}));
import { feedbackLoop, SetupModal, type MidiStatus } from '../src/ui/SetupModal';

function nodes(node: unknown): VNode<{ children?: unknown; value?: string; onChange?: (event: unknown) => void }>[] {
  if (Array.isArray(node)) return node.flatMap(nodes);
  if (!node || typeof node !== 'object' || !('props' in node)) return [];
  const vnode = node as VNode<{ children?: unknown; value?: string; onChange?: (event: unknown) => void }>;
  return [vnode, ...nodes(vnode.props.children)];
}

function text(node: unknown): string {
  if (Array.isArray(node)) return node.map(text).join('');
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (node && typeof node === 'object' && 'props' in node) return text((node as VNode<{ children?: unknown }>).props.children);
  return '';
}

describe('MIDI setup', () => {
  it('rejects only matching non-empty port names', () => {
    expect(feedbackLoop('', '')).toBe(false);
    expect(feedbackLoop('DAW-to-GigKrew', 'DAW-to-GigKrew')).toBe(true);
    expect(feedbackLoop('DAW-to-GigKrew', 'GigKrew-to-DAW')).toBe(false);
  });

  it('shows host diagnostics and switches DAW guides', () => {
    hooks.states = [];
    const status: MidiStatus = { mode: 'live', connected: false, input: null, output: null, ports: { inputs: [], outputs: [] }, diagnostics: { os: 'windows', loopback_ready: false, reaper_detected: true, drivenbymoss_installed: false } };
    const render = () => { hooks.index = 0; return SetupModal({ status, update: () => {}, close: () => {}, request: fetch, locked: false }); };
    let tree = render();
    expect(text(tree)).toContain('No MIDI');
    expect(text(tree)).toContain('Virtual MIDI Loopback Pair not detected');
    expect(text(tree)).toContain('gigkrew setup --reaper');
    expect(text(tree)).toContain('Display track names in 1st display = On');
    const selects = nodes(tree).filter(node => node.type === 'select');
    expect(selects.map(node => (node.props as { id?: string }).id)).toEqual(['midi-input', 'midi-output', 'daw-guide']);
    const guide = selects.find(node => node.props.value === 'REAPER');
    expect(guide).toBeDefined();
    (guide!.props.onChange as (event: unknown) => void)({ currentTarget: { value: 'Ableton' } });
    tree = render();
    expect(text(tree)).toContain('Mackie Control surface in MIDI settings');
    expect(text(tree)).not.toContain('Display track names in 1st display = On');
  });

  it('shows Demo Rig and Live Rig mode labels in SetupModal', () => {
    hooks.states = [];
    const demoStatus: MidiStatus = { mode: 'demo', connected: true, input: null, output: null, ports: { inputs: [], outputs: [] } };
    hooks.index = 0;
    expect(text(SetupModal({ status: demoStatus, update: () => {}, close: () => {}, request: fetch, locked: false }))).toContain('Demo Rig');
    hooks.states = [];
    const liveStatus: MidiStatus = { mode: 'live', connected: true, input: 'DAW-to-GigKrew', output: 'GigKrew-to-DAW', ports: { inputs: ['DAW-to-GigKrew'], outputs: ['GigKrew-to-DAW'] } };
    hooks.index = 0;
    expect(text(SetupModal({ status: liveStatus, update: () => {}, close: () => {}, request: fetch, locked: false }))).toContain('Live Rig');
  });
});
