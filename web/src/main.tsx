import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { BrowserSocketAdapter, RigConnection } from './connection';
import type { RigState } from './connection';
import type { RigCommand } from './protocol';
import { DetailOverlay } from './ui/DetailOverlay';
import { MarkerDrawer } from './ui/MarkerDrawer';
import { MixerDeck } from './ui/MixerDeck';
import { TopBar } from './ui/TopBar';
import { SetupModal, getMidiStatus } from './ui/SetupModal';
import type { MidiStatus } from './ui/SetupModal';
import './style.css';

const pageUrl = new URL(location.href);
const token = pageUrl.searchParams.get('token');
if (token) {
  pageUrl.searchParams.delete('token');
  history.replaceState(history.state, '', pageUrl.href);
}
const rig = new RigConnection(new BrowserSocketAdapter(), undefined, { fetch, storage: sessionStorage, token });
const request = (path: string, init?: RequestInit) => rig.request(path, init);
const socketUrl = new URL('/ws', location.href);
socketUrl.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
const reconnect = () => rig.connect(socketUrl.href);
const send = (command: RigCommand) => rig.send(command);

function Surface() {
  const [state, setState] = useState<RigState>({ status: 'connecting', snapshot: null, error: null });
  const [midi, setMidi] = useState<MidiStatus | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [markersOpen, setMarkersOpen] = useState(false);
  const [panelOpen, setPanelOpen] = useState(false);
  const [locked, setLocked] = useState(false);
  const [pin, setPin] = useState('');
  const [loginError, setLoginError] = useState('');
  const { snapshot } = state;
  const detailMode = !snapshot ? null : snapshot.assign_mode.plugin !== 'off' ? 'plugin'
    : snapshot.assign_mode.send !== 'off' ? 'send' : null;
  useEffect(() => {
    if (!detailMode) setPanelOpen(false);
  }, [detailMode]);
  const markerLed = snapshot?.transport.marker_mode ?? 'off';
  const prevMarkerLed = useRef(markerLed);
  useEffect(() => {
    if (prevMarkerLed.current !== markerLed) {
      prevMarkerLed.current = markerLed;
      setMarkersOpen(markerLed !== 'off');
    }
  }, [markerLed]);
  useEffect(() => {
    if (state.status !== 'connected') return;
    const refresh = () => { void getMidiStatus(request).then(setMidi).catch(() => setMidi(null)); };
    refresh();
    const timer = window.setInterval(refresh, 5000);
    return () => window.clearInterval(timer);
  }, [state.status, state.snapshot?.mode]);
  useEffect(() => {
    const unsubscribe = rig.subscribe(setState);
    reconnect();
    return () => {
      unsubscribe();
      rig.disconnect();
    };
  }, []);
  const disabled = state.status !== 'connected' || snapshot === null;
  return (
    <div class="surface">
      <TopBar
        state={state}
        disabled={disabled}
        reconnect={reconnect}
        send={send}
        midiLabel={midi?.mode === 'demo' ? 'DEMO' : midi?.connected ? 'LIVE' : 'NO MIDI'}
        openSetup={() => setSetupOpen(true)}
        markersOpen={markersOpen}
        toggleMarkers={() => setMarkersOpen(open => !open)}
        detailMode={detailMode}
        panelOpen={panelOpen && !!detailMode}
        togglePanel={() => setPanelOpen(open => !open)}
        locked={locked}
        toggleLock={() => setLocked(value => !value)}
      />
      {markersOpen && <MarkerDrawer snapshot={snapshot} disabled={disabled || locked} send={send} />}
      {setupOpen && state.status !== 'auth_required' && (
        <SetupModal status={midi} update={setMidi} close={() => setSetupOpen(false)} request={request} locked={locked} />
      )}
      {state.status === 'auth_required' && <div class="setup-backdrop"><form class="setup-modal" onSubmit={event => {
        event.preventDefault();
        void rig.login(pin).then(ok => setLoginError(ok ? '' : 'Incorrect PIN')).catch(() => setLoginError('Could not reach the Bridge'));
      }}><h2>Access Gate</h2><p>Enter the four-digit PIN shown on the Bridge.</p>
        <label>PIN<input required inputMode="numeric" pattern="[0-9]{4}" maxLength={4} value={pin} onInput={event => setPin(event.currentTarget.value)} /></label>
        {loginError && <p role="alert">{loginError}</p>}<button type="submit">Connect</button></form></div>}
      {state.error && <div class="connection-error" role="alert">{state.error}</div>}
      {panelOpen && snapshot && detailMode
        ? <DetailOverlay key={detailMode} mode={detailMode} snapshot={snapshot} disabled={disabled || locked} send={send} />
        : <MixerDeck snapshot={snapshot} disabled={disabled} locked={locked} send={send} />}
    </div>
  );
}

render(<Surface />, document.getElementById('app')!);
