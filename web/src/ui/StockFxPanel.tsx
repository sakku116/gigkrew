import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { ReaperFxParam } from '../protocol';
import type { RequestFn } from './TrackInspector';

export function classifyStockFx(name: string): 'reaeq' | 'reacomp' | 'reaverbate' | null {
  const lower = name.toLowerCase();
  return (['reaeq', 'reacomp', 'reaverbate'] as const).find(fx => lower.includes(fx)) ?? null;
}

export type EqBand = {
  label: string; freq: ReaperFxParam; gain?: ReaperFxParam; bw?: ReaperFxParam;
  enabled?: ReaperFxParam; bypass?: ReaperFxParam; type?: ReaperFxParam;
};

type EqField = 'freq' | 'gain' | 'bw' | 'enabled' | 'bypass' | 'type';

export function parseReaEqBands(params: readonly ReaperFxParam[]): EqBand[] {
  const groups = new Map<string, Partial<EqBand>>();
  for (const param of params) {
    const match = /^(freq(?:uency)?|gain|bw|bandwidth|enabled?|bypass|type)\s*[-:]\s*(band|low\s+shelf|high\s+shelf|high\s+pass|low\s+pass|band\s+pass|all\s+pass|notch|alt(?:\s+2)?)(?:\s*(\d+))?$/i.exec(param.name.trim());
    if (!match) continue;
    const base = match[2].replace(/\s+/g, ' ').replace(/\b\w/g, c => c.toUpperCase());
    const label = match[3] ? `${base} ${match[3]}` : base;
    const key = label.toLowerCase();
    const field = match[1].toLowerCase();
    const property: EqField = field.startsWith('freq') ? 'freq' : field === 'bandwidth' ? 'bw' : field === 'enable' ? 'enabled' : field as EqField;
    const group = groups.get(key) ?? { label };
    group[property] = param;
    groups.set(key, group);
  }
  return [...groups.values()].filter((band): band is EqBand => !!band.freq && (!!band.gain || /pass|notch/i.test(band.label ?? '')));
}

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

export function parseFrequency(display: string): number | null {
  const match = /^\s*([\d.]+)\s*(k?hz)?\s*$/i.exec(display);
  if (!match) return null;
  const value = Number(match[1]) * (match[2]?.toLowerCase() === 'khz' ? 1000 : 1);
  return Number.isFinite(value) && value > 0 ? value : null;
}

export function parseDb(display: string): number | null {
  if (/^\s*-inf(?:inity)?(?:\s*dB)?\s*$/i.test(display)) return -Infinity;
  const match = /^\s*([+-]?(?:\d+\.?\d*|\.\d+))(?:\s*dB)?\s*$/i.exec(display);
  if (!match) return null;
  const value = Number(match[1]);
  return Number.isFinite(value) ? value : null;
}

export const EQ_MIN_HZ = 30;
export const EQ_MAX_HZ = 24000;
const EQ_LOG_SPAN = Math.log(EQ_MAX_HZ / EQ_MIN_HZ);

export const freqToX = (hz: number) => clamp(Math.log(clamp(hz, EQ_MIN_HZ, EQ_MAX_HZ) / EQ_MIN_HZ) / EQ_LOG_SPAN, 0, 1);
export const xToFreq = (x: number) => EQ_MIN_HZ * Math.pow(EQ_MAX_HZ / EQ_MIN_HZ, clamp(x, 0, 1));
export const dbToY = (db: number) => (18 - clamp(db, -18, 18)) / 36;
export const yToDb = (y: number) => 18 - 36 * clamp(y, 0, 1);

function bandFrequency(band: EqBand): number {
  return parseFrequency(band.freq.display) ?? 20 * Math.pow(1200, clamp(band.freq.value, 0, 1));
}
function bandGain(band: EqBand): number {
  if (!band.gain) return 0;
  return parseDb(band.gain.display) ?? (band.gain.value - 0.5) * 36;
}
function bandEnabled(band: EqBand): boolean {
  return (!band.enabled || band.enabled.value >= 0.5) && (!band.bypass || band.bypass.value < 0.5);
}

