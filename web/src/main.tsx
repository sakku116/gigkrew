import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { BrowserSocketAdapter, RigConnection } from './connection';
import type { RigState } from './connection';
import type { RigCommand } from './protocol';
import { MarkerDrawer } from './ui/MarkerDrawer';
import { MixerDeck } from './ui/MixerDeck';
import { TopBar } from './ui/TopBar';
import { SetupModal, getMidiStatus } from './ui/SetupModal';
import type { MidiStatus } from './ui/SetupModal';
import './style.css';

const rig = new RigConnection(new BrowserSocketAdapter());
const socketUrl = new URL('/ws', location.href);
socketUrl.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
const reconnect = () => rig.connect(socketUrl.href);
const send = (command: RigCommand) => rig.send(command);

function Surface() {
  const [state, setState] = useState<RigState>({ status: 'connecting', snapshot: null, error: null });
  const [midi, setMidi] = useState<MidiStatus | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [markersOpen, setMarkersOpen] = useState(false);
  const markerLed = state.snapshot?.transport.marker_mode ?? 'off';
  const prevMarkerLed = useRef(markerLed);
  useEffect(() => {
    if (prevMarkerLed.current !== markerLed) {
      prevMarkerLed.current = markerLed;
      setMarkersOpen(markerLed !== 'off');
    }
  }, [markerLed]);
  useEffect(() => {
    const refresh = () => { void getMidiStatus().then(setMidi).catch(() => setMidi(null)); };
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
  const disabled = state.status !== 'connected' || state.snapshot === null;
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
      />
      {markersOpen && <MarkerDrawer snapshot={state.snapshot} disabled={disabled} send={send} />}
      {setupOpen && <SetupModal status={midi} update={setMidi} close={() => setSetupOpen(false)} />}
      {state.error && <div class="connection-error" role="alert">{state.error}</div>}
      <MixerDeck snapshot={state.snapshot} disabled={disabled} send={send} />
    </div>
  );
}

render(<Surface />, document.getElementById('app')!);
