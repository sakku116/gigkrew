// @vitest-environment jsdom
import { h, render } from 'preact';
import { describe, expect, it } from 'vitest';
import { MixerDeck } from '../src/ui/MixerDeck';

describe('MixerDeck horizontal strip rail', () => {
  it('renders all eight channel strips in one scrollable rail alongside Master', () => {
    const host = document.createElement('div');
    render(h(MixerDeck, { snapshot: null, disabled: false, locked: false, send: () => {} }), host);
    const rail = host.querySelector('.strip-rail');
    expect(rail).not.toBeNull();
    expect(rail?.querySelectorAll('.strip').length).toBe(8);
    expect(host.querySelector('.strip.master')).not.toBeNull();
    expect(host.querySelector('.strip-page')).toBeNull();
  });
});
