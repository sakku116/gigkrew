import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { ReaperFxParam } from '../protocol';
import type { RequestFn } from './TrackInspector';

export function classifyStockFx(name: string): 'reaeq' | 'reacomp' | 'reaverbate' | null {
  const lower = name.toLowerCase();
  return (['reaeq', 'reacomp', 'reaverbate'] as const).find(fx => lower.includes(fx)) ?? null;
}

const names = {
  reacomp: {
    Threshold: ['threshold', 'thresh'], Ratio: ['ratio'], Attack: ['attack'], Release: ['release'],
    Knee: ['knee', 'knee size'], Wet: ['wet', 'wet mix'], Dry: ['dry', 'dry mix'],
    'Auto Make-up': ['auto makeup', 'auto make-up'],
  },
  reaverbate: {
    'Room Size': ['room size', 'roomsize'], Damp: ['damp', 'damping'],
    'Stereo Width': ['stereo width', 'stereo'], 'Initial Delay': ['initial delay', 'predelay', 'pre-delay'],
    Lowpass: ['lowpass', 'low pass'], Highpass: ['highpass', 'high pass'],
    Wet: ['wet', 'wet mix'], Dry: ['dry', 'dry mix'],
  },
};

export function mapStockParams(kind: keyof typeof names, params: readonly ReaperFxParam[]): [string, ReaperFxParam][] {
  return Object.entries(names[kind]).flatMap(([label, aliases]) => {
    const param = params.find(p => aliases.includes(p.name.trim().toLowerCase()));
    return param ? [[label, param] as [string, ReaperFxParam]] : [];
  });
}

export function StockFxContainer({ name, params, locked, onParamChange, request, track, fx, children }: {
  name: string; params: ReaperFxParam[]; locked: boolean; onParamChange(index: number, value: number): void;
  request: RequestFn; track: number; fx: number; children: ComponentChildren;
}) {
  const [raw, setRaw] = useState(false);
  const [openStatus, setOpenStatus] = useState('');
  const kind = classifyStockFx(name);
  const custom = (kind === 'reacomp' || kind === 'reaverbate') && mapStockParams(kind, params).length > 0 ? kind : null;
  async function openOnPc() {
    setOpenStatus('');
    try {
      const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/open`, { method: 'POST' });
      if (!response.ok) throw new Error();
      setOpenStatus('Opened on PC');
    } catch {
      setOpenStatus('Could not open on PC. Check the REAPER FX helper is up to date.');
    }
  }
  return <>
    <div class="stock-fx-actions">
      <button type="button" onClick={() => void openOnPc()}>Open on PC</button>
      {custom && <button type="button" aria-pressed={raw} onClick={() => setRaw(!raw)}>{raw ? 'Custom UI' : 'Raw Params'}</button>}
    </div>
    {openStatus && <p class="stock-fx-status" role="status">{openStatus}</p>}
    {custom && !raw ? <StockFxPanel kind={custom} params={params} locked={locked} onParamChange={onParamChange} request={request} track={track} fx={fx} /> : children}
  </>;
}

export function StockFxPanel({ kind, params, locked, onParamChange, request, track, fx }: {
  kind: 'reacomp' | 'reaverbate'; params: ReaperFxParam[]; locked: boolean;
  onParamChange(index: number, value: number): void; request: RequestFn; track: number; fx: number;
}) {
  const [gr, setGr] = useState<number | null>(null);
  useEffect(() => {
    if (kind !== 'reacomp') return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/gr`);
        const data = response.ok ? await response.json() as { gr_db?: unknown } : null;
        if (active) setGr(typeof data?.gr_db === 'number' && Number.isFinite(data.gr_db) ? data.gr_db : null);
      } catch {
        if (active) setGr(null);
      }
      if (active) timer = setTimeout(poll, 200);
    };
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [kind, request, track, fx]);
  return <div class="inspector-param-list">
    {kind === 'reacomp' && gr !== null && <div class="stock-fx-gr" role="meter" aria-label="Gain reduction" aria-valuemin={0} aria-valuemax={60} aria-valuenow={Math.min(60, Math.abs(gr))}>
      <div class="inspector-param-head"><span>GR</span><span>{gr.toFixed(1)} dB</span></div>
      <div class="stock-fx-gr-track"><div style={{ width: `${Math.min(100, Math.abs(gr) / 60 * 100)}%` }} /></div>
    </div>}
    {mapStockParams(kind, params).map(([label, param]) => <div class="inspector-param-row" key={param.index}>
      <div class="inspector-param-head"><label htmlFor={`stock-param-${fx}-${param.index}`}>{label}</label><span class="inspector-param-val">{param.display}</span></div>
      <input id={`stock-param-${fx}-${param.index}`} type="range" class="inspector-slider" min={0} max={1} step={0.001}
        value={param.value} disabled={locked} aria-valuetext={param.display}
        onInput={event => onParamChange(param.index, event.currentTarget.valueAsNumber)} />
    </div>)}
  </div>;
}
