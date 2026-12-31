import { useState } from 'preact/hooks';
import { modifiers, STRIP_COUNT } from '../protocol';
import type { MixerSnapshot, ModifiedAction, Modifier, NavigationButton, RigCommand } from '../protocol';
import { FlipButton } from './TopBar';
import { Vpot } from './Vpot';

interface Props {
  mode: 'send' | 'plugin';
  snapshot: MixerSnapshot;
  disabled: boolean;
  send(command: RigCommand): void;
}

const modifierLabels: Record<Modifier, string> = { shift: 'SHIFT', option: 'OPT', control: 'CTRL', alt: 'ALT' };

export function DetailOverlay({ mode, snapshot, disabled, send }: Props) {
  const [armed, setArmed] = useState<Modifier | null>(null);
  const plugin = mode === 'plugin';
  const flipped = snapshot.flip !== 'off';

  function press(action: ModifiedAction) {
    send(armed ? { type: 'modified', modifier: armed, action } : action);
    if (armed) setArmed(null);
  }

  function navigate(kind: NavigationButton, label: string, arrow: string) {
    return (
      <button type="button" class="led nav-button" data-led={snapshot.navigation[kind]}
        aria-label={label} disabled={disabled} onClick={() => press({ type: 'button', button: { kind } })}>{arrow}</button>
    );
  }

  return (
    <main class="detail-panel" aria-labelledby="detail-title">
      <div class="detail-heading">
        <h2 id="detail-title">{plugin ? 'Plug-In Parameters' : 'Sends'}</h2>
        <div class="detail-controls">
          {plugin && (
            <>
              <div class="nav-group" role="group" aria-label="Plug-In device">
                <span>Device</span>
                {navigate('bank_left', 'Previous device', '\u25c0')}
                {navigate('bank_right', 'Next device', '\u25b6')}
              </div>
              <div class="nav-group" role="group" aria-label="Parameter page">
                <span>Page</span>
                {navigate('channel_left', 'Previous parameter page', '\u25c0')}
                {navigate('channel_right', 'Next parameter page', '\u25b6')}
              </div>
            </>
          )}
          <FlipButton led={snapshot.flip} disabled={disabled} label={plugin ? 'FLIP' : 'FLIP (Sends-on-Faders)'}
            onClick={() => press({ type: 'button', button: { kind: 'flip' } })} />
        </div>
      </div>
      <div class="detail-status" data-flipped={flipped} role="status">
        {flipped ? `FLIP ACTIVE: Return to the Mixer Deck to ride ${plugin ? 'Plug-In Parameters' : 'Send levels'} on the Strip Faders.`
          : plugin ? 'Drag a V-Pot to adjust; tap to reset.' : 'Choose a Send slot, then drag V-Pots to adjust levels.'}
      </div>
      {plugin ? (
        <div class="detail-keys" role="group" aria-label="Modifiers and Function Keys" aria-describedby="modifier-hint">
          {modifiers.map(modifier => (
            <button key={modifier} type="button" class="led" data-led={snapshot.modifiers[modifier]}
              data-armed={armed === modifier} aria-pressed={armed === modifier} disabled={disabled}
              onClick={() => setArmed(armed === modifier ? null : modifier)}>{modifierLabels[modifier]}</button>
          ))}
          {snapshot.function_keys.map((led, index) => (
            <button key={index} type="button" class="led" data-led={led} disabled={disabled}
              onClick={() => press({ type: 'button', button: { kind: 'function_key', index } })}>F{index + 1}</button>
          ))}
          <small id="modifier-hint" aria-live="polite">
            {armed ? `${modifierLabels[armed]} armed for the next panel press.` : 'Arm a modifier for the next panel press.'}
          </small>
        </div>
      ) : (
        <div class="detail-keys" role="group" aria-label="Send slots">
          {Array.from({ length: STRIP_COUNT }, (_, slot) => (
            <button key={slot} type="button" aria-label={`Send ${slot + 1}`} disabled={disabled}
              onClick={() => send({ type: 'send_select', slot })}>{slot + 1}</button>
          ))}
        </div>
      )}
      <div class="detail-grid">
        {snapshot.strips.map((strip, index) => {
          const name = strip.scribble_top.trim();
          const value = strip.scribble_bottom.trim();
          const label = `${name || (plugin ? 'Parameter' : 'Send')}, Strip ${index + 1}`;
          return (
            <section class="detail-cell" key={index} aria-label={label}>
              <div class="scribble" translate={false}><span>{name || '---'}</span><small>{value || '\u00a0'}</small></div>
              <Vpot strip={index} label={`${label} V-Pot${value ? `, ${value}` : ''}`} ring={strip.vpot}
                disabled={disabled || flipped} turnOnly={!plugin}
                send={command => command.type === 'vpot_press' ? press(command) : send(command)} />
              {!plugin && (
                <button type="button" class="send-toggle" aria-label={`Toggle Send On/Off, ${label}`} disabled={disabled}
                  onClick={() => send({ type: 'modified', modifier: 'option', action: { type: 'vpot_press', strip: index } })}>On/Off</button>
              )}
              <div class="strip-index">{String(index + 1).padStart(2, '0')}</div>
            </section>
          );
        })}
      </div>
    </main>
  );
}
