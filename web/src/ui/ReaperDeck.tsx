import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { guardRule } from '../guard';
import {
  REAPER_UNITY_NORM,
  formatDbTenths,
  formatPan,
  reaperNormToDbTenths,
  reaperVisibleTracks,
} from '../protocol';
import type {
  ReaperMasterSnapshot,
  ReaperSnapshot,
  ReaperTrackSnapshot,
  RigCommand,
} from '../protocol';
import { HoldButton } from './HoldButton';

const DB_TICKS: readonly { label: string; pct: number; unity?: boolean }[] = [
  { label: '+12', pct: 100 },
  { label: '+6', pct: 84.1 },
  { label: '0', pct: 70.8, unity: true },
  { label: '-6', pct: 59.6 },
  { label: '-12', pct: 50.1 },
  { label: '-24', pct: 35.5 },
  { label: '-48', pct: 17.8 },
  { label: '-inf', pct: 0 },
];

const DOUBLE_TAP_MS = 320;
const PAN_CENTER_SNAP = 0.018;

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value));
}

function ReaperMeter({ peak, clip, label }: { peak: number; clip: boolean; label: string }) {
  return (
    <div
      class="meter reaper-meter"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={12}
      aria-valuenow={peak}
      aria-valuetext={`${peak} of 12${clip ? ', clipping' : ''}`}
    >
      <span class="meter-clip" data-lit={clip} aria-hidden="true" />
      {Array.from({ length: 12 }, (_, i) => (
        <span key={i} class="meter-segment" data-lit={peak >= 12 - i} aria-hidden="true" />
      ))}
    </div>
  );
}

interface PanProps {
  pan: number;
  label: string;
  disabled: boolean;
  onChange(pan: number, touchEnd: boolean): void;
}

export function ReaperPan({ pan, label, disabled, onChange }: PanProps) {
  const trackRef = useRef<HTMLDivElement>(null);
  const gesture = useRef<{ id: number; last: number; moved: boolean } | null>(null);
  const lastTap = useRef(0);
  const [dragPan, setDragPan] = useState<number | null>(null);
  const active = dragPan !== null;
  const shown = dragPan ?? clamp(Number.isFinite(pan) ? pan : 0, -1, 1);
  const text = formatPan(shown);

  useEffect(() => {
    if (!disabled || !gesture.current) return;
    const finalPan = gesture.current.last;
    gesture.current = null;
    setDragPan(null);
    onChange(finalPan, true);
  }, [disabled]);

  function valueFromClientX(clientX: number): number {
    const el = trackRef.current;
    if (!el) return shown;
    const bounds = el.getBoundingClientRect();
    if (bounds.width <= 0) return shown;
    const raw = ((clientX - bounds.left) / bounds.width) * 2 - 1;
    const clamped = clamp(raw, -1, 1);
    return Math.abs(clamped) <= PAN_CENTER_SNAP ? 0 : Math.round(clamped * 1000) / 1000;
  }

  function resetCenter() {
    if (disabled) return;
    gesture.current = null;
    setDragPan(null);
    onChange(0, true);
  }

  function onPointerDown(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
    if (disabled || event.button !== 0 || gesture.current) return;
    event.preventDefault();
    const now = Date.now();
    if (now - lastTap.current <= DOUBLE_TAP_MS) {
      lastTap.current = 0;
      resetCenter();
      return;
    }
    lastTap.current = now;
    event.currentTarget.setPointerCapture(event.pointerId);
    const next = valueFromClientX(event.clientX);
    gesture.current = { id: event.pointerId, last: next, moved: false };
    setDragPan(next);
    onChange(next, false);
  }

  function onPointerMove(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    const next = valueFromClientX(event.clientX);
    if (Math.abs(next - current.last) > 0.002) current.moved = true;
    current.last = next;
    setDragPan(next);
    onChange(next, false);
  }

  function finish(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    gesture.current = null;
    setDragPan(null);
    onChange(current.last, true);
  }

  function onKeyDown(event: JSX.TargetedKeyboardEvent<HTMLDivElement>) {
    if (disabled) return;
    const step = { ArrowLeft: -0.05, ArrowDown: -0.05, ArrowRight: 0.05, ArrowUp: 0.05, PageDown: -0.25, PageUp: 0.25 }[event.key];
    if (event.key === 'Home' || event.key === '0') {
      event.preventDefault();
      resetCenter();
      return;
    }
    if (typeof step !== 'number') return;
    event.preventDefault();
    const next = clamp(Math.round((shown + step) * 100) / 100, -1, 1);
    onChange(Math.abs(next) < 0.01 ? 0 : next, true);
  }

  const fillLeft = shown < 0 ? 50 + shown * 50 : 50;
  const fillWidth = Math.abs(shown) * 50;
  const thumbLeft = 50 + shown * 50;

  return (
    <div class="reaper-pan" data-active={active} data-disabled={disabled}>
      <div class="reaper-pan-head">
        <span class="reaper-pan-end" aria-hidden="true">L</span>
        <button
          type="button"
          class="reaper-pan-badge"
          data-centered={text === 'C'}
          disabled={disabled}
          title="Tap to reset pan to Center"
          aria-label={`Reset ${label} to Center (current ${text})`}
          onClick={resetCenter}
        >
          {text}
        </button>
        <span class="reaper-pan-end" aria-hidden="true">R</span>
      </div>
      <div
        ref={trackRef}
        class="reaper-pan-track"
        role="slider"
        tabIndex={disabled ? -1 : 0}
        aria-label={label}
        aria-valuemin={-100}
        aria-valuemax={100}
        aria-valuenow={Math.round(shown * 100)}
        aria-valuetext={text}
        aria-disabled={disabled}
        title="Drag to pan; double-tap or tap readout to reset to Center"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={finish}
        onPointerCancel={finish}
        onLostPointerCapture={finish}
        onDblClick={resetCenter}
        onKeyDown={onKeyDown}
      >
        <span class="reaper-pan-center" aria-hidden="true" />
        <span
          class="reaper-pan-fill"
          data-side={shown < -0.005 ? 'left' : shown > 0.005 ? 'right' : 'center'}
          style={{ left: `${fillLeft}%`, width: `${fillWidth}%` }}
          aria-hidden="true"
        />
        <span class="reaper-pan-thumb" style={{ left: `${thumbLeft}%` }} aria-hidden="true" />
      </div>
    </div>
  );
}

