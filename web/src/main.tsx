import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { BrowserSocketAdapter, RigConnection } from './connection';
import type { RigState } from './connection';
import type { RigCommand } from './protocol';
import { MixerDeck } from './ui/MixerDeck';
import { TopBar } from './ui/TopBar';
import './style.css';

const rig = new RigConnection(new BrowserSocketAdapter());
const socketUrl = new URL('/ws', location.href);
socketUrl.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
const reconnect = () => rig.connect(socketUrl.href);
const send = (command: RigCommand) => rig.send(command);

function Surface() {
  const [state, setState] = useState<RigState>({ status: 'connecting', snapshot: null, error: null });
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
      <TopBar state={state} disabled={disabled} reconnect={reconnect} send={send} />
      {state.error && <div class="connection-error" role="alert">{state.error}</div>}
      <MixerDeck snapshot={state.snapshot} disabled={disabled} send={send} />
    </div>
  );
}

render(<Surface />, document.getElementById('app')!);
