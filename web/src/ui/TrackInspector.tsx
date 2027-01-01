import { useEffect, useRef, useState } from 'preact/hooks';
import { guardRule } from '../guard';
import {
  REAPER_UNITY_NORM,
  formatDbTenths,
  reaperNormToDbTenths,
} from '../protocol';
import type {
  ReaperFxBypassResult,
  ReaperFxInfo,
  ReaperFxParam,
  ReaperFxParamResult,
  ReaperMasterSnapshot,
  ReaperSendSnapshot,
  ReaperTrackSnapshot,
  RigCommand,
} from '../protocol';
import { HoldButton } from './HoldButton';
import { ReaperPan } from './ReaperDeck';
import { StockFxContainer } from './StockFxPanel';

export type RequestFn = (path: string, init?: RequestInit) => Promise<Response>;

async function readError(response: Response, fallback: string): Promise<string> {
  const raw = await response.text().catch(() => '');
  if (!raw) return fallback;
  try {
    const parsed = JSON.parse(raw) as { error?: unknown };
    if (typeof parsed.error === 'string' && parsed.error) return parsed.error;
  } catch {
    // Plain-text error from server.
  }
  return raw;
}

export async function fetchTrackFx(request: RequestFn, track: number): Promise<ReaperFxInfo[]> {
  const response = await request(`/api/reaper/tracks/${track}/fx`);
  if (!response.ok) throw new Error(await readError(response, 'Could not load track FX'));
  return response.json();
}

export async function fetchFxParams(request: RequestFn, track: number, fx: number): Promise<ReaperFxParam[]> {
  const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/params`);
  if (!response.ok) throw new Error(await readError(response, 'Could not load FX parameters'));
  return response.json();
}

export async function postFxParam(
  request: RequestFn,
  track: number,
  fx: number,
  param: number,
  value: number,
): Promise<ReaperFxParamResult> {
  const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/param/${param}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ value }),
  });
  if (!response.ok) throw new Error(await readError(response, 'Could not update FX parameter'));
  return response.json();
}

export async function postFxBypass(
  request: RequestFn,
  track: number,
  fx: number,
  enabled: boolean,
): Promise<ReaperFxBypassResult> {
  const response = await request(`/api/reaper/tracks/${track}/fx/${fx}/bypass`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!response.ok) throw new Error(await readError(response, 'Could not toggle FX bypass'));
  return response.json();
}

export async function fetchTrackSends(request: RequestFn, track: number): Promise<ReaperSendSnapshot[]> {
  const response = await request(`/api/reaper/tracks/${track}/sends`);
  if (!response.ok) throw new Error(await readError(response, 'Could not load track sends'));
  return response.json();
}

export async function postTrackSend(
  request: RequestFn,
  track: number,
  send: number,
  patch: { volume_norm?: number; pan?: number; mute?: boolean; touch_end?: boolean },
): Promise<ReaperSendSnapshot[]> {
  const response = await request(`/api/reaper/tracks/${track}/sends/${send}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  });
  if (!response.ok) throw new Error(await readError(response, 'Could not update track send'));
  return response.json();
}

export function filterFxParams(params: readonly ReaperFxParam[], query: string): ReaperFxParam[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...params];
  return params.filter(p => p.name.toLowerCase().includes(needle) || p.display.toLowerCase().includes(needle));
}

function isHelperMissingError(message: string): boolean {
  const lower = message.toLowerCase();
  return lower.includes('fx helper') || lower.includes('reaper-native');
}

export interface TrackInspectorProps {
  track: number;
  name: string;
  color: string | null;
  sendCount: number;
  fxBridgeReady: boolean;
  locked: boolean;
  disabled?: boolean;
  trackState?: ReaperTrackSnapshot | null;
  masterState?: ReaperMasterSnapshot | null;
  showQuickControls?: boolean;
  send?: (command: RigCommand) => void;
  request: RequestFn;
  close(): void;
}

