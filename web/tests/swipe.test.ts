import { describe, expect, it } from 'vitest';
import type { VNode } from 'preact';
import { ChannelStrip, MasterStrip, MixerDeck } from '../src/ui/MixerDeck';

function nodes(node: unknown): VNode<{ class?: string; children?: unknown }>[] {
  if (Array.isArray(node)) return node.flatMap(nodes);
  if (!node || typeof node !== 'object' || !('props' in node)) return [];
  const vnode = node as VNode<{ class?: string; children?: unknown }>;
  return [vnode, ...nodes(vnode.props.children)];
}

describe('MixerDeck horizontal strip rail', () => {
  it('renders all eight channel strips in one scrollable rail alongside Master', () => {
    const tree = MixerDeck({ snapshot: null, disabled: false, locked: false, send: () => {} });
    const all = nodes(tree);
    const rail = all.find(node => node.props.class === 'strip-rail');
    expect(rail).toBeDefined();
    expect(nodes(rail).filter(node => node.type === ChannelStrip)).toHaveLength(8);
    expect(all.filter(node => node.type === MasterStrip)).toHaveLength(1);
    expect(all.find(node => node.props.class === 'strip-page')).toBeUndefined();
  });
});
