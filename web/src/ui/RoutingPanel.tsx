import { useEffect, useRef, useState } from 'preact/hooks';
import { guardRule } from '../guard';
import { formatDbTenths, REAPER_UNITY_NORM, reaperNormToDbTenths } from '../protocol';
import type { ReaperTrackSnapshot } from '../protocol';
import { HoldButton } from './HoldButton';
import { ReaperPan } from './ReaperDeck';
import type { RequestFn } from './TrackInspector';

const SEND_MODES = [
  { value: 0, label: 'Post-Fader' },
  { value: 3, label: 'Pre-Fader (Post-FX)' },
  { value: 1, label: 'Pre-FX' },
] as const;

type SendMode = typeof SEND_MODES[number]['value'];
type Category = 0 | 1;
type SendTarget = Pick<ReaperTrackSnapshot, 'index' | 'name' | 'is_folder'>;

interface HardwareOutput {
  dst_chan: number;
  stereo: boolean;
  label: string;
}

interface RouteControls {
  index: number;
  volume_norm: number;
  db_tenths: number | null;
  pan: number;
  mute: boolean;
  mode: SendMode;
}

interface Routing {
  master_send: boolean;
  sends: (RouteControls & { dest_track: number; dest_name: string })[];
  hw_outputs: (RouteControls & HardwareOutput)[];
}

type RouteChange = { field: 'vol' | 'pan'; value: number }
  | { field: 'mute'; value: boolean }
  | { field: 'mode'; value: SendMode };

export function hasTrackRouting(track: number): boolean {
  return track > 0;
}

export function sendTargets(tracks: readonly SendTarget[], track: number): SendTarget[] {
  if (!hasTrackRouting(track)) return [];
  return tracks.filter(target => target.index > 0 && target.index !== track)
    .sort((a, b) => Number(b.is_folder) - Number(a.is_folder) || a.index - b.index);
}

export function defaultSendMode(track: number, category: Category): SendMode {
  return category === 1 && hasTrackRouting(track) ? 3 : 0;
}

export function hardwareChoices(outputs: readonly HardwareOutput[], stereo: boolean): HardwareOutput[] {
  return outputs.filter(output => output.stereo === stereo);
}

export function routeDeleteRule(locked: boolean): 'blocked' | 'hold' {
  return guardRule(locked, 'strip_button') === 'blocked' ? 'blocked' : 'hold';
}

interface Props {
  active: boolean;
  track: number;
  tracks: readonly SendTarget[];
  fxBridgeVersion?: number;
  locked: boolean;
  disabled: boolean;
  request: RequestFn;
}

export function RoutingPanel({ fxBridgeVersion = 0, disabled, ...props }: Props) {
  if (fxBridgeVersion < 2) {
    return props.active ? (
      <section class="inspector-section" aria-label="Routing">
        <div class="inspector-helper-card" role="status">
          <strong>Routing requires REAPER FX Helper v2</strong>
          <p>Install or update it via Desktop Launcher or <code>gigkrew setup --reaper-native</code>, then restart REAPER.</p>
        </div>
      </section>
    ) : null;
  }
  if (disabled) return props.active ? <p class="inspector-empty" role="status">Reconnect to manage routing.</p> : null;
  return <RoutingControls {...props} />;
}

