import { useEffect, useState } from 'preact/hooks';
import { MASTER_FADER, STRIP_COUNT, stripButtons } from '../protocol';
import type { FaderSnapshot, MixerSnapshot, RigCommand, StripSnapshot } from '../protocol';
import { Fader } from './Fader';
import { guardRule } from '../guard';
import { HoldButton } from './HoldButton';

interface Controls {
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
}

const labels = { rec: 'Rec', solo: 'Solo', mute: 'Mute', select: 'Select' };

export function ChannelStrip({ strip, index, disabled, locked, send }: Controls & { strip?: StripSnapshot; index: number }) {
  const name = strip?.scribble_top.trim() || `Strip ${index + 1}`;
  return (
    <section class="strip" aria-label={name} data-selected={strip?.select === 'on'}>
      <div class="scribble">
        <span>{strip?.scribble_top || '\u2014'}</span>
        <small>{strip?.scribble_bottom || '\u00a0'}</small>
      </div>
      <div class="strip-buttons">
        {stripButtons.map(kind => (
          <HoldButton key={kind} label={labels[kind]} accessibleLabel={`${labels[kind]}, ${name}`} className={`led strip-button ${kind}`}
            led={strip?.[kind] ?? 'off'} pressed={strip ? strip[kind] !== 'off' : false}
            disabled={disabled || guardRule(locked, kind === 'mute' ? 'mute' : 'strip_button') === 'blocked'}
            hold={guardRule(locked, kind === 'mute' ? 'mute' : 'strip_button') === 'hold'}
            action={() => send({ type: 'button', button: { kind, strip: index } })} />
        ))}
      </div>
      <Fader fader={index} label={`${name} Fader`} level={strip?.fader} disabled={disabled || guardRule(locked, 'strip_fader') === 'blocked'} send={send} />
      <div class="strip-index">{String(index + 1).padStart(2, '0')}</div>
    </section>
  );
}

export function MasterStrip({ level, disabled, locked, send }: Controls & { level?: FaderSnapshot }) {
  const [permitted, setPermitted] = useState(false);
  useEffect(() => { setPermitted(false); }, [locked, disabled]);
  return (
    <section class="strip master" aria-label="Master">
      <div class="scribble"><span>Master</span><small>OUTPUT</small></div>
      <div class="master-scale"><span>OUTPUT</span>MASTER BUS
        {locked && <HoldButton label={permitted ? 'Master unlocked' : 'Hold to unlock Master'} disabled={disabled}
          hold action={() => setPermitted(true)} />}
      </div>
      <Fader fader={MASTER_FADER} label="Master Fader" level={level} disabled={disabled || (locked && !permitted)} send={command => {
        send(command);
        if (locked && command.type === 'fader_touch' && !command.touched) setPermitted(false);
      }} />
      <div class="strip-index">MST</div>
    </section>
  );
}

export function MixerDeck({ snapshot, disabled, locked, send }: Controls & { snapshot: MixerSnapshot | null }) {
  const [half, setHalf] = useState(0);
  return (
    <main class="mixer" aria-label="Mixer Deck">
      <div class="deck-legend">
        <span><span class="legend-mark" aria-hidden="true" /> Mixer Deck</span>
        <div class="strip-page" aria-label="Visible strips">
          <button type="button" aria-pressed={half === 0} onClick={() => setHalf(0)}>01&ndash;04</button>
          <button type="button" aria-pressed={half === 1} onClick={() => setHalf(1)}>05&ndash;08</button>
        </div>
        <span class="legend-count">8 STRIPS <b>+</b> MASTER</span>
      </div>
      <div class="deck" data-half={half}>
        {[0, 1].map(group => (
          <div class="strip-group" data-group={group} key={group}>
            {Array.from({ length: STRIP_COUNT / 2 }, (_, i) => {
              const index = group * (STRIP_COUNT / 2) + i;
              return <ChannelStrip strip={snapshot?.strips[index]} index={index} disabled={disabled} locked={locked} send={send} key={index} />;
            })}
          </div>
        ))}
        <MasterStrip level={snapshot?.master} disabled={disabled} locked={locked} send={send} />
      </div>
    </main>
  );
}