interface ReaperFaderProps {
  track: number;
  volumeNorm: number;
  dbTenths: number | null;
  label: string;
  disabled: boolean;
  onChange(volumeNorm: number, touchEnd: boolean): void;
}

function ReaperFader({ volumeNorm, dbTenths, label, disabled, onChange }: ReaperFaderProps) {
  const travelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const gesture = useRef<{ id: number; offset: number; last: number } | null>(null);
  const lastTap = useRef(0);
  const [dragNorm, setDragNorm] = useState<number | null>(null);
  const active = dragNorm !== null;
  const shownNorm = dragNorm ?? clamp(Number.isFinite(volumeNorm) ? volumeNorm : 0, 0, 1);
  const shownDbTenths = dragNorm !== null ? reaperNormToDbTenths(dragNorm) : dbTenths;
  const dbText = formatDbTenths(shownDbTenths);
  const percent = shownNorm * 100;

  useEffect(() => {
    if (!disabled || !gesture.current) return;
    const { id, last } = gesture.current;
    gesture.current = null;
    setDragNorm(null);
    onChange(last, true);
    if (inputRef.current?.hasPointerCapture(id)) inputRef.current.releasePointerCapture(id);
  }, [disabled]);

  function snapUnity() {
    if (disabled) return;
    gesture.current = null;
    setDragNorm(null);
    onChange(REAPER_UNITY_NORM, true);
  }

  function normFromEvent(clientY: number, offset: number): number {
    const bounds = travelRef.current?.getBoundingClientRect();
    if (!bounds || bounds.height <= 0) return shownNorm;
    return clamp((bounds.bottom + offset - clientY) / bounds.height, 0, 1);
  }

  function onPointerDown(event: JSX.TargetedPointerEvent<HTMLInputElement>) {
    if (disabled || event.button !== 0 || gesture.current || !travelRef.current) return;
    event.preventDefault();
    const now = Date.now();
    if (now - lastTap.current <= DOUBLE_TAP_MS) {
      lastTap.current = 0;
      snapUnity();
      return;
    }
    lastTap.current = now;
    const bounds = travelRef.current.getBoundingClientRect();
    const offset = event.clientY - (bounds.bottom - bounds.height * shownNorm);
    const effectiveOffset = Math.abs(offset) <= 18 ? offset : 0;
    const next = Math.abs(offset) > 18 ? normFromEvent(event.clientY, 0) : shownNorm;
    const element = event.currentTarget;
    element.focus({ preventScroll: true });
    element.setPointerCapture(event.pointerId);
    gesture.current = { id: event.pointerId, offset: effectiveOffset, last: next };
    setDragNorm(next);
    onChange(next, false);
  }

  function onPointerMove(event: JSX.TargetedPointerEvent<HTMLInputElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    const next = normFromEvent(event.clientY, current.offset);
    current.last = next;
    setDragNorm(next);
    onChange(next, false);
  }

  function finish(event: JSX.TargetedPointerEvent<HTMLInputElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    gesture.current = null;
    setDragNorm(null);
    onChange(current.last, true);
  }

  function onKeyDown(event: JSX.TargetedKeyboardEvent<HTMLInputElement>) {
    if (disabled) return;
    if (event.key === '0') {
      event.preventDefault();
      snapUnity();
      return;
    }
    const delta = { ArrowUp: 0.015, ArrowRight: 0.015, ArrowDown: -0.015, ArrowLeft: -0.015, PageUp: 0.08, PageDown: -0.08 }[event.key];
    if (typeof delta !== 'number') return;
    event.preventDefault();
    onChange(clamp(shownNorm + delta, 0, 1), true);
  }

  return (
    <div class="fader reaper-fader">
      <div class="fader-control reaper-fader-control" data-active={active}>
        <div class="fader-travel reaper-fader-travel" ref={travelRef} aria-hidden="true" style={{ '--level': `${percent}%` }}>
          <div class="reaper-db-scale">
            {DB_TICKS.map(tick => (
              <span
                key={tick.label}
                class="reaper-db-tick"
                data-unity={tick.unity || undefined}
                style={{ bottom: `${tick.pct}%` }}
              >
                <em>{tick.label}</em>
              </span>
            ))}
          </div>
          <div class="fader-slot" />
          <div class="fader-unity reaper-unity" />
          <div class="fader-cap" />
        </div>
        <input
          ref={inputRef}
          type="range"
          min={0}
          max={1000}
          value={Math.round(shownNorm * 1000)}
          disabled={disabled}
          aria-label={label}
          aria-valuetext={dbText}
          aria-orientation="vertical"
          title="Drag fader; double-tap to snap to 0.0 dB unity"
          onKeyDown={onKeyDown}
          onDblClick={snapUnity}
          onInput={event => {
            if (!gesture.current) onChange(clamp(event.currentTarget.valueAsNumber / 1000, 0, 1), true);
          }}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={finish}
          onPointerCancel={finish}
          onLostPointerCapture={finish}
        />
      </div>
      <button
        type="button"
        class="fader-readout reaper-db-readout"
        data-active={active}
        disabled={disabled}
        title="Double-tap fader or tap dB readout to snap to 0.0 dB"
        aria-label={`${label} readout ${dbText}. Press to reset to unity 0.0 dB.`}
        onDblClick={snapUnity}
      >
        {dbText}
      </button>
    </div>
  );
}

