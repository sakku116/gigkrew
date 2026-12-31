import type { RigState } from '../connection';
import { guardRule } from '../guard';
import type { NavigationButton, RigCommand, TransportButton } from '../protocol';
import { HoldButton } from './HoldButton';

interface Props {
  state: RigState;
  disabled: boolean;
  reconnect(): void;
  send(command: RigCommand): void;
  midiLabel: string;
  openSetup(): void;
  markersOpen: boolean;
  toggleMarkers(): void;
  locked: boolean;
  toggleLock(): void;
}

export function TopBar({
  state,
  disabled,
  reconnect,
  send,
  midiLabel,
  openSetup,
  markersOpen,
  toggleMarkers,
  locked,
  toggleLock,
}: Props) {
  const mode = state.snapshot?.mode === 'demo' ? 'Demo Rig' : state.snapshot?.mode === 'live' ? 'Live Rig' : 'Bridge';
  const status = state.status === 'connected' && !state.snapshot ? 'Syncing' : state.status;
  const assignment = state.snapshot?.assignment.trim() ? state.snapshot.assignment : '--';
  const timecode = state.snapshot?.timecode.trim() ? state.snapshot.timecode : '---.--.--.---';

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

  function transport(kind: TransportButton, label: string, symbol: string) {
    const rule = guardRule(locked, kind === 'marker_mode' ? 'navigation' : 'transport');
    return (
      <HoldButton
        label={symbol}
        accessibleLabel={label}
        className={`led transport-button ${kind}`}
        led={state.snapshot?.transport[kind] ?? 'off'}
        pressed={kind === 'marker_mode' ? markersOpen : undefined}
        disabled={disabled || rule === 'blocked'}
        hold={rule === 'hold'}
        action={() => {
          send({ type: 'button', button: { kind } });
          if (kind === 'marker_mode') toggleMarkers();
        }}
      />
    );
  }

  return (
    <header class="top-bar">
      <div class="brand"><span aria-hidden="true">GK</span><h1>GigKrew</h1></div>
      <div class="transport-bar">
        <div class="transport-readout" aria-label="Timecode and Assignment">
          <span class="assignment-display" aria-label="Assignment">{assignment}</span>
          <span class="timecode-display" aria-label="Timecode">{timecode}</span>
        </div>
        <div class="transport-buttons" aria-label="Transport" role="group">
          {transport('rewind', 'Rewind', '\u25c0\u25c0')}
          {transport('stop', 'Stop', '\u25a0')}
          {transport('play', 'Play', '\u25b6')}
          {transport('record', 'Record', '\u25cf')}
          {transport('fast_forward', 'Fast Forward', '\u25b6\u25b6')}
          {transport('marker_mode', 'Markers', 'Markers')}
        </div>
      </div>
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
