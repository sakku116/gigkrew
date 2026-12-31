import { useEffect, useRef, useState } from 'preact/hooks';

export interface MidiStatus {
  mode: 'live' | 'demo' | 'reaper';
  connected: boolean;
  input: string | null;
  output: string | null;
  ports: { inputs: string[]; outputs: string[] };
  reaper_url?: string | null;
  diagnostics?: {
    os: string;
    loopback_ready: boolean;
    reaper_detected: boolean;
    drivenbymoss_installed: boolean;
    reaper_fx_helper_installed?: boolean;
  };
}

export const feedbackLoop = (input: string, output: string) => input !== '' && input === output;

const dawGuides = {
  REAPER: 'Requires REAPER 7.55+ for DrivenByMoss 26+. In Audio -> MIDI Inputs/Outputs, enable GigKrew-to-DAW input (unchecked from All MIDI Inputs) and DAW-to-GigKrew output (with Do not send reset messages). In DrivenByMoss Mackie MCU Configuration, set Display track names in 1st display = On, Main display = Mackie - 7 characters, and VU meters = On (Mackie).',
  Ableton: 'Add a Mackie Control surface in MIDI settings. Choose the Loopback Pair ports opposite to GigKrew.',
  Cubase: 'Add a Mackie Control device in Studio Setup. Choose the Loopback Pair ports opposite to GigKrew.',
  'Studio One': 'Add a Mackie Control device under External Devices. Choose the Loopback Pair ports opposite to GigKrew.',
  Logic: 'Add a Mackie Control surface in Control Surfaces Setup. Choose the Loopback Pair ports opposite to GigKrew.',
};

type Request = (path: string, init?: RequestInit) => Promise<Response>;

export async function getMidiStatus(request: Request = fetch): Promise<MidiStatus> {
  const response = await request('/api/midi/status');
  if (!response.ok) throw new Error('Could not load MIDI status');
  return response.json();
}

interface Props { status: MidiStatus | null; update(status: MidiStatus): void; close(): void; request: Request; locked: boolean }