interface MasterProps {
  master: ReaperMasterSnapshot;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  openInspector(track: number): void;
}

function ReaperMasterStrip({ master, disabled, locked, send, openInspector }: MasterProps) {
  const [permitted, setPermitted] = useState(false);
  useEffect(() => { setPermitted(false); }, [locked, disabled]);

  const faderDisabled = disabled || (locked && !permitted);
  const muteRule = guardRule(locked, 'mute');

  return (
    <section class="strip master reaper-strip reaper-master" aria-label="Master">
      <div class="reaper-header reaper-master-header">
        <div class="reaper-header-meta">
          <span class="reaper-track-num">MST</span>
          <span class="reaper-bus-tag">OUTPUT</span>
        </div>
        <div class="reaper-track-name" title="Master">Master</div>
      </div>

      <div class="reaper-strip-controls">
        <div class="reaper-master-actions">
          <HoldButton
            label="Mute"
            accessibleLabel="Mute, Master"
            className="led strip-button mute"
            led={master.mute ? 'on' : 'off'}
            pressed={master.mute}
            disabled={disabled || muteRule === 'blocked'}
            hold={muteRule === 'hold'}
            action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: 0 } })}
          />
          <button
            type="button"
            class="strip-button reaper-fx-btn"
            data-has-fx="true"
            disabled={disabled}
            aria-label="Open FX inspector for Master"
            onClick={() => openInspector(0)}
          >
            FX
          </button>
        </div>
        {locked && (
          <HoldButton
            className="master-unlock"
            label={permitted ? 'Open' : 'Hold Unlock'}
            accessibleLabel={permitted ? 'Master Fader unlocked' : 'Hold to unlock Master Fader'}
            pressed={permitted}
            disabled={disabled}
            hold
            action={() => setPermitted(true)}
          />
        )}
        <ReaperPan
          pan={master.pan}
          label="Master Pan"
          disabled={disabled || locked}
          onChange={(pan, touch_end) => send({ type: 'reaper', action: { type: 'set_pan', track: 0, pan, touch_end } })}
        />
      </div>

      <div class="fader-bank reaper-fader-bank">
        <ReaperFader
          track={0}
          volumeNorm={master.volume_norm}
          dbTenths={master.db_tenths}
          label="Master Fader"
          disabled={faderDisabled}
          onChange={(volume_norm, touch_end) => {
            send({ type: 'reaper', action: { type: 'set_volume', track: 0, volume_norm, touch_end } });
            if (locked && touch_end) setPermitted(false);
          }}
        />
        <ReaperMeter peak={master.meter_peak} clip={master.meter_clip} label="Master Meter" />
      </div>

      <div class="strip-index">MST</div>
    </section>
  );
}