function RoutingControls({ active, track, tracks, locked, request }: Omit<Props, 'fxBridgeVersion' | 'disabled'>) {
  const [routing, setRouting] = useState<Routing | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [picker, setPicker] = useState<Category | null>(null);
  const [choice, setChoice] = useState('');
  const [stereo, setStereo] = useState(true);
  const [outputs, setOutputs] = useState<HardwareOutput[] | 'failed' | null>(null);
  const alive = useRef(true);
  const lock = useRef(locked);
  lock.current = locked;
  const working = useRef(false);
  const queued = useRef(new Map<string, () => Promise<void>>());
  const draining = useRef<Promise<boolean>>();
  const trackPath = `/api/reaper/tracks/${track}`;
  const trackRouting = hasTrackRouting(track);
  const editBlocked = guardRule(locked, 'strip_button') === 'blocked';
  const muteRule = guardRule(locked, 'mute');
  const deleteRule = routeDeleteRule(locked);

  useEffect(() => () => { alive.current = false; queued.current.clear(); }, []);
  useEffect(() => {
    if (active) void refresh();
  }, [active]);
  useEffect(() => {
    if (picker !== 1) return;
    let current = true;
    void read<HardwareOutput[]>('/api/reaper/hw-outputs').then(
      items => { if (current) setOutputs(items); },
      () => { if (current) setOutputs('failed'); },
    );
    return () => { current = false; };
  }, [picker]);

  async function read<T>(path: string): Promise<T> {
    const response = await request(path);
    if (!response.ok) throw new Error('Could not load routing data.');
    return response.json();
  }

  async function write(path: string, body?: object) {
    const init = body
      ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
      : { method: 'DELETE' };
    const response = await request(path, init);
    if (!response.ok) throw new Error('Could not save routing changes.');
  }

  async function refresh(change?: () => Promise<void>, failed = false) {
    if (working.current) return;
    working.current = true;
    setBusy(true);
    setError('');
    try {
      // A delete can shift send indexes. Finish any slider writes before changing routing.
      if (draining.current && await draining.current) failed = true;
      else if (change && alive.current) await change();
    } catch {
      failed = true;
    }
    try {
      if (!alive.current) return;
      const next = await read<Routing>(`${trackPath}/routing`);
      if (!alive.current) return;
      setRouting(next);
      if (failed) setError('Could not save routing changes.');
    } catch {
      if (!alive.current) return;
      setRouting(null);
      setError('Could not load routing.');
    } finally {
      working.current = false;
      if (alive.current) setBusy(false);
    }
  }

  async function flushLevels(): Promise<boolean> {
    let failed = false;
    for (const [key, send] of queued.current) {
      queued.current.delete(key);
      try {
        await send();
      } catch {
        queued.current.clear();
        failed = true;
      }
    }
    return failed;
  }

  function updateRoute(category: Category, index: number, patch: RouteChange) {
    if (!alive.current || working.current || (patch.field === 'mute' ? muteRule === 'blocked' : editBlocked)) return;
    const path = `${trackPath}/sends/${category}/${index}`;
    if (patch.field === 'mute' || patch.field === 'mode') {
      void refresh(() => write(path, patch));
      return;
    }
    const list = category === 0 ? 'sends' : 'hw_outputs';
    const values = patch.field === 'vol'
      ? { volume_norm: patch.value, db_tenths: reaperNormToDbTenths(patch.value) }
      : { pan: patch.value };
    setRouting(current => current && { ...current, [list]: current[list].map(route => route.index === index ? { ...route, ...values } : route) });
    queued.current.set(`${path}/${patch.field}`, () => write(path, patch));
    if (draining.current) return;
    draining.current = flushLevels();
    void draining.current.then(failed => {
      draining.current = undefined;
      if (failed && alive.current && !working.current) void refresh(undefined, true);
    });
  }

  function togglePicker(category: Category) {
    setChoice('');
    setStereo(true);
    setOutputs(null);
    setPicker(picker === category ? null : category);
  }

  function renderSection(category: Category, rows: { route: RouteControls; label: string }[]) {
    const isHardware = category === 1;
    const title = isHardware ? 'Hardware Outputs' : 'Track / Bus Sends';
    const addLabel = isHardware ? 'Add hardware output' : 'Add send';
    const open = picker === category;
    const options = !open ? [] : isHardware
      ? hardwareChoices(Array.isArray(outputs) ? outputs : [], stereo).map(output => ({ value: output.dst_chan, label: output.label }))
      : sendTargets(tracks, track).map(target => ({ value: target.index, label: target.name.trim() || `Track ${target.index}` }));
    const selected = options.find(option => String(option.value) === choice);
    const blocked = busy || editBlocked;

    return (
      <section class="inspector-section" aria-label={title}>
        <div class="routing-heading">
          <h3>{title}</h3>
          <button
            type="button"
            class={open ? 'routing-cancel-btn' : 'routing-add-btn'}
            disabled={blocked}
            aria-expanded={open}
            aria-label={open ? `Cancel ${addLabel.toLowerCase()}` : addLabel}
            title={open ? 'Cancel' : addLabel}
            onClick={() => togglePicker(category)}
          >
            {open ? 'Cancel' : '+'}
          </button>
        </div>
        {open && (
          <form class="routing-picker" onSubmit={event => {
            event.preventDefault();
            if (blocked || !selected) return;
            const mode = defaultSendMode(track, category);
            void refresh(async () => {
              await (isHardware
                ? write(`${trackPath}/hw-outputs`, { dst_chan: selected.value, stereo, mode })
                : write(`${trackPath}/sends`, { dest_track: selected.value, mode }));
              if (alive.current) setPicker(null);
            });
          }}>
            {isHardware && (
              <label class="routing-output-type">
                Channels
                <select value={stereo ? 'stereo' : 'mono'} disabled={blocked} onChange={event => {
                  setStereo(event.currentTarget.value === 'stereo');
                  setChoice('');
                }}>
                  <option value="stereo">Stereo</option>
                  <option value="mono">Mono</option>
                </select>
              </label>
            )}
            {isHardware && outputs === 'failed' ? (
              <p class="setup-alert" role="alert">Could not load hardware outputs. Reopen the picker to retry.</p>
            ) : (
              <div class="routing-picker-choice">
                <select aria-label={isHardware ? 'Hardware output' : 'Send destination'} value={choice}
                  disabled={blocked || options.length === 0} onChange={event => setChoice(event.currentTarget.value)}>
                  <option value="" disabled>{options.length ? 'Choose destination' : isHardware && outputs === null ? 'Loading outputs...' : 'No destinations available'}</option>
                  {options.map(option => <option key={option.value} value={option.value}>{option.label}</option>)}
                </select>
                <button type="submit" disabled={blocked || !selected}>Add</button>
              </div>
            )}
          </form>
        )}
        {rows.length === 0 && <p class="inspector-empty">{isHardware ? 'No hardware outputs configured.' : 'No sends configured.'}</p>}
        <div class="inspector-sends-list">
          {rows.map(({ route, label }) => (
            <RouteRow key={`${route.index}:${label}`} route={route} label={label} category={category}
              editDisabled={blocked} muteDisabled={busy || muteRule === 'blocked'} muteHold={muteRule === 'hold'}
              remove={deleteRule === 'hold' ? () => void refresh(async () => {
                if (routeDeleteRule(lock.current) === 'hold') await write(`${trackPath}/sends/${category}/${route.index}`);
              }) : undefined}
              update={patch => updateRoute(category, route.index, patch)} />
          ))}
        </div>
      </section>
    );
  }

  if (!active) return null;
  return (
    <section class="inspector-section inspector-routing" aria-label="Routing">
      {error && <p class="setup-alert" role="alert">{error}</p>}
      {!routing ? (
        busy || !error ? <p class="inspector-empty" role="status">Loading routing...</p>
          : <button type="button" onClick={() => void refresh()}>Retry routing</button>
      ) : (
        <>
          {trackRouting && (
            <label class="routing-master-send">
              Master / Parent Send
              <input type="checkbox" checked={routing.master_send} disabled={busy || editBlocked}
                onChange={event => {
                  const enabled = event.currentTarget.checked;
                  void refresh(() => write(`${trackPath}/master-send`, { enabled }));
                }} />
            </label>
          )}
          {trackRouting && renderSection(0, routing.sends.map(route => ({ route, label: route.dest_name || `Track ${route.dest_track}` })))}
          {renderSection(1, routing.hw_outputs.map(route => ({ route, label: route.label })))}
        </>
      )}
    </section>
  );
}

