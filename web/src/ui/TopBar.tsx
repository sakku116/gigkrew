import type { RigState } from '../connection';
import { assignModes } from '../protocol';
import type { AssignMode, LedState, NavigationButton, RigCommand } from '../protocol';

const assignLabels: Record<AssignMode, string> = {
  pan: 'PAN', send: 'SEND', plugin: 'PLUG-IN', track: 'TRACK', eq: 'EQ', instrument: 'INSTR',
};

export function FlipButton({ led = 'off', disabled, onClick, label = 'FLIP' }: {
  led?: LedState; disabled: boolean; onClick(): void; label?: string;
}) {
  return (
    <button type="button" class="led flip-button" data-led={led} aria-pressed={led !== 'off'}
      disabled={disabled} onClick={onClick}>{label}</button>
  );
}

interface Props {
  state: RigState;
  disabled: boolean;
  reconnect(): void;
  send(command: RigCommand): void;
  midiLabel: string;
  openSetup(): void;
  detailMode: 'send' | 'plugin' | null;
  panelOpen: boolean;
  togglePanel(): void;
}

export function TopBar({ state, disabled, reconnect, send, midiLabel, openSetup, detailMode, panelOpen, togglePanel }: Props) {
  const mode = state.snapshot?.mode === 'demo' ? 'Demo Rig' : state.snapshot?.mode === 'live' ? 'Live Rig' : 'Bridge';
  const status = state.status === 'connected' && !state.snapshot ? 'Syncing' : state.status;
  function navigation(kind: NavigationButton, label: string, arrow: string) {
    return (
      <button
        type="button"
        aria-label={label}
        class="led nav-button"
        data-led={state.snapshot?.navigation[kind] ?? 'off'}
        disabled={disabled}
        onClick={() => send({ type: 'button', button: { kind } })}
      >{arrow}</button>
    );
  }
  return (
    <header>
      <div class="top-bar">
        <div class="brand"><span aria-hidden="true">GK</span><h1>GigKrew</h1></div>
        {!(panelOpen && detailMode === 'plugin') && (
          <div class="navigation" aria-label="Mixer navigation" role="group">
            <div class="nav-group">
              <span>{detailMode === 'plugin' ? 'Device' : 'Bank'}</span>
              {navigation('bank_left', detailMode === 'plugin' ? 'Previous device' : 'Bank Left', '\u25c0')}
              {navigation('bank_right', detailMode === 'plugin' ? 'Next device' : 'Bank Right', '\u25b6')}
            </div>
            <div class="nav-group">
              <span>{detailMode === 'plugin' ? 'Page' : 'Channel'}</span>
              {navigation('channel_left', detailMode === 'plugin' ? 'Previous parameter page' : 'Channel Left', '\u25c0')}
              {navigation('channel_right', detailMode === 'plugin' ? 'Next parameter page' : 'Channel Right', '\u25b6')}
            </div>
          </div>
        )}
        <div class="connection">
          <button type="button" onClick={openSetup} aria-label={`MIDI setup: ${midiLabel}`}>{midiLabel}</button>
          <div class="connection-badge" data-status={status} role="status">
            <span class="status-dot" aria-hidden="true" />
            <div><b>{mode}</b><small>{status}</small></div>
          </div>
          {state.status === 'disconnected' && <button type="button" onClick={reconnect}>Reconnect</button>}
        </div>
      </div>
      <div class="mode-bar" role="group" aria-label="Assign Mode and Flip">
        {assignModes.map(mode => {
          const led = state.snapshot?.assign_mode[mode] ?? 'off';
          return (
            <button key={mode} type="button" class="led" data-led={led} aria-pressed={led !== 'off'}
              aria-label={mode === 'instrument' ? 'Instrument' : undefined} disabled={disabled}
              onClick={() => send({ type: 'button', button: { kind: `assign_${mode}` } })}>{assignLabels[mode]}</button>
          );
        })}
        <FlipButton led={state.snapshot?.flip} disabled={disabled}
          onClick={() => send({ type: 'button', button: { kind: 'flip' } })} />
        <button type="button" class="panel-toggle" disabled={disabled || !detailMode}
          aria-pressed={panelOpen} onClick={togglePanel}>{panelOpen ? 'MIXER' : 'PANEL'}</button>
      </div>
    </header>
  );
}