interface TrackStripProps {
  track: ReaperTrackSnapshot;
  collapsed: boolean;
  hiddenCount: number;
  folderColor: string | null;
  parentName: string | null;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  toggleFolder(index: number): void;
  openInspector(track: number): void;
}

const FOLDER_INDENTS_PX = [0, 26, 48, 68, 84];

function ReaperTrackStrip({
  track,
  collapsed,
  hiddenCount,
  folderColor,
  parentName,
  disabled,
  locked,
  send,
  toggleFolder,
  openInspector,
}: TrackStripProps) {
  const displayName = track.name.trim() || `Track ${track.index}`;
  const clampedDepth = Math.min(track.folder_depth, 4);
  const trackNum = String(track.index).padStart(2, '0');
  const btnBlocked = disabled || guardRule(locked, 'strip_button') === 'blocked';
  const faderBlocked = disabled || guardRule(locked, 'strip_fader') === 'blocked';
  const muteRule = guardRule(locked, 'mute');

  const stripStyle: Record<string, string> = {};
  if (track.color) stripStyle['--track-color'] = track.color;
  if (folderColor) stripStyle['--folder-color'] = folderColor;
  if (clampedDepth > 0) stripStyle['--folder-indent'] = `${FOLDER_INDENTS_PX[clampedDepth]}px`;

  return (
    <section
      class="strip reaper-strip"
      data-track={track.index}
      data-selected={track.selected}
      data-folder={track.is_folder || undefined}
      data-collapsed={collapsed || undefined}
      data-depth={clampedDepth}
      data-spacer-before={track.spacer_before || undefined}
      aria-label={displayName}
      style={stripStyle}
    >
      <div class="reaper-header" data-has-color={track.color !== null || undefined}>
        <div class="reaper-header-meta">
          <span class="reaper-track-num">{trackNum}</span>
          {track.is_folder ? (
            <button
              type="button"
              class="reaper-folder-toggle"
              aria-expanded={!collapsed}
              aria-label={collapsed ? `Expand folder ${displayName}` : `Collapse folder ${displayName}`}
              onClick={() => toggleFolder(track.index)}
            >
              <span aria-hidden="true">{collapsed ? '\u25b8' : '\u25be'}</span>
              <span>{collapsed && hiddenCount > 0 ? `+${hiddenCount}` : 'BUS'}</span>
            </button>
          ) : clampedDepth > 0 ? (
            <span class="reaper-depth-tag" title={parentName ?? `Folder depth ${track.folder_depth}`} aria-label={`Folder depth ${track.folder_depth}`}>
              {'\u21b3'} {parentName ?? `D${track.folder_depth}`}
            </span>
          ) : null}
        </div>
        <button
          type="button"
          class="reaper-track-name-btn"
          title={displayName}
          disabled={btnBlocked}
          aria-pressed={track.selected}
          onClick={() => send({ type: 'reaper', action: { type: 'select_track', track: track.index } })}
        >
          <span class="reaper-track-name">{displayName}</span>
        </button>
      </div>

      <div class="reaper-strip-controls">
        <div class="strip-buttons reaper-buttons">
          <button
            type="button"
            class="led strip-button rec"
            data-led={track.rec_arm ? 'on' : 'off'}
            aria-label={`Rec, ${displayName}`}
            aria-pressed={track.rec_arm}
            disabled={btnBlocked}
            onClick={() => send({ type: 'reaper', action: { type: 'toggle_rec_arm', track: track.index } })}
          >
            Rec
          </button>
          <button
            type="button"
            class="led strip-button solo"
            data-led={track.solo ? 'on' : 'off'}
            aria-label={`Solo, ${displayName}`}
            aria-pressed={track.solo}
            disabled={btnBlocked}
            onClick={() => send({ type: 'reaper', action: { type: 'toggle_solo', track: track.index } })}
          >
            Solo
          </button>
          <HoldButton
            label="Mute"
            accessibleLabel={`Mute, ${displayName}`}
            className="led strip-button mute"
            led={track.mute ? 'on' : 'off'}
            pressed={track.mute}
            disabled={disabled || muteRule === 'blocked'}
            hold={muteRule === 'hold'}
            action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: track.index } })}
          />
          <button
            type="button"
            class="strip-button reaper-fx-btn"
            data-has-fx={track.has_fx || undefined}
            disabled={disabled}
            aria-label={`Open FX and Sends for ${displayName}`}
            onClick={() => openInspector(track.index)}
          >
            FX{track.send_count > 0 ? <small class="reaper-send-dot">{track.send_count}</small> : null}
          </button>
        </div>

        <ReaperPan
          pan={track.pan}
          label={`${displayName} Pan`}
          disabled={btnBlocked}
          onChange={(pan, touch_end) => send({ type: 'reaper', action: { type: 'set_pan', track: track.index, pan, touch_end } })}
        />
      </div>

      <div class="fader-bank reaper-fader-bank">
        <ReaperFader
          track={track.index}
          volumeNorm={track.volume_norm}
          dbTenths={track.db_tenths}
          label={`${displayName}, Track ${track.index} Fader`}
          disabled={faderBlocked}
          onChange={(volume_norm, touch_end) => send({ type: 'reaper', action: { type: 'set_volume', track: track.index, volume_norm, touch_end } })}
        />
        <ReaperMeter peak={track.meter_peak} clip={track.meter_clip} label={`${displayName} Meter`} />
      </div>

      <div class="strip-index">{trackNum}</div>
    </section>
  );
}

