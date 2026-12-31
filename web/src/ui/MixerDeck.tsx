import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { MASTER_FADER, STRIP_COUNT, stripButtons } from '../protocol';
import type { FaderSnapshot, MeterSnapshot, MixerSnapshot, RigCommand, StripSnapshot } from '../protocol';
import { guardRule } from '../guard';
import { Fader } from './Fader';
import { HoldButton } from './HoldButton';
import { Vpot } from './Vpot';

interface Controls {
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
}

const labels = { rec: 'Rec', solo: 'Solo', mute: 'Mute', select: 'Select' };

function Meter({ meter, label }: { meter?: MeterSnapshot; label: string }) {
  const peak = meter?.peak ?? 0;
  return (
    <div class="meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={12}
      aria-valuenow={peak} aria-valuetext={`${peak} of 12${meter?.clip ? ', clipping' : ''}`}>
      <span class="meter-clip" data-lit={meter?.clip ?? false} aria-hidden="true" />
      {Array.from({ length: 12 }, (_, i) => (
        <span key={i} class="meter-segment" data-lit={peak >= 12 - i} aria-hidden="true" />
      ))}
    </div>
  );
}

export function ChannelStrip({ strip, index, disabled, locked, send, flipped }: Controls & { strip?: StripSnapshot; index: number; flipped: boolean }) {
  const name = strip?.scribble_top.trim() || `Strip ${index + 1}`;
  const held = useRef<number | 'keyboard' | null>(null);
  useEffect(() => {
    if (disabled) held.current = null;
  }, [disabled]);
  useEffect(() => () => {
    if (held.current !== null) send({ type: 'select_press', strip: index, pressed: false });
  }, [index, send]);

  function select(gesture: number | 'keyboard', pressed: boolean) {
    if (pressed ? held.current !== null : held.current !== gesture) return;
    held.current = pressed ? gesture : null;
    send({ type: 'select_press', strip: index, pressed });
  }
  const selectEvents: JSX.ButtonHTMLAttributes<HTMLButtonElement> = {
    title: 'Tap to select or enter; hold to go up',
    'aria-description': 'Hold to go up a folder. With a keyboard, hold Space.',
    onPointerDown: event => {
      if (event.button !== 0 || held.current !== null) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      select(event.pointerId, true);
    },
    onContextMenu: event => event.preventDefault(),
    onPointerUp: event => select(event.pointerId, false),
    onLostPointerCapture: event => select(event.pointerId, false),
    onKeyDown: event => {
      if (event.key !== ' ') return;
      event.preventDefault();
      if (!event.repeat) select('keyboard', true);
    },
    onKeyUp: event => {
      if (event.key !== ' ') return;
      event.preventDefault();
      select('keyboard', false);
    },
    onBlur: () => select('keyboard', false),
  };
  return (
    <section class="strip" aria-label={name} data-selected={strip?.select === 'on'}>
      <div class="scribble" translate={false}>
        <span>{strip?.scribble_top || '---'}</span>
        <small>{strip?.scribble_bottom || '\u00a0'}</small>
      </div>
      <div class="strip-controls">
        <div class="strip-buttons">
          {stripButtons.map(kind => (
            kind === 'select' ? (
              <button
                key={kind}
                type="button"
                class={`led strip-button ${kind}`}
                data-led={strip?.[kind] ?? 'off'}
                aria-label={`${labels[kind]}, ${name}`}
                aria-pressed={strip ? strip[kind] !== 'off' : false}
                disabled={disabled || guardRule(locked, 'strip_button') === 'blocked'}
                {...selectEvents}
                onClick={event => {
                  if (event.detail === 0) send({ type: 'button', button: { kind, strip: index } });
                }}
              >{labels[kind]}</button>
            ) : (
              <HoldButton
                key={kind}
                label={labels[kind]}
                accessibleLabel={`${labels[kind]}, ${name}`}
                className={`led strip-button ${kind}`}
                led={strip?.[kind] ?? 'off'}
                pressed={strip ? strip[kind] !== 'off' : false}
                disabled={disabled || guardRule(locked, kind === 'mute' ? 'mute' : 'strip_button') === 'blocked'}
                hold={guardRule(locked, kind === 'mute' ? 'mute' : 'strip_button') === 'hold'}
                action={() => send({ type: 'button', button: { kind, strip: index } })}
              />
            )
          ))}
        </div>
        <Vpot
          strip={index}
          label={`${name} V-Pot`}
          ring={strip?.vpot}
          disabled={disabled || flipped || guardRule(locked, 'strip_button') === 'blocked'}
          send={send}
        />
      </div>
      <div class="fader-bank">
        <Fader
          fader={index}
          label={`${name}, Strip ${index + 1} Fader`}
          level={strip?.fader}
          valueText={flipped ? strip?.scribble_bottom.trim() || '--' : undefined}
          disabled={disabled || guardRule(locked, 'strip_fader') === 'blocked'}
          send={send}
        />
        <Meter meter={strip?.meter} label={`${name} Meter`} />
      </div>
      <div class="strip-index">{String(index + 1).padStart(2, '0')}</div>
    </section>
  );
}

