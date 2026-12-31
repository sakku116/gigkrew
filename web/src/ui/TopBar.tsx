import type { RigState } from '../connection';
import { guardRule } from '../guard';
import { assignModes } from '../protocol';
import type {
  AssignMode,
  LedState,
  NavigationButton,
  ReaperTransportCommand,
  RigCommand,
  TransportButton,
} from '../protocol';
import { HoldButton } from './HoldButton';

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
  markersOpen: boolean;
  toggleMarkers(): void;
  detailMode: 'send' | 'plugin' | null;
  panelOpen: boolean;
  togglePanel(): void;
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
  detailMode,
  panelOpen,
  togglePanel,
  locked,
  toggleLock,
}: Props) {
  const reaper = state.reaperSnapshot ?? null;
  const mode = reaper
    ? 'REAPER'
    : state.snapshot?.mode === 'demo' ? 'Demo Rig' : state.snapshot?.mode === 'live' ? 'Live Rig' : 'Bridge';
  const status = state.status === 'connected' && !state.snapshot && !reaper
    ? 'syncing'
    : reaper && !reaper.connected
      ? 'reconnecting'
      : state.status;
  const statusLabel = reaper && !reaper.connected
    ? 'REAPER Offline'
    : status === 'reconnecting' ? 'Reconnecting\u2026'
      : status === 'syncing' ? 'Syncing\u2026'
        : status === 'connecting' ? 'Connecting\u2026'
          : status === 'auth_required' ? 'Access Gate'
            : status.charAt(0).toUpperCase() + status.slice(1);
  const midiState = midiLabel === 'REAPER' ? 'reaper' : midiLabel === 'LIVE' ? 'live' : midiLabel === 'DEMO' ? 'demo' : 'none';
  const assignment = reaper
    ? (reaper.transport.beats_str.trim() || '1.1.00')
    : (state.snapshot?.assignment.trim() ? state.snapshot.assignment : '--');
  const timecode = reaper
    ? (reaper.transport.position_str.trim() || '0:00.000')
    : (state.snapshot?.timecode.trim() ? state.snapshot.timecode : '---.--.--.---');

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

  function reaperTransport(command: ReaperTransportCommand, label: string, symbol: string, led: LedState = 'off', extraClass = '') {
    const rule = guardRule(locked, 'transport');
    return (
      <HoldButton
        label={symbol}
        accessibleLabel={label}
        className={`led transport-button ${extraClass}`.trim()}
        led={led}
        pressed={led !== 'off'}
        disabled={disabled || rule === 'blocked'}
        hold={rule === 'hold'}
        action={() => send({ type: 'reaper', action: { type: 'transport', command } })}
      />
    );
  }

  return (
    <header>
      <div class="top-bar">
        <div class="brand" translate={false}><span aria-hidden="true">GK</span><h1>GigKrew</h1></div>
        <div class="transport-bar">
          <div class="transport-readout" aria-label={reaper ? 'Beats and Timecode' : 'Timecode and Assignment'} translate={false}>
            <span class="assignment-display" aria-label={reaper ? 'Beats' : 'Assignment'}>{assignment}</span>
            <span class="timecode-display" aria-label="Timecode">{timecode}</span>
          </div>
          {reaper ? (
            <div class="transport-buttons" aria-label="Transport" role="group">
              {reaperTransport('prev_marker', 'Previous Marker', '|\u25c0')}
              {reaperTransport('stop', 'Stop', '\u25a0', !reaper.transport.playing && !reaper.transport.paused && !reaper.transport.recording ? 'on' : 'off', 'stop')}
              {reaperTransport('play', 'Play', '\u25b6', reaper.transport.playing ? 'on' : reaper.transport.paused ? 'flash' : 'off', 'play')}
              {reaperTransport('record', 'Record', '\u25cf', reaper.transport.recording ? 'on' : 'off', 'record')}
              {reaperTransport('repeat', 'Repeat', 'RPT', reaper.transport.repeat ? 'on' : 'off', 'marker_mode')}
              {reaperTransport('next_marker', 'Next Marker', '\u25b6|')}
              <button
                type="button"
                class="led transport-button marker_mode"
                data-led={markersOpen ? 'on' : 'off'}
                aria-pressed={markersOpen}
                aria-label="Markers"
                disabled={disabled}
                onClick={toggleMarkers}
              >
                Markers{reaper.markers.length > 0 ? ` (${reaper.markers.length})` : ''}
              </button>
            </div>
          ) : (
            <div class="transport-buttons" aria-label="Transport" role="group">
              {transport('rewind', 'Rewind', '\u25c0\u25c0')}
              {transport('stop', 'Stop', '\u25a0')}
              {transport('play', 'Play', '\u25b6')}
              {transport('record', 'Record', '\u25cf')}
              {transport('fast_forward', 'Fast Forward', '\u25b6\u25b6')}
              {transport('marker_mode', 'Markers', 'Markers')}
            </div>
          )}
        </div>
        {!reaper && !(panelOpen && detailMode === 'plugin') && (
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
          <button type="button" aria-pressed={locked} aria-label={locked ? 'Unlock Guard Mode' : 'Lock Guard Mode'} class="guard-toggle" onClick={toggleLock}>
            {locked ? 'Guard Locked' : 'Lock'}
          </button>
          <button type="button" class="midi-trigger" data-midi={midiState} onClick={openSetup} aria-label={`Rig setup: ${midiLabel}`}>{midiLabel}</button>
          <div class="connection-badge" data-status={status} role="status">
            <span class="status-dot" aria-hidden="true" />
            <div><b>{mode}</b><small>{statusLabel}</small></div>
          </div>
          {state.status === 'disconnected' && <button type="button" onClick={reconnect}>Reconnect</button>}
        </div>
      </div>
      {!reaper && (
        <div class="mode-bar" role="group" aria-label="Assign Mode and Flip">
          {assignModes.map(assign => {
            const led = state.snapshot?.assign_mode[assign] ?? 'off';
            return (
              <button key={assign} type="button" class="led" data-led={led} aria-pressed={led !== 'off'}
                aria-label={assign === 'instrument' ? 'Instrument' : undefined} disabled={disabled || locked}
                onClick={() => send({ type: 'button', button: { kind: `assign_${assign}` } })}>{assignLabels[assign]}</button>
            );
          })}
          <FlipButton led={state.snapshot?.flip} disabled={disabled || locked}
            onClick={() => send({ type: 'button', button: { kind: 'flip' } })} />
          <button type="button" class="panel-toggle" disabled={disabled || !detailMode}
            aria-pressed={panelOpen} onClick={togglePanel}>{panelOpen ? 'MIXER' : 'PANEL'}</button>
        </div>
      )}
    </header>
  );
}