export interface ReaperDeckProps {
  snapshot: ReaperSnapshot;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  openInspector(track: number): void;
}

export function ReaperDeck({ snapshot, disabled, locked, send, openInspector }: ReaperDeckProps) {
  const [collapsedIds, setCollapsedIds] = useState<number[]>([]);
  const collapsedSet = new Set(collapsedIds);
  const visible = reaperVisibleTracks(snapshot.tracks, collapsedSet);
  const totalTracks = snapshot.tracks.length;
  const hiddenTotal = totalTracks - visible.length;

  function toggleFolder(index: number) {
    setCollapsedIds(prev => (prev.includes(index) ? prev.filter(id => id !== index) : [...prev, index]));
  }

  return (
    <main class="mixer reaper-mixer" aria-label="REAPER Native Mixer">
      <div class="deck-legend">
        <span class="legend-title">
          <span class="legend-mark" aria-hidden="true" />
          REAPER Native
          {locked && <span class="legend-guard">Guard Mode</span>}
          {!snapshot.connected && <span class="legend-guard">REAPER Offline</span>}
        </span>
        <span class="legend-count">
          MASTER <b>+</b> {visible.length}{hiddenTotal > 0 ? ` / ${totalTracks}` : ''} TRACKS
        </span>
      </div>
      <div class="reaper-deck" data-locked={locked}>
        <ReaperMasterStrip
          master={snapshot.master}
          disabled={disabled}
          locked={locked}
          send={send}
          openInspector={openInspector}
        />
        <div class="reaper-rail" role="region" aria-label="REAPER Tracks">
          {visible.length === 0 ? (
            <div class="reaper-empty">No tracks in current REAPER project.</div>
          ) : (
            visible.flatMap(entry => {
              const strip = (
                <ReaperTrackStrip
                  key={`t-${entry.track.index}`}
                  track={entry.track}
                  collapsed={entry.collapsed}
                  hiddenCount={entry.hiddenCount}
                  folderColor={entry.folderColor}
                  parentName={entry.parentName}
                  disabled={disabled}
                  locked={locked}
                  send={send}
                  toggleFolder={toggleFolder}
                  openInspector={openInspector}
                />
              );
              return entry.track.spacer_before
                ? [<div key={`sp-${entry.track.index}`} class="reaper-spacer" aria-hidden="true" />, strip]
                : [strip];
            })
          )}
        </div>
      </div>
    </main>
  );
}