// shortcut: response is illustrative, use actual filter coefficients when available from REAPER.
export function eqResponse(bands: readonly EqBand[], hz: number): number {
  return bands.reduce((total, band) => {
    if (!bandEnabled(band)) return total;
    const octaves = Math.log2(Math.max(1, hz) / bandFrequency(band));
    const gain = clamp(bandGain(band), -18, 18);
    const width = clamp(parseFloat(band.bw?.display ?? '') || 1, 0.1, 8);
    const type = (band.type?.display || band.label).toLowerCase();
    if (type.includes('all pass')) return total;
    if (type.includes('high pass')) return total + Math.min(0, 12 * octaves);
    if (type.includes('low pass')) return total - Math.max(0, 12 * octaves);
    if (type.includes('low shelf')) return total + gain / (1 + Math.pow(2, octaves * 2 / width));
    if (type.includes('high shelf')) return total + gain / (1 + Math.pow(2, -octaves * 2 / width));
    if (type.includes('band pass')) return total - 12 * Math.max(0, Math.abs(octaves) - width / 2);
    if (type.includes('notch')) return total - 18 * Math.exp(-0.5 * Math.pow(octaves / (width / 2), 2));
    return total + gain * Math.exp(-0.5 * Math.pow(octaves / (width / 2), 2));
  }, 0);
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

export function stockFxLayout(name: string, params: readonly ReaperFxParam[]): ReturnType<typeof classifyStockFx> {
  const kind = classifyStockFx(name);
  return kind === 'reaeq' ? (parseReaEqBands(params).length ? kind : null)
    : kind && mapStockParams(kind, params).length > 0 ? kind : null;
}

export function StockFxContainer({ name, params, locked, onParamChange, request, track, fx, children }: {
  name: string; params: ReaperFxParam[]; locked: boolean; onParamChange(index: number, value: number): void;
  request: RequestFn; track: number; fx: number; children: ComponentChildren;
}) {
  const [raw, setRaw] = useState(false);
  const [openStatus, setOpenStatus] = useState('');
  const custom = stockFxLayout(name, params);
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
    {custom && !raw ? custom === 'reaeq'
      ? <ReaEqPanel params={params} locked={locked} onParamChange={onParamChange} request={request} track={track} fx={fx} />
      : <StockFxPanel kind={custom} params={params} locked={locked} onParamChange={onParamChange} request={request} track={track} fx={fx} /> : children}
  </>;
}

const REAEQ_TYPES: readonly { code: number; label: string; short: string }[] = [
  { code: 0, label: 'Low Shelf', short: 'LS' },
  { code: 1, label: 'High Shelf', short: 'HS' },
  { code: 8, label: 'Band', short: 'B' },
  { code: 3, label: 'Low Pass', short: 'LP' },
  { code: 4, label: 'High Pass', short: 'HP' },
  { code: 6, label: 'Notch', short: 'N' },
  { code: 7, label: 'Band Pass', short: 'BP' },
  { code: 5, label: 'All Pass', short: 'AP' },
  { code: 9, label: 'Band (alt)', short: 'A' },
  { code: 2, label: 'Band (alt 2)', short: 'A2' },
  { code: 10, label: 'Parallel BP', short: 'PBP' },
];

export function formatShortBandType(label: string, typeCode?: number | null): string {
  if (typeof typeCode === 'number') {
    const found = REAEQ_TYPES.find(t => t.code === typeCode);
    if (found) return found.short;
  }
  const lower = label.toLowerCase();
  if (lower.includes('low shelf')) return 'LS';
  if (lower.includes('high shelf')) return 'HS';
  if (lower.includes('high pass')) return 'HP';
  if (lower.includes('low pass')) return 'LP';
  if (lower.includes('band pass')) return 'BP';
  if (lower.includes('all pass')) return 'AP';
  if (lower.includes('notch')) return 'N';
  if (lower.includes('alt 2')) return 'A2';
  if (lower.includes('alt')) return 'A';
  return 'B';
}

export function formatShortFreq(freqDisplay: string, hzFallback: number): string {
  const hz = parseFrequency(freqDisplay) ?? hzFallback;
  return hz >= 1000 ? `${(hz / 1000).toFixed(1)}k` : `${Math.round(hz)}`;
}

const EQ_GRID_HZ = [
  40, 50, 60, 70, 80, 90,
  100, 200, 300, 400, 500, 600, 700, 800, 900,
  1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000,
  10000, 20000,
] as const;

const EQ_LABEL_HZ: Record<number, string> = {
  50: '50',
  100: '100',
  200: '200',
  300: '300',
  500: '500',
  1000: '1.0k',
  2000: '2.0k',
  3000: '3.0k',
  5000: '5.0k',
  10000: '10.0k',
  20000: '20.0k',
};

function ReaEqPanel({ params, locked, onParamChange, request, track, fx }: {
  params: ReaperFxParam[]; locked: boolean; onParamChange(index: number, value: number): void; request: RequestFn; track: number; fx: number;
}) {
  const bands = parseReaEqBands(params);
  const [selected, setSelected] = useState(0);
  const [bandStates, setBandStates] = useState<boolean[] | null>(null);
  const [bandTypes, setBandTypes] = useState<(number | null)[] | null>(null);
  const [preview, setPreview] = useState<{ index: number; hz: number; db: number } | null>(null);
  const drag = useRef<{ pointer: number; index: number; x: number; y: number; width: number; height: number; freq: number; gain: number; hz: number; db: number } | null>(null);
  useEffect(() => {
    let active = true;
    const poll = async () => {
      try {
        const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/eq-bands`);
        const data = response.ok ? await response.json() as { enabled?: unknown; types?: unknown } : null;
        if (active && Array.isArray(data?.enabled)) {
          setBandStates(data.enabled.map(Boolean));
        }
        if (active && Array.isArray(data?.types)) {
          setBandTypes(data.types.map(v => (typeof v === 'number' && Number.isFinite(v) ? v : null)));
        }
      } catch {
        // Keep previous band states when helper is unavailable.
      }
    };
    void poll();
    const timer = setInterval(poll, 1500);
    return () => { active = false; clearInterval(timer); };
  }, [request, track, fx]);
  const isBandOn = (item: EqBand, index: number) =>
    bandStates && index < bandStates.length ? bandStates[index] : bandEnabled(item);
  const bandTypeCode = (index: number) =>
    bandTypes && index < bandTypes.length ? bandTypes[index] : null;
  const bandTypeLabel = (item: EqBand, index: number) => {
    const code = bandTypeCode(index);
    return code === null ? item.label : (REAEQ_TYPES.find(t => t.code === code)?.label ?? item.label);
  };
  const active = Math.min(selected, bands.length - 1);
  const displayed = bands.map((band, index) => {
    const on = isBandOn(band, index);
    return {
      ...band,
      enabled: { index: -1, name: 'enabled', value: on ? 1 : 0, display: on ? '1' : '0' },
      type: { index: -1, name: 'type', value: 0, display: bandTypeLabel(band, index) },
      ...(preview?.index === index ? {
        freq: { ...band.freq, display: `${preview.hz} Hz` },
        gain: band.gain && { ...band.gain, display: `${preview.db} dB` },
      } : {}),
    };
  });
  const graphW = 400;
  const graphH = 220;
  const zeroY = dbToY(0) * graphH;
  const points = Array.from({ length: 161 }, (_, i) => {
    const x = i / 160;
    return [x * graphW, dbToY(eqResponse(displayed, xToFreq(x))) * graphH] as const;
  });
  const path = points.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
  const fillPath = `${path} L${graphW},${zeroY.toFixed(1)} L0,${zeroY.toFixed(1)} Z`;
  const band = bands[active];
  const controls = [['Freq', band.freq], ['Gain', band.gain], ['BW', band.bw]] as const;
  return <div class="stock-eq">
    <svg class="stock-eq-graph" viewBox="-28 -14 446 254" role="img" aria-label="Approximate equalizer response, use sliders for precise control">
      {EQ_GRID_HZ.map(hz => {
        const major = hz === 100 || hz === 1000 || hz === 10000;
        const x = freqToX(hz) * graphW;
        const label = EQ_LABEL_HZ[hz];
        return <g key={hz}>
          <line class={major ? 'stock-eq-grid-major' : 'stock-eq-grid-minor'} x1={x} x2={x} y1={0} y2={graphH} />
          {label && <text x={x} y={graphH + 14} text-anchor="middle">{label}</text>}
        </g>;
      })}
      {[-12, -6, 0, 6, 12].map(db => {
        const y = dbToY(db) * graphH;
        return <g key={db}>
          <line class={db === 0 ? 'stock-eq-grid-zero' : 'stock-eq-grid-minor'} x1={0} x2={graphW} y1={y} y2={y} />
          <text x={-5} y={y + 3} text-anchor="end">{db > 0 ? `+${db}` : db}</text>
        </g>;
      })}
      <path class="stock-eq-fill" d={fillPath} />
      <path class="stock-eq-curve" d={path} />
      {displayed.map((item, index) => {
        const cx = freqToX(bandFrequency(item)) * graphW;
        const cy = dbToY(bandGain(item)) * graphH;
        const isSelected = index === active;
        const on = isBandOn(item, index);
        return <g key={item.label} class="stock-eq-node-group" data-selected={isSelected} data-enabled={on}
          onPointerDown={event => {
            if (locked) return;
            const rect = event.currentTarget.ownerSVGElement?.getBoundingClientRect();
            if (!rect || !rect.width || !rect.height) return;
            event.preventDefault();
            event.currentTarget.setPointerCapture(event.pointerId);
            setSelected(index);
            drag.current = { pointer: event.pointerId, index, x: event.clientX, y: event.clientY, width: rect.width * graphW / 446, height: rect.height * graphH / 254,
              freq: item.freq.value, gain: item.gain?.value ?? 0, hz: bandFrequency(item), db: clamp(bandGain(item), -18, 18) };
          }}
          onPointerMove={event => {
            const start = drag.current;
            if (!start || start.pointer !== event.pointerId || locked) return;
            const dx = (event.clientX - start.x) / start.width;
            const dy = (event.clientY - start.y) / start.height;
            const current = bands[start.index];
            if (!current) return;
            onParamChange(current.freq.index, clamp(start.freq + dx * Math.log(EQ_MAX_HZ / EQ_MIN_HZ) / Math.log(1200), 0, 1));
            if (current.gain) onParamChange(current.gain.index, clamp(start.gain - dy, 0, 1));
            setPreview({ index: start.index, hz: xToFreq(freqToX(start.hz) + dx), db: clamp(start.db - dy * 36, -18, 18) });
          }}
          onPointerUp={event => { if (drag.current?.pointer === event.pointerId) { drag.current = null; setPreview(null); } }}
          onPointerCancel={event => { if (drag.current?.pointer === event.pointerId) { drag.current = null; setPreview(null); } }}>
          <circle class="stock-eq-node" data-selected={isSelected} data-enabled={on} cx={cx} cy={cy} r={11} />
          <text class="stock-eq-node-label" data-selected={isSelected} x={cx} y={cy + 3.5} text-anchor="middle">{index + 1}</text>
        </g>;
      })}
    </svg>
    <div class="stock-eq-bands" aria-label="EQ bands">{bands.map((item, index) => {
      const on = isBandOn(item, index);
      const shortType = formatShortBandType(item.label, bandTypeCode(index));
      const shortFreq = formatShortFreq(item.freq.display, bandFrequency(item));
      return <button type="button" key={item.label} aria-pressed={index === active} data-enabled={on}
        title={`${index + 1}. ${bandTypeLabel(item, index)} ${item.freq.display} (${on ? 'On' : 'Off'})`}
        onClick={() => setSelected(index)}>
        <span class="stock-eq-chip-num">{index + 1}</span>
        <span class="stock-eq-chip-type">{shortType}</span>
        <span class="stock-eq-chip-freq">{shortFreq}</span>
      </button>;
    })}</div>
    <div class="stock-eq-band-bar">
      <button type="button" class="stock-eq-enable" disabled={locked} aria-pressed={isBandOn(band, active)}
        aria-label={`Toggle Band ${active + 1}`}
        title={isBandOn(band, active) ? `Disable Band ${active + 1}` : `Enable Band ${active + 1}`}
        onClick={() => {
          const next = !isBandOn(band, active);
          setBandStates(prev => {
            const copy = prev ? [...prev] : bands.map((item, i) => isBandOn(item, i));
            copy[active] = next;
            return copy;
          });
          if (band.enabled && band.enabled.index >= 0) onParamChange(band.enabled.index, next ? 1 : 0);
          if (band.bypass) onParamChange(band.bypass.index, next ? 0 : 1);
          void request(`/api/reaper/tracks/${track}/fx/${fx}/eq-bands/${active}`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ enabled: next }),
          }).catch(() => {});
        }}>{isBandOn(band, active) ? 'ON' : 'OFF'}</button>
      <select class="routing-select stock-eq-type-select" aria-label={`Band ${active + 1} filter type`} disabled={locked}
        value={bandTypeCode(active) ?? ''}
        onChange={event => {
          const nextType = Number(event.currentTarget.value);
          if (!Number.isFinite(nextType)) return;
          setBandTypes(prev => {
            const copy = prev ? [...prev] : bands.map((_, i) => bandTypeCode(i));
            copy[active] = nextType;
            return copy;
          });
          void request(`/api/reaper/tracks/${track}/fx/${fx}/eq-bands/${active}`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ band_type: nextType }),
          }).catch(() => {});
        }}>
        {REAEQ_TYPES.map(t => <option key={t.code} value={t.code}>{t.label}</option>)}
      </select>
    </div>
    <div class="inspector-param-list">{controls.map(([label, param]) => param && <div class="inspector-param-row" key={param.index}>
      <div class="inspector-param-head"><label htmlFor={`eq-param-${fx}-${param.index}`}>{label}</label><span class="inspector-param-val">{param.display}</span></div>
      <input id={`eq-param-${fx}-${param.index}`} type="range" class="inspector-slider" min={0} max={1} step={0.001} value={param.value} disabled={locked} aria-valuetext={param.display}
        onInput={event => onParamChange(param.index, event.currentTarget.valueAsNumber)} />
    </div>)}
    </div>
  </div>;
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
