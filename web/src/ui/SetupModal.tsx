import { useEffect, useRef, useState } from 'preact/hooks';

export interface MidiStatus {
  mode: 'live' | 'demo';
  connected: boolean;
  input: string | null;
  output: string | null;
  ports: { inputs: string[]; outputs: string[] };
}

export const feedbackLoop = (input: string, output: string) => input !== '' && input === output;

type Request = (path: string, init?: RequestInit) => Promise<Response>;

export async function getMidiStatus(request: Request = fetch): Promise<MidiStatus> {
  const response = await request('/api/midi/status');
  if (!response.ok) throw new Error('Could not load MIDI status');
  return response.json();
}

interface Props { status: MidiStatus | null; update(status: MidiStatus): void; close(): void; request: Request; locked: boolean }

export function SetupModal({ status, update, close, request, locked }: Props) {
  const [input, setInput] = useState(status?.input ?? '');
  const [output, setOutput] = useState(status?.output ?? '');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const dialog = useRef<HTMLElement>(null);
  async function refresh() {
    try { update(await getMidiStatus(request)); setError(''); } catch (e) { setError(String(e)); }
  }
  useEffect(() => {
    void refresh();
    const previous = document.activeElement as HTMLElement | null;
    dialog.current?.querySelector<HTMLButtonElement>('button')?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); close(); }
      if (event.key !== 'Tab' || !dialog.current) return;
      const elements = Array.from(dialog.current.querySelectorAll<HTMLElement>('button:not(:disabled), select:not(:disabled)'));
      if (!elements.length) return;
      const index = elements.indexOf(document.activeElement as HTMLElement);
      if (event.shiftKey && index <= 0) { event.preventDefault(); elements[elements.length - 1].focus(); }
      else if (!event.shiftKey && (index === elements.length - 1 || index === -1)) { event.preventDefault(); elements[0].focus(); }
    };
    document.addEventListener('keydown', onKey);
    return () => { document.removeEventListener('keydown', onKey); previous?.focus(); };
  }, []);
  async function action(path: string, body?: object) {
    setBusy(true);
    try {
      const response = await request(`/api/midi/${path}`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
      if (!response.ok) throw new Error(await response.text());
      update(await response.json());
      setError('');
    } catch (e) { setError(String(e)); } finally { setBusy(false); }
  }
  const loop = feedbackLoop(input, output);
  return <div class="setup-backdrop" onClick={close}>
    <section ref={dialog} class="setup-modal" role="dialog" aria-modal="true" aria-labelledby="setup-title" onClick={e => e.stopPropagation()}>
      <div class="setup-heading"><h2 id="setup-title">MIDI Setup</h2><button type="button" onClick={close} aria-label="Close MIDI setup">Close</button></div>
      <p>Create a Loopback Pair: <b>DAW-to-GigKrew</b> for input and <b>GigKrew-to-DAW</b> for output.</p>
      <label>MIDI Input<select value={input} onChange={e => setInput(e.currentTarget.value)}><option value="">Select input</option>{status?.ports.inputs.map(name => <option value={name}>{name}</option>)}</select></label>
      <label>MIDI Output<select value={output} onChange={e => setOutput(e.currentTarget.value)}><option value="">Select output</option>{status?.ports.outputs.map(name => <option value={name}>{name}</option>)}</select></label>
      {locked && <p>Unlock Guard Mode to change the Rig setup.</p>}
      {loop && <p role="alert">Input and output must be different to prevent a MIDI feedback loop.</p>}
      {error && <p role="alert">{error}</p>}
      <div class="setup-actions">
        <button type="button" disabled={busy} onClick={refresh}>Refresh</button>
        <button type="button" disabled={busy || locked || !input || !output || loop} onClick={() => action('connect', { input, output })}>Connect</button>
        <button type="button" disabled={busy || locked} onClick={() => action('disconnect')}>Disconnect</button>
        <button type="button" disabled={busy || locked} onClick={() => action('demo')}>Switch to Demo Rig</button>
      </div>
      <p>In REAPER DrivenByMoss, set Main display = 7 characters and VU meters = Mackie. Choose the matching Loopback Pair ports.</p>
    </section>
  </div>;
}