export function SetupModal({ status, update, close, request, locked }: Props) {
  const [reaperUrl, setReaperUrl] = useState(status?.reaper_url || 'http://127.0.0.1:8080');
  const [input, setInput] = useState(status?.input ?? '');
  const [output, setOutput] = useState(status?.output ?? '');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [daw, setDaw] = useState<keyof typeof dawGuides>('REAPER');
  const dialog = useRef<HTMLElement>(null);
  async function refresh() {
    try {
      const next = await getMidiStatus(request);
      update(next);
      if (next.reaper_url) setReaperUrl(next.reaper_url);
      setError('');
    } catch (e) { setError(String(e)); }
  }
  useEffect(() => {
    void refresh();
    const previous = document.activeElement as HTMLElement | null;
    dialog.current?.querySelector<HTMLButtonElement>('button')?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); close(); }
      if (event.key !== 'Tab' || !dialog.current) return;
      const elements = Array.from(dialog.current.querySelectorAll<HTMLElement>('button:not(:disabled), select:not(:disabled), input:not(:disabled)'));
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
  async function reaperAction(path: 'connect' | 'disconnect') {
    setBusy(true);
    try {
      const response = await request(`/api/reaper/${path}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: path === 'connect' ? JSON.stringify({ url: reaperUrl.trim() }) : undefined,
      });
      if (!response.ok) throw new Error(await response.text());
      await refresh();
    } catch (e) { setError(String(e)); } finally { setBusy(false); }
  }
  const loop = feedbackLoop(input, output);
  const isReaper = status?.mode === 'reaper';
  const modePill = isReaper
    ? (status?.connected ? 'REAPER Native' : 'REAPER Offline')
    : status?.mode === 'demo' ? 'Demo Rig' : status?.connected ? 'Live Rig' : 'No MIDI';
  const modeState = isReaper
    ? (status?.connected ? 'reaper' : 'none')
    : status?.mode === 'demo' ? 'demo' : status?.connected ? 'live' : 'none';
  const fxHelperReady = status?.diagnostics?.reaper_fx_helper_installed;
  return (
    <div class="setup-backdrop" onClick={close}>
      <section ref={dialog} class="setup-modal" role="dialog" aria-modal="true" aria-labelledby="setup-title" onClick={e => e.stopPropagation()}>
        <div class="setup-heading">
          <div class="setup-heading-title">
            <h2 id="setup-title">Rig Setup</h2>
            <span class="setup-mode-pill" data-midi={modeState}>{modePill}</span>
          </div>
          <button type="button" class="setup-close" onClick={close} aria-label="Close rig setup">Close</button>
        </div>

        {locked && <p class="setup-warning">Unlock Guard Mode to change the Rig setup.</p>}
        {error && <p class="setup-alert" role="alert">{error}</p>}

        <div class="setup-card setup-card-primary">
          <div class="setup-card-head">
            <h3>REAPER Native <span class="setup-rec-badge">Recommended</span></h3>
            {fxHelperReady !== undefined && (
              <span class="setup-fx-pill" data-ready={fxHelperReady}>
                {fxHelperReady ? 'FX Helper Ready' : 'FX Helper Missing'}
              </span>
            )}
          </div>
          <p class="setup-copy">
            Direct all-tracks console with sticky Master, folder collapse, native track colors, and per-track FX &amp; Sends. No virtual MIDI loopback needed.
          </p>
          <label htmlFor="reaper-url">
            REAPER Web Interface URL
            <input
              id="reaper-url"
              name="reaper_url"
              type="url"
              autoComplete="off"
              spellcheck={false}
              placeholder="http://127.0.0.1:8080"
              value={reaperUrl}
              onInput={e => setReaperUrl(e.currentTarget.value)}
            />
          </label>
          <div class="setup-actions">
            <button
              type="button"
              class="setup-primary"
              disabled={busy || locked || !reaperUrl.trim()}
              onClick={() => void reaperAction('connect')}
            >
              {busy ? 'Working\u2026' : 'Connect REAPER'}
            </button>
            {isReaper && (
              <button type="button" disabled={busy || locked} onClick={() => void reaperAction('disconnect')}>
                Disconnect REAPER
              </button>
            )}
          </div>
          {fxHelperReady === false && (
            <p class="setup-warning">
              FX helper script not detected on host. Run <code>gigkrew setup --reaper-native</code> and restart REAPER once for track FX control.
            </p>
          )}
          <ol class="setup-steps">
            <li>Run <code>gigkrew setup --reaper-native</code> on the DAW laptop (installs the FX helper script).</li>
            <li>In REAPER: <b>Preferences -&gt; Control/OSC/web -&gt; Add -&gt; Web browser interface</b> (port 8080), then restart REAPER once.</li>
          </ol>
        </div>

        <div class="setup-section">
          <h3>MIDI / MCU (Other DAWs &amp; Demo Rig)</h3>
          {status?.diagnostics && !status.diagnostics.loopback_ready && (
            <p class="setup-warning">Virtual MIDI Loopback Pair not detected on host. Run <code>gigkrew setup</code> on the DAW laptop, or use Demo Rig.</p>
          )}
          {status?.diagnostics?.reaper_detected && !status.diagnostics.drivenbymoss_installed && (
            <p class="setup-warning">REAPER detected without DrivenByMoss. Run <code>gigkrew setup --reaper</code> on the DAW laptop for full plugin and MCU support.</p>
          )}
          <p class="setup-copy">Create a Loopback Pair: <b>DAW-to-GigKrew</b> for input and <b>GigKrew-to-DAW</b> for output.</p>
          <label htmlFor="midi-input">
            MIDI Input
            <select id="midi-input" name="midi_input" autoComplete="off" value={input} onChange={e => setInput(e.currentTarget.value)}>
              <option value="">Select input</option>
              {status?.ports.inputs.map(name => <option key={name} value={name}>{name}</option>)}
            </select>
          </label>
          <label htmlFor="midi-output">
            MIDI Output
            <select id="midi-output" name="midi_output" autoComplete="off" value={output} onChange={e => setOutput(e.currentTarget.value)}>
              <option value="">Select output</option>
              {status?.ports.outputs.map(name => <option key={name} value={name}>{name}</option>)}
            </select>
          </label>
          {loop && <p class="setup-alert" role="alert">Input and output must be different to prevent a MIDI feedback loop.</p>}
          <div class="setup-actions">
            <button type="button" class="setup-primary" disabled={busy || locked || !input || !output || loop} onClick={() => action('connect', { input, output })}>
              {busy ? 'Working\u2026' : 'Connect MIDI'}
            </button>
            <button type="button" disabled={busy} onClick={refresh}>Refresh</button>
            <button type="button" disabled={busy || locked} onClick={() => action('disconnect')}>Disconnect</button>
            <button type="button" disabled={busy || locked} onClick={() => action('demo')}>Switch to Demo Rig</button>
          </div>
          <div class="setup-guide">
            <label htmlFor="daw-guide">
              DAW Setup Guide
              <select id="daw-guide" name="daw_guide" autoComplete="off" value={daw} onChange={e => setDaw(e.currentTarget.value as keyof typeof dawGuides)}>
                {Object.keys(dawGuides).map(name => <option key={name} value={name}>{name}</option>)}
              </select>
            </label>
            <p class="setup-guide-copy">{dawGuides[daw]}</p>
          </div>
        </div>
      </section>
    </div>
  );
}