interface RowProps {
  route: RouteControls;
  label: string;
  category: Category;
  editDisabled: boolean;
  muteDisabled: boolean;
  muteHold: boolean;
  update(patch: RouteChange): void;
  remove?: () => void;
}

function RouteRow({ route, label, category, editDisabled, muteDisabled, muteHold, update, remove }: RowProps) {
  const id = `routing-level-${category}-${route.index}`;
  const db = route.db_tenths === null ? '-inf dB' : formatDbTenths(route.db_tenths);
  return (
    <div class="inspector-send-card" data-muted={route.mute}>
      <div class="inspector-send-head">
        <strong class="inspector-send-target">{label}</strong>
        <HoldButton label={route.mute ? 'Muted' : 'Mute'} accessibleLabel={`Mute ${label}`}
          className="led inspector-send-mute mute" led={route.mute ? 'on' : 'off'} pressed={route.mute}
          disabled={muteDisabled} hold={muteHold} action={() => update({ field: 'mute', value: !route.mute })} />
      </div>
      <div class="inspector-send-vol">
        <div class="inspector-param-head">
          <label htmlFor={id}>Level</label>
          <button type="button" class="inspector-param-val inspector-unity-btn" disabled={editDisabled}
            aria-label={`Reset ${label} to 0.0 dB (current ${db})`}
            onClick={() => update({ field: 'vol', value: REAPER_UNITY_NORM })}>{db}</button>
        </div>
        <input id={id} type="range" class="inspector-slider" min={0} max={1} step={0.002}
          value={route.volume_norm} disabled={editDisabled} aria-label={`Level for ${label}`} aria-valuetext={db}
          onInput={event => update({ field: 'vol', value: event.currentTarget.valueAsNumber })} />
      </div>
      <ReaperPan pan={route.pan} label={`Pan for ${label}`} disabled={editDisabled}
        onChange={value => update({ field: 'pan', value })} />
      <div class="routing-mode">
        <label>
          Send Mode
          <select aria-label={`Send Mode for ${label}`} value={route.mode} disabled={editDisabled} onChange={event => {
            const mode = SEND_MODES.find(option => String(option.value) === event.currentTarget.value);
            if (mode) update({ field: 'mode', value: mode.value });
          }}>
            {SEND_MODES.map(mode => <option key={mode.value} value={mode.value}>{mode.label}</option>)}
          </select>
        </label>
        {remove && <HoldButton label="Delete" accessibleLabel={`Delete ${label}`} disabled={editDisabled} hold action={remove} />}
      </div>
    </div>
  );
}
