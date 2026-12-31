import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { BrowserSocketAdapter, RigConnection } from './connection';
import type { RigState } from './connection';
import type { RigCommand } from './protocol';
import { DetailOverlay } from './ui/DetailOverlay';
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
  const [panelOpen, setPanelOpen] = useState(false);
  const { snapshot } = state;
  const detailMode = !snapshot ? null : snapshot.assign_mode.plugin !== 'off' ? 'plugin'
    : snapshot.assign_mode.send !== 'off' ? 'send' : null;
  useEffect(() => {
    if (!detailMode) setPanelOpen(false);
  }, [detailMode]);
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
  const disabled = state.status !== 'connected' || snapshot === null;
  return (
    <div class="surface">
      <TopBar state={state} disabled={disabled} reconnect={reconnect} send={send}
        midiLabel={midi?.mode === 'demo' ? 'DEMO' : midi?.connected ? 'LIVE' : 'NO MIDI'} openSetup={() => setSetupOpen(true)}
        detailMode={detailMode} panelOpen={panelOpen && !!detailMode} togglePanel={() => setPanelOpen(open => !open)} />
      {setupOpen && <SetupModal status={midi} update={setMidi} close={() => setSetupOpen(false)} />}
      {state.error && <div class="connection-error" role="alert">{state.error}</div>}
      {panelOpen && snapshot && detailMode
        ? <DetailOverlay key={detailMode} mode={detailMode} snapshot={snapshot} disabled={disabled} send={send} />
        : <MixerDeck snapshot={snapshot} disabled={disabled} send={send} />}
    </div>
  );
}

render(<Surface />, document.getElementById('app')!);