export function TrackInspector({
  track,
  name,
  color,
  sendCount,
  fxBridgeReady,
  locked,
  disabled = false,
  trackState = null,
  masterState = null,
  showQuickControls = false,
  send,
  request,
  close,
}: TrackInspectorProps) {
  const [tab, setTab] = useState<'fx' | 'sends'>('fx');
  const [fxList, setFxList] = useState<ReaperFxInfo[]>([]);
  const [fxLoading, setFxLoading] = useState(false);
  const [fxError, setFxError] = useState('');
  const [helperMissing, setHelperMissing] = useState(!fxBridgeReady);
  const [selectedFx, setSelectedFx] = useState<number | null>(null);
  const [params, setParams] = useState<ReaperFxParam[]>([]);
  const [paramsLoading, setParamsLoading] = useState(false);
  const [paramFilter, setParamFilter] = useState('');
  const [sends, setSends] = useState<ReaperSendSnapshot[]>([]);
  const [sendsLoading, setSendsLoading] = useState(false);
  const [sendsError, setSendsError] = useState('');

  const dialogRef = useRef<HTMLElement>(null);
  const paramInFlight = useRef<Set<number>>(new Set());
  const paramQueued = useRef<Map<number, number>>(new Map());
  const sendInFlight = useRef<Set<number>>(new Set());
  const sendQueued = useRef<Map<number, { volume_norm?: number; pan?: number; mute?: boolean; touch_end?: boolean }>>(new Map());
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  useEffect(() => {
    if (typeof document === 'undefined') return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        close();
      }
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [close]);

  async function loadFx() {
    setFxLoading(true);
    setFxError('');
    try {
      const list = await fetchTrackFx(request, track);
      if (!alive.current) return;
      setFxList(list);
      setHelperMissing(false);
    } catch (err) {
      if (!alive.current) return;
      const msg = err instanceof Error ? err.message : String(err);
      setFxError(msg);
      if (isHelperMissingError(msg)) setHelperMissing(true);
    } finally {
      if (alive.current) setFxLoading(false);
    }
  }

  async function loadParams(fxIndex: number) {
    setParamsLoading(true);
    setFxError('');
    try {
      const list = await fetchFxParams(request, track, fxIndex);
      if (!alive.current) return;
      setParams(list);
    } catch (err) {
      if (!alive.current) return;
      const msg = err instanceof Error ? err.message : String(err);
      setFxError(msg);
      if (isHelperMissingError(msg)) setHelperMissing(true);
    } finally {
      if (alive.current) setParamsLoading(false);
    }
  }

  async function loadSends() {
    if (track === 0) {
      setSends([]);
      setSendsError('');
      return;
    }
    setSendsLoading(true);
    setSendsError('');
    try {
      const list = await fetchTrackSends(request, track);
      if (!alive.current) return;
      setSends(list);
    } catch (err) {
      if (!alive.current) return;
      setSendsError(err instanceof Error ? err.message : String(err));
    } finally {
      if (alive.current) setSendsLoading(false);
    }
  }

  useEffect(() => {
    setSelectedFx(null);
    setParams([]);
    setParamFilter('');
    setHelperMissing(!fxBridgeReady);
    paramQueued.current.clear();
    paramInFlight.current.clear();
    sendQueued.current.clear();
    sendInFlight.current.clear();
    void loadFx();
    if (track > 0) void loadSends();
  }, [track]);

  function selectPlugin(fxIndex: number) {
    if (selectedFx === fxIndex) {
      setSelectedFx(null);
      setParams([]);
      setParamFilter('');
      return;
    }
    setSelectedFx(fxIndex);
    setParams([]);
    setParamFilter('');
    void loadParams(fxIndex);
  }

  async function toggleBypass(fx: ReaperFxInfo) {
    if (locked) return;
    const nextEnabled = !fx.enabled;
    setFxList(list => list.map(item => (item.index === fx.index ? { ...item, enabled: nextEnabled } : item)));
    try {
      const result = await postFxBypass(request, track, fx.index, nextEnabled);
      if (!alive.current) return;
      setFxList(list => list.map(item => (item.index === fx.index ? { ...item, enabled: result.enabled } : item)));
    } catch (err) {
      if (!alive.current) return;
      setFxList(list => list.map(item => (item.index === fx.index ? { ...item, enabled: fx.enabled } : item)));
      setFxError(err instanceof Error ? err.message : String(err));
    }
  }

  async function flushParam(fxIndex: number, paramIndex: number) {
    if (paramInFlight.current.has(paramIndex)) return;
    const value = paramQueued.current.get(paramIndex);
    if (value === undefined) return;
    paramQueued.current.delete(paramIndex);
    paramInFlight.current.add(paramIndex);
    try {
      const result = await postFxParam(request, track, fxIndex, paramIndex, value);
      if (!alive.current) return;
      setParams(list => list.map(p => (p.index === paramIndex
        ? { ...p, value: paramQueued.current.has(paramIndex) ? p.value : result.value, display: result.display }
        : p)));
    } catch (err) {
      if (alive.current) setFxError(err instanceof Error ? err.message : String(err));
    } finally {
      paramInFlight.current.delete(paramIndex);
      if (alive.current && paramQueued.current.has(paramIndex)) {
        void flushParam(fxIndex, paramIndex);
      }
    }
  }

  function updateParam(fxIndex: number, paramIndex: number, value: number) {
    if (locked) return;
    const clamped = Math.max(0, Math.min(1, value));
    setParams(list => list.map(p => (p.index === paramIndex ? { ...p, value: clamped } : p)));
    paramQueued.current.set(paramIndex, clamped);
    void flushParam(fxIndex, paramIndex);
  }

  async function flushSend(sendIndex: number) {
    if (sendInFlight.current.has(sendIndex)) return;
    const patch = sendQueued.current.get(sendIndex);
    if (!patch) return;
    sendQueued.current.delete(sendIndex);
    sendInFlight.current.add(sendIndex);
    try {
      const updated = await postTrackSend(request, track, sendIndex, patch);
      if (!alive.current) return;
      if (!sendQueued.current.has(sendIndex)) {
        setSends(updated);
      }
    } catch (err) {
      if (alive.current) setSendsError(err instanceof Error ? err.message : String(err));
    } finally {
      sendInFlight.current.delete(sendIndex);
      if (alive.current && sendQueued.current.has(sendIndex)) {
        void flushSend(sendIndex);
      }
    }
  }

  function updateSend(
    sendIndex: number,
    patch: { volume_norm?: number; pan?: number; mute?: boolean; touch_end?: boolean },
  ) {
    setSends(list => list.map(s => {
      if (s.index !== sendIndex) return s;
      return {
        ...s,
        ...(patch.volume_norm !== undefined
          ? { volume_norm: patch.volume_norm, db_tenths: reaperNormToDbTenths(patch.volume_norm) }
          : {}),
        ...(patch.pan !== undefined ? { pan: patch.pan } : {}),
        ...(patch.mute !== undefined ? { mute: patch.mute } : {}),
      };
    }));
    const prev = sendQueued.current.get(sendIndex) ?? {};
    sendQueued.current.set(sendIndex, { ...prev, ...patch });
    void flushSend(sendIndex);
  }

  const filteredParams = filterFxParams(params, paramFilter);
  const effectiveSendCount = sends.length > 0 ? sends.length : sendCount;
  const muteRule = guardRule(locked, 'mute');
  const btnBlocked = disabled || guardRule(locked, 'strip_button') === 'blocked';

  return (
    <div class="inspector-backdrop" onClick={close}>
      <aside
        ref={dialogRef}
        class="inspector-drawer"
        role="dialog"
        aria-modal="true"
        aria-labelledby="inspector-title"
        style={color ? { '--track-color': color } : undefined}
        onClick={event => event.stopPropagation()}
      >
        <div class="inspector-color-bar" aria-hidden="true" />
        <header class="inspector-header">
          <div class="inspector-title-wrap">
            {track === 0 && <span class="inspector-track-badge">MST</span>}
            <h2 id="inspector-title">{name}</h2>
          </div>
          <button type="button" class="setup-close" onClick={close} aria-label="Close track inspector">
            Close
          </button>
        </header>

        {showQuickControls && send && trackState && (
          <div class="inspector-quick">
            <div class="inspector-quick-btns">
              <button
                type="button"
                class="led strip-button rec"
                data-led={trackState.rec_arm ? 'on' : 'off'}
                aria-pressed={trackState.rec_arm}
                disabled={btnBlocked}
                onClick={() => send({ type: 'reaper', action: { type: 'toggle_rec_arm', track } })}
              >
                Rec
              </button>
              <button
                type="button"
                class="led strip-button solo"
                data-led={trackState.solo ? 'on' : 'off'}
                aria-pressed={trackState.solo}
                disabled={btnBlocked}
                onClick={() => send({ type: 'reaper', action: { type: 'toggle_solo', track } })}
              >
                Solo
              </button>
              <HoldButton
                label="Mute"
                accessibleLabel={`Mute, ${name}`}
                className="led strip-button mute"
                led={trackState.mute ? 'on' : 'off'}
                pressed={trackState.mute}
                disabled={disabled || muteRule === 'blocked'}
                hold={muteRule === 'hold'}
                action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track } })}
              />
            </div>
            <ReaperPan
              pan={trackState.pan}
              label={`${name} Pan`}
              disabled={btnBlocked}
              onChange={(pan, touch_end) => send({ type: 'reaper', action: { type: 'set_pan', track, pan, touch_end } })}
            />
          </div>
        )}

        {showQuickControls && send && track === 0 && masterState && (
          <div class="inspector-quick">
            <div class="inspector-quick-btns inspector-quick-master">
              <HoldButton
                label="Mute Master"
                accessibleLabel="Mute Master"
                className="led strip-button mute"
                led={masterState.mute ? 'on' : 'off'}
                pressed={masterState.mute}
                disabled={disabled || muteRule === 'blocked'}
                hold={muteRule === 'hold'}
                action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: 0 } })}
              />
            </div>
          </div>
        )}

        <div class="inspector-tabs" role="tablist" aria-label="Track Inspector Sections">
          <button
            type="button"
            role="tab"
            class="inspector-tab"
            aria-selected={tab === 'fx'}
            onClick={() => setTab('fx')}
          >
            FX {fxList.length > 0 ? <span class="inspector-count">{fxList.length}</span> : null}
          </button>
          <button
            type="button"
            role="tab"
            class="inspector-tab"
            aria-selected={tab === 'sends'}
            onClick={() => {
              setTab('sends');
              if (track > 0 && sends.length === 0 && !sendsLoading) void loadSends();
            }}
          >
            Sends {effectiveSendCount > 0 ? <span class="inspector-count">{effectiveSendCount}</span> : null}
          </button>
        </div>

        {locked && (
          <p class="setup-warning inspector-lock-note">
            Guard Mode is active. Unlock Guard Mode to edit FX parameters or send levels.
          </p>
        )}

        <div class="inspector-body">
          {tab === 'fx' ? (
            <section class="inspector-section" aria-label="Track FX">
              {(helperMissing || !fxBridgeReady) && fxList.length === 0 && (
                <div class="inspector-helper-card" role="status">
                  <strong>REAPER FX Helper Required</strong>
                  <p>
                    Run <code>gigkrew setup --reaper-native</code> on the DAW laptop and restart REAPER once to control track plugins and parameters.
                  </p>
                  <button type="button" class="setup-primary" onClick={() => void loadFx()} disabled={fxLoading}>
                    {fxLoading ? 'Checking\u2026' : 'Retry FX Bridge'}
                  </button>
                </div>
              )}

              {fxError && !isHelperMissingError(fxError) && (
                <p class="setup-alert" role="alert">{fxError}</p>
              )}

              {fxLoading && fxList.length === 0 && (
                <p class="inspector-empty">Loading plugins\u2026</p>
              )}

              {!fxLoading && !helperMissing && fxBridgeReady && fxList.length === 0 && !fxError && (
                <p class="inspector-empty">No FX plugins loaded on this track.</p>
              )}

              <div class="inspector-fx-list">
                {fxList.map(fx => {
                  const open = selectedFx === fx.index;
                  return (
                    <div key={fx.index} class="inspector-fx-card" data-open={open} data-bypassed={!fx.enabled}>
                      <div class="inspector-fx-row">
                        <button
                          type="button"
                          class="inspector-fx-select"
                          aria-expanded={open}
                          onClick={() => selectPlugin(fx.index)}
                        >
                          <span class="inspector-fx-idx">{String(fx.index + 1).padStart(2, '0')}</span>
                          <span class="inspector-fx-info">
                            <strong>{fx.name}</strong>
                            <small>
                              {fx.param_count} params
                              {fx.offline ? ' | OFFLINE' : ''}
                            </small>
                          </span>
                          <span class="inspector-fx-chevron" aria-hidden="true">{open ? '\u25be' : '\u25b8'}</span>
                        </button>
                        <button
                          type="button"
                          class="led inspector-bypass-btn"
                          data-led={fx.enabled ? 'on' : 'off'}
                          aria-pressed={fx.enabled}
                          aria-label={`${fx.enabled ? 'Bypass' : 'Enable'} ${fx.name}`}
                          disabled={locked}
                          onClick={() => void toggleBypass(fx)}
                        >
                          {fx.enabled ? 'Active' : 'Bypass'}
                        </button>
                      </div>

                      {open && (
                        <div class="inspector-params">
                          <StockFxContainer name={fx.name} params={params} locked={locked} request={request} track={track} fx={fx.index} onParamChange={(index, value) => updateParam(fx.index, index, value)}>
                          <div class="inspector-filter-row">
                            <input
                              type="search"
                              class="inspector-filter-input"
                              placeholder="Filter parameters..."
                              aria-label="Filter parameters"
                              value={paramFilter}
                              onInput={event => setParamFilter(event.currentTarget.value)}
                            />
                            {paramFilter && (
                              <button
                                type="button"
                                class="inspector-filter-clear"
                                aria-label="Clear filter"
                                onClick={() => setParamFilter('')}
                              >
                                Clear
                              </button>
                            )}
                          </div>

                          {paramsLoading && params.length === 0 ? (
                            <p class="inspector-empty">Loading parameters\u2026</p>
                          ) : filteredParams.length === 0 ? (
                            <p class="inspector-empty">
                              {params.length === 0 ? 'No editable parameters reported.' : 'No parameters match filter.'}
                            </p>
                          ) : (
                            <div class="inspector-param-list">
                              {filteredParams.map(param => (
                                <div key={param.index} class="inspector-param-row">
                                  <div class="inspector-param-head">
                                    <label htmlFor={`fx-param-${fx.index}-${param.index}`}>{param.name}</label>
                                    <span class="inspector-param-val">{param.display}</span>
                                  </div>
                                  <input
                                    id={`fx-param-${fx.index}-${param.index}`}
                                    type="range"
                                    class="inspector-slider"
                                    min={0}
                                    max={1}
                                    step={0.001}
                                    value={param.value}
                                    disabled={locked}
                                    aria-label={param.name}
                                    aria-valuetext={param.display}
                                    onInput={event => updateParam(fx.index, param.index, event.currentTarget.valueAsNumber)}
                                  />
                                </div>
                              ))}
                            </div>
                          )}
                          </StockFxContainer>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            </section>
          ) : (
            <section class="inspector-section" aria-label="Track Sends">
              {track === 0 ? (
                <p class="inspector-empty">Master bus has no track sends. Use the FX tab for master bus plugins.</p>
              ) : (
                <>
                  {sendsError && <p class="setup-alert" role="alert">{sendsError}</p>}
                  {sendsLoading && sends.length === 0 && <p class="inspector-empty">Loading sends\u2026</p>}
                  {!sendsLoading && sends.length === 0 && !sendsError && (
                    <p class="inspector-empty">No sends configured on this track.</p>
                  )}
                  <div class="inspector-sends-list">
                    {sends.map(sendItem => {
                      const target = sendItem.target_name || `Track ${sendItem.target_track}`;
                      const dbLabel = formatDbTenths(sendItem.db_tenths);
                      return (
                        <div key={sendItem.index} class="inspector-send-card" data-muted={sendItem.mute}>
                          <div class="inspector-send-head">
                            <span class="inspector-fx-idx">S{sendItem.index + 1}</span>
                            <strong class="inspector-send-target">{target}</strong>
                            <HoldButton
                              label={sendItem.mute ? 'Muted' : 'Mute'}
                              accessibleLabel={`Mute send to ${target}`}
                              className="led inspector-send-mute mute"
                              led={sendItem.mute ? 'on' : 'off'}
                              pressed={sendItem.mute}
                              disabled={muteRule === 'blocked'}
                              hold={muteRule === 'hold'}
                              action={() => updateSend(sendItem.index, { mute: !sendItem.mute })}
                            />
                          </div>

                          <div class="inspector-send-vol">
                            <div class="inspector-param-head">
                              <label htmlFor={`send-vol-${sendItem.index}`}>Level</label>
                              <button
                                type="button"
                                class="inspector-param-val inspector-unity-btn"
                                disabled={locked}
                                title="Tap to snap send level to 0.0 dB"
                                aria-label={`Reset send level to ${target} to 0.0 dB (current ${dbLabel})`}
                                onClick={() => updateSend(sendItem.index, { volume_norm: REAPER_UNITY_NORM, touch_end: true })}
                              >
                                {dbLabel}
                              </button>
                            </div>
                            <input
                              id={`send-vol-${sendItem.index}`}
                              type="range"
                              class="inspector-slider inspector-send-slider"
                              min={0}
                              max={1}
                              step={0.002}
                              value={sendItem.volume_norm}
                              disabled={locked}
                              aria-label={`Send level to ${target}`}
                              aria-valuetext={dbLabel}
                              onInput={event => updateSend(sendItem.index, { volume_norm: event.currentTarget.valueAsNumber, touch_end: false })}
                              onChange={event => updateSend(sendItem.index, { volume_norm: event.currentTarget.valueAsNumber, touch_end: true })}
                            />
                          </div>

                          <div class="inspector-send-pan">
                            <ReaperPan
                              pan={sendItem.pan}
                              label={`Send pan to ${target}`}
                              disabled={locked}
                              onChange={(pan, touch_end) => updateSend(sendItem.index, { pan, touch_end })}
                            />
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}
            </section>
          )}
        </div>
      </aside>
    </div>
  );
}
