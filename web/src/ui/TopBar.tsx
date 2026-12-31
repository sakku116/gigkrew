import type { RigState } from '../connection';
import type { NavigationButton, RigCommand } from '../protocol';

interface Props {
  state: RigState;
  disabled: boolean;
  reconnect(): void;
  send(command: RigCommand): void;
  midiLabel: string;
  openSetup(): void;
  locked: boolean;
  toggleLock(): void;
}

export function TopBar({ state, disabled, reconnect, send, midiLabel, openSetup, locked, toggleLock }: Props) {
  const mode = state.snapshot?.mode === 'demo' ? 'Demo Rig' : state.snapshot?.mode === 'live' ? 'Live Rig' : 'Bridge';
  const status = state.status === 'connected' && !state.snapshot ? 'Syncing' : state.status;
  function navigation(kind: NavigationButton, label: string, arrow: string) {
    return (
      <button
        type="button"
        aria-label={label}
        class="led nav-button"
        data-led={state.snapshot?.navigation[kind] ?? 'off'}
        disabled={disabled || locked}
        onClick={() => send({ type: 'button', button: { kind } })}
      >{arrow}</button>
    );
  }
  return (
    <header class="top-bar">
      <div class="brand"><span aria-hidden="true">GK</span><h1>GigKrew</h1></div>
      <div class="navigation" aria-label="Mixer navigation" role="group">
        <div class="nav-group">
          <span>Bank</span>
          {navigation('bank_left', 'Bank Left', '\u25c0')}
          {navigation('bank_right', 'Bank Right', '\u25b6')}
        </div>
        <div class="nav-group">
          <span>Channel</span>
          {navigation('channel_left', 'Channel Left', '\u25c0')}
          {navigation('channel_right', 'Channel Right', '\u25b6')}
        </div>
      </div>
      <div class="connection">
        <button type="button" aria-pressed={locked} class="guard-toggle" onClick={toggleLock}>{locked ? 'Guard locked' : 'Lock'}</button>
        <button type="button" onClick={openSetup} aria-label={`MIDI setup: ${midiLabel}`}>{midiLabel}</button>
        <div class="connection-badge" data-status={status} role="status">
          <span class="status-dot" aria-hidden="true" />
          <div><b>{mode}</b><small>{status === 'reconnecting' ? 'Reconnecting...' : status === 'auth_required' ? 'Access Gate' : status.charAt(0).toUpperCase() + status.slice(1)}</small></div>
        </div>
        {state.status === 'disconnected' && <button type="button" onClick={reconnect}>Reconnect</button>}
      </div>
    </header>
  );
}