export function MasterStrip({ level, disabled, locked, send }: Controls & { level?: FaderSnapshot }) {
  const [permitted, setPermitted] = useState(false);
  useEffect(() => { setPermitted(false); }, [locked, disabled]);
  return (
    <section class="strip master" aria-label="Master">
      <div class="scribble" translate={false}><span>Master</span><small>OUTPUT</small></div>
      <div class="master-scale"><span>OUTPUT</span>MASTER BUS
        {locked && (
          <HoldButton
            className="master-unlock"
            label={permitted ? 'Open' : 'Hold Unlock'}
            accessibleLabel={permitted ? 'Master Fader unlocked' : 'Hold to unlock Master Fader'}
            pressed={permitted}
            disabled={disabled}
            hold
            action={() => setPermitted(true)}
          />
        )}
      </div>
      <Fader fader={MASTER_FADER} label="Master Fader" level={level} disabled={disabled || (locked && !permitted)} send={command => {
        send(command);
        if (locked && command.type === 'fader_touch' && !command.touched) setPermitted(false);
      }} />
      <div class="strip-index">MST</div>
    </section>
  );
}

export function swipeHalf(dx: number, dy: number): number | null {
  return Math.abs(dx) >= 40 && Math.abs(dx) > Math.abs(dy) * 1.5 ? (dx < 0 ? 1 : 0) : null;
}

export function MixerDeck({ snapshot, disabled, locked, send }: Controls & { snapshot: MixerSnapshot | null }) {
  const [half, setHalf] = useState(0);
  const swipe = useRef<{ x: number; y: number } | null>(null);
  const flipped = !!snapshot && snapshot.flip !== 'off';
  return (
    <main class="mixer" aria-label="Mixer Deck" onPointerDown={event => {
      if (event.pointerType !== 'touch' || (event.target as Element).closest('button, input, .vpot, .fader-control')) return;
      swipe.current = { x: event.clientX, y: event.clientY };
    }} onPointerUp={event => {
      if (!swipe.current) return;
      const dx = event.clientX - swipe.current.x;
      const dy = event.clientY - swipe.current.y;
      swipe.current = null;
      const next = swipeHalf(dx, dy);
      if (next !== null) setHalf(next);
    }} onPointerCancel={() => { swipe.current = null; }}>
      <div class="deck-legend">
        <span class="legend-title">
          <span class="legend-mark" aria-hidden="true" />
          Mixer Deck
          {locked && <span class="legend-guard">Guard Mode</span>}
        </span>
        <div class="strip-page" role="group" aria-label="Visible strips">
          <button type="button" aria-pressed={half === 0} onClick={() => setHalf(0)}>01-04</button>
          <button type="button" aria-pressed={half === 1} onClick={() => setHalf(1)}>05-08</button>
        </div>
        <span class="legend-count">8 STRIPS <b>+</b> MASTER</span>
      </div>
      {flipped && <div class="detail-status" data-flipped="true" role="status">
        FLIP ACTIVE: {snapshot.assign_mode.send !== 'off' ? 'Send levels' : snapshot.assign_mode.plugin !== 'off' ? 'Plug-In parameters' : 'V-Pot targets'} on Strip Faders. Master unchanged.
      </div>}
      <div class="deck" data-half={half} data-flipped={flipped} data-locked={locked}>
        {[0, 1].map(group => (
          <div class="strip-group" data-group={group} key={group}>
            {Array.from({ length: STRIP_COUNT / 2 }, (_, i) => {
              const index = group * (STRIP_COUNT / 2) + i;
              return <ChannelStrip strip={snapshot?.strips[index]} index={index} disabled={disabled} locked={locked} send={send} flipped={flipped} key={index} />;
            })}
          </div>
        ))}
        <MasterStrip level={snapshot?.master} disabled={disabled} locked={locked} send={send} />
      </div>
    </main>
  );
}
