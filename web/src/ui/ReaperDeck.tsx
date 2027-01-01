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
import { FxIcon, MuteIcon, RecIcon, SendsIcon, SoloIcon } from './icons';

export type ReaperLayoutMode = 'desktop' | 'phone-landscape' | 'phone-portrait';

export function detectReaperLayout(): ReaperLayoutMode {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return 'desktop';
  const portrait = window.matchMedia('(max-width: 920px) and (orientation: portrait)').matches;
  if (portrait) return 'phone-portrait';
  const landscape = window.matchMedia('(max-height: 520px), (max-width: 920px) and (orientation: landscape)').matches;
  return landscape ? 'phone-landscape' : 'desktop';
}

export function useReaperLayout(): ReaperLayoutMode {
  const [layout, setLayout] = useState<ReaperLayoutMode>(detectReaperLayout);
  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const queries = [
      window.matchMedia('(max-width: 920px) and (orientation: portrait)'),
      window.matchMedia('(max-height: 520px)'),
      window.matchMedia('(max-width: 920px) and (orientation: landscape)'),
    ];
    const update = () => setLayout(detectReaperLayout());
    for (const q of queries) q.addEventListener('change', update);
    return () => { for (const q of queries) q.removeEventListener('change', update); };
  }, []);
  return layout;
}

export function ChevronIcon({ direction }: { direction: 'right' | 'down' | 'up' }) {
  const d = direction === 'right'
    ? 'M4.2 2.4L7.8 6 4.2 9.6'
    : direction === 'up'
      ? 'M2.4 7.8L6 4.2 9.6 7.8'
      : 'M2.4 4.2L6 7.8 9.6 4.2';
  return (
    <svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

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

function ReaperMeter({ peak, clip, label, horizontal }: { peak: number; clip: boolean; label: string; horizontal?: boolean }) {
  if (horizontal) {
    return (
      <div
        class="meter reaper-meter-h"
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={12}
        aria-valuenow={peak}
        aria-valuetext={`${peak} of 12${clip ? ', clipping' : ''}`}
      >
        {Array.from({ length: 12 }, (_, i) => (
          <span key={i} class="meter-segment" data-lit={peak >= i + 1} aria-hidden="true" />
        ))}
        <span class="meter-clip" data-lit={clip} aria-hidden="true" />
      </div>
    );
  }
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

  function onPointerDown(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
    if (disabled || event.button !== 0 || gesture.current || !travelRef.current) return;
    event.preventDefault();
    event.stopPropagation();
    const now = Date.now();
    if (now - lastTap.current <= DOUBLE_TAP_MS) {
      lastTap.current = 0;
      snapUnity();
      return;
    }
    lastTap.current = now;
    const bounds = travelRef.current.getBoundingClientRect();
    const offset = event.clientY - (bounds.bottom - bounds.height * shownNorm);
    const element = event.currentTarget;
    inputRef.current?.focus({ preventScroll: true });
    element.setPointerCapture(event.pointerId);
    gesture.current = { id: event.pointerId, offset, last: shownNorm };
    setDragNorm(shownNorm);
    onChange(shownNorm, false);
  }

  function onPointerMove(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    const next = normFromEvent(event.clientY, current.offset);
    current.last = next;
    setDragNorm(next);
    onChange(next, false);
  }

  function finish(event: JSX.TargetedPointerEvent<HTMLDivElement>) {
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
        <div class="fader-travel reaper-fader-travel" ref={travelRef} style={{ '--level': `${percent}%` }}>
          <div class="reaper-db-scale" aria-hidden="true">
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
          <div class="fader-slot" aria-hidden="true" />
          <div class="fader-unity reaper-unity" aria-hidden="true" />
          <div
            class="fader-cap"
            data-disabled={disabled}
            aria-hidden="true"
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={finish}
            onPointerCancel={finish}
            onLostPointerCapture={finish}
            onDblClick={snapUnity}
          />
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
          title="Drag the fader cap; double-tap cap to snap to 0.0 dB unity"
          onKeyDown={onKeyDown}
          onInput={() => {}}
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

function ReaperHorizontalFader({ volumeNorm, dbTenths, label, disabled, onChange }: Omit<ReaperFaderProps, 'track'>) {
  const travelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const gesture = useRef<{ id: number; offset: number; last: number } | null>(null);
  const lastTap = useRef(0);
  const [dragNorm, setDragNorm] = useState<number | null>(null);
  const active = dragNorm !== null;
  const shownNorm = dragNorm ?? clamp(Number.isFinite(volumeNorm) ? volumeNorm : 0, 0, 1);
  const shownDbTenths = dragNorm !== null ? reaperNormToDbTenths(dragNorm) : dbTenths;
  const dbText = formatDbTenths(shownDbTenths);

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

  function normFromClientX(clientX: number, offset: number): number {
    const bounds = travelRef.current?.getBoundingClientRect();
    if (!bounds || bounds.width <= 0) return shownNorm;
    return clamp((clientX - offset - bounds.left) / bounds.width, 0, 1);
  }

  function onPointerDown(event: JSX.TargetedPointerEvent<HTMLSpanElement>) {
    if (disabled || event.button !== 0 || gesture.current || !travelRef.current) return;
    event.preventDefault();
    event.stopPropagation();
    const now = Date.now();
    if (now - lastTap.current <= DOUBLE_TAP_MS) {
      lastTap.current = 0;
      snapUnity();
      return;
    }
    lastTap.current = now;
    const bounds = travelRef.current.getBoundingClientRect();
    const offset = event.clientX - (bounds.left + bounds.width * shownNorm);
    const element = event.currentTarget;
    inputRef.current?.focus({ preventScroll: true });
    element.setPointerCapture(event.pointerId);
    gesture.current = { id: event.pointerId, offset, last: shownNorm };
    setDragNorm(shownNorm);
    onChange(shownNorm, false);
  }

  function onPointerMove(event: JSX.TargetedPointerEvent<HTMLSpanElement>) {
    const current = gesture.current;
    if (!current || current.id !== event.pointerId) return;
    const next = normFromClientX(event.clientX, current.offset);
    current.last = next;
    setDragNorm(next);
    onChange(next, false);
  }

  function finish(event: JSX.TargetedPointerEvent<HTMLSpanElement>) {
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
    if (delta === undefined) return;
    event.preventDefault();
    onChange(clamp(shownNorm + delta, 0, 1), true);
  }

  return (
    <div class="reaper-hfader" data-active={active}>
      <div class="reaper-hfader-travel" ref={travelRef}>
        <span class="reaper-hfader-slot" aria-hidden="true" />
        <span class="reaper-hfader-fill" style={{ width: `${shownNorm * 100}%` }} aria-hidden="true" />
        <span class="reaper-hfader-unity" aria-hidden="true" />
        <span
          class="reaper-hfader-cap"
          data-disabled={disabled}
          style={{ left: `${shownNorm * 100}%` }}
          aria-hidden="true"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={finish}
          onPointerCancel={finish}
          onLostPointerCapture={finish}
          onDblClick={snapUnity}
        />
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
        onKeyDown={onKeyDown}
        onInput={() => {}}
      />
    </div>
  );
}

interface MasterProps {
  master: ReaperMasterSnapshot;
  compact: boolean;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  openInspector(track: number, tab?: 'fx' | 'sends'): void;
}

function ReaperMasterStrip({ master, compact, disabled, locked, send, openInspector }: MasterProps) {
  const [permitted, setPermitted] = useState(false);
  useEffect(() => { setPermitted(false); }, [locked, disabled]);

  const faderDisabled = disabled || (locked && !permitted);
  const muteRule = guardRule(locked, 'mute');

  return (
    <section class="strip master reaper-strip reaper-master" data-compact={compact || undefined} aria-label="Master">
      {compact ? (
        <button
          type="button"
          class="reaper-header reaper-master-header reaper-compact-head"
          disabled={disabled}
          aria-label="Open Master actions and FX"
          onClick={() => openInspector(0)}
        >
          <span class="reaper-track-name">Master</span>
        </button>
      ) : (
        <div class="reaper-header reaper-master-header">
          <div class="reaper-header-meta">
            <span class="reaper-bus-tag">OUTPUT</span>
          </div>
          <div class="reaper-track-name" title="Master">Master</div>
        </div>
      )}

      {compact ? (
        <div class="reaper-status-pills">
          <span class={`reaper-pill ${master.mute ? 'is-mute' : ''}`}>{master.mute ? 'M' : 'OUT'}</span>
          {locked && (
            <HoldButton
              className="master-unlock reaper-compact-unlock"
              label={permitted ? 'Open' : 'Hold'}
              accessibleLabel={permitted ? 'Master Fader unlocked' : 'Hold to unlock Master Fader'}
              pressed={permitted}
              disabled={disabled}
              hold
              action={() => setPermitted(true)}
            />
          )}
        </div>
      ) : (
        <div class="reaper-strip-controls">
          <div class="reaper-master-actions reaper-icon-row">
            <HoldButton
              label={<MuteIcon />}
              accessibleLabel="Mute, Master"
              title="Mute Master"
              className="led strip-button mute reaper-icon-btn"
              led={master.mute ? 'on' : 'off'}
              pressed={master.mute}
              disabled={disabled || muteRule === 'blocked'}
              hold={muteRule === 'hold'}
              action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: 0 } })}
            />
            <button
              type="button"
              class="strip-button reaper-fx-btn reaper-icon-btn"
              data-has-fx="true"
              disabled={disabled}
              title="Master FX"
              aria-label="Open FX inspector for Master"
              onClick={() => openInspector(0, 'fx')}
            >
              <FxIcon />
            </button>
            <button
              type="button"
              class="strip-button reaper-sends-btn reaper-icon-btn"
              disabled={disabled}
              title="Master Hardware Outputs"
              aria-label="Open Hardware Outputs for Master"
              onClick={() => openInspector(0, 'sends')}
            >
              <SendsIcon />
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
      )}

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
    </section>
  );
}

interface TrackStripProps {
  track: ReaperTrackSnapshot;
  collapsed: boolean;
  hiddenCount: number;
  folderColor: string | null;
  parentName: string | null;
  compact: boolean;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  toggleFolder(index: number): void;
  openInspector(track: number, tab?: 'fx' | 'sends'): void;
}

const FOLDER_INDENTS_PX = [0, 26, 48, 68, 84];
const COMPACT_FOLDER_INDENTS_PX = [0, 18, 34, 48, 60];

function TrackStatusPills({ track }: { track: ReaperTrackSnapshot }) {
  const showPan = Math.abs(track.pan) >= 0.01;
  return (
    <div class="reaper-status-pills">
      {track.mute && <span class="reaper-pill is-mute">M</span>}
      {track.solo && <span class="reaper-pill is-solo">S</span>}
      {track.rec_arm && <span class="reaper-pill is-rec">R</span>}
      {showPan && <span class="reaper-pill is-pan">{formatPan(track.pan)}</span>}
      {track.has_fx && <span class="reaper-pill is-fx">FX</span>}
      {!track.mute && !track.solo && !track.rec_arm && !showPan && !track.has_fx && <span class="reaper-pill">C</span>}
    </div>
  );
}

function ReaperTrackStrip({
  track,
  collapsed,
  hiddenCount,
  folderColor,
  parentName,
  compact,
  disabled,
  locked,
  send,
  toggleFolder,
  openInspector,
}: TrackStripProps) {
  const displayName = track.name.trim() || `Track ${track.index}`;
  const clampedDepth = Math.min(track.folder_depth, 4);
  const btnBlocked = disabled || guardRule(locked, 'strip_button') === 'blocked';
  const faderBlocked = disabled || guardRule(locked, 'strip_fader') === 'blocked';
  const muteRule = guardRule(locked, 'mute');

  const stripStyle: Record<string, string> = {};
  if (track.color) stripStyle['--track-color'] = track.color;
  if (folderColor) stripStyle['--folder-color'] = folderColor;
  if (clampedDepth > 0) {
    stripStyle['--folder-indent'] = `${(compact ? COMPACT_FOLDER_INDENTS_PX : FOLDER_INDENTS_PX)[clampedDepth]}px`;
  }

  return (
    <section
      class={`strip reaper-strip${compact ? ' reaper-strip-compact' : ''}`}
      data-track={track.index}
      data-selected={track.selected}
      data-folder={track.is_folder || undefined}
      data-collapsed={collapsed || undefined}
      data-depth={clampedDepth}
      data-spacer-before={track.spacer_before || undefined}
      aria-label={displayName}
      style={stripStyle}
    >
      {compact ? (
        <div class="reaper-header reaper-compact-head" data-has-color={track.color !== null || undefined}>
          {track.is_folder && (
            <button
              type="button"
              class="reaper-chev"
              data-collapsed={collapsed || undefined}
              aria-expanded={!collapsed}
              aria-label={collapsed ? `Expand folder ${displayName}` : `Collapse folder ${displayName}`}
              title={collapsed && hiddenCount > 0 ? `Expand ${displayName} (+${hiddenCount})` : `Collapse ${displayName}`}
              onClick={event => { event.stopPropagation(); toggleFolder(track.index); }}
            >
              <ChevronIcon direction={collapsed ? 'right' : 'down'} />
            </button>
          )}
          <button
            type="button"
            class="reaper-compact-name-btn"
            title={displayName}
            disabled={disabled}
            aria-label={`Open actions and FX for ${displayName}`}
            onClick={() => openInspector(track.index)}
          >
            <span class="reaper-track-name">{displayName}</span>
          </button>
        </div>
      ) : (
        <div class="reaper-header" data-has-color={track.color !== null || undefined}>
          {(track.is_folder || clampedDepth > 0) && (
            <div class="reaper-header-meta">
              {track.is_folder ? (
                <button
                  type="button"
                  class="reaper-chev"
                  data-collapsed={collapsed || undefined}
                  aria-expanded={!collapsed}
                  aria-label={collapsed ? `Expand folder ${displayName}` : `Collapse folder ${displayName}`}
                  title={collapsed && hiddenCount > 0 ? `Expand ${displayName} (+${hiddenCount})` : `Collapse ${displayName}`}
                  onClick={() => toggleFolder(track.index)}
                >
                  <ChevronIcon direction={collapsed ? 'right' : 'down'} />
                </button>
              ) : (
                <span class="reaper-depth-tag" title={parentName ?? `Folder depth ${track.folder_depth}`} aria-label={`Folder depth ${track.folder_depth}`}>
                  {'\u21b3'} {parentName ?? `D${track.folder_depth}`}
                </span>
              )}
            </div>
          )}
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
      )}

      {compact ? (
        <TrackStatusPills track={track} />
      ) : (
        <div class="reaper-strip-controls">
          <div class="strip-buttons reaper-buttons reaper-icon-row">
            <button
              type="button"
              class="led strip-button rec reaper-icon-btn"
              data-led={track.rec_arm ? 'on' : 'off'}
              title="Record Arm"
              aria-label={`Rec, ${displayName}`}
              aria-pressed={track.rec_arm}
              disabled={btnBlocked}
              onClick={() => send({ type: 'reaper', action: { type: 'toggle_rec_arm', track: track.index } })}
            >
              <RecIcon />
            </button>
            <button
              type="button"
              class="led strip-button solo reaper-icon-btn"
              data-led={track.solo ? 'on' : 'off'}
              title="Solo"
              aria-label={`Solo, ${displayName}`}
              aria-pressed={track.solo}
              disabled={btnBlocked}
              onClick={() => send({ type: 'reaper', action: { type: 'toggle_solo', track: track.index } })}
            >
              <SoloIcon />
            </button>
            <HoldButton
              label={<MuteIcon />}
              accessibleLabel={`Mute, ${displayName}`}
              title="Mute"
              className="led strip-button mute reaper-icon-btn"
              led={track.mute ? 'on' : 'off'}
              pressed={track.mute}
              disabled={disabled || muteRule === 'blocked'}
              hold={muteRule === 'hold'}
              action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: track.index } })}
            />
            <button
              type="button"
              class="strip-button reaper-fx-btn reaper-icon-btn"
              data-has-fx={track.has_fx || undefined}
              disabled={disabled}
              title="FX"
              aria-label={`Open FX for ${displayName}`}
              onClick={() => openInspector(track.index, 'fx')}
            >
              <FxIcon />
            </button>
            <button
              type="button"
              class="strip-button reaper-sends-btn reaper-icon-btn"
              data-has-sends={track.send_count > 0 || undefined}
              disabled={disabled}
              title="Sends and Hardware Outputs"
              aria-label={`Open Sends for ${displayName}`}
              onClick={() => openInspector(track.index, 'sends')}
            >
              <SendsIcon />
              {track.send_count > 0 ? <small class="reaper-send-dot">{track.send_count}</small> : null}
            </button>
          </div>

          <ReaperPan
            pan={track.pan}
            label={`${displayName} Pan`}
            disabled={btnBlocked}
            onChange={(pan, touch_end) => send({ type: 'reaper', action: { type: 'set_pan', track: track.index, pan, touch_end } })}
          />
        </div>
      )}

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
    </section>
  );
}

interface PortraitProps {
  snapshot: ReaperSnapshot;
  visible: ReturnType<typeof reaperVisibleTracks>;
  disabled: boolean;
  locked: boolean;
  send(command: RigCommand): void;
  toggleFolder(index: number): void;
  openInspector(track: number, tab?: 'fx' | 'sends'): void;
}

function ReaperPortraitView({ snapshot, visible, disabled, locked, send, toggleFolder, openInspector }: PortraitProps) {
  const [expandedTrack, setExpandedTrack] = useState<number | null>(null);
  const [masterPermitted, setMasterPermitted] = useState(false);
  useEffect(() => { setMasterPermitted(false); }, [locked, disabled]);

  const btnBlocked = disabled || guardRule(locked, 'strip_button') === 'blocked';
  const faderBlocked = disabled || guardRule(locked, 'strip_fader') === 'blocked';
  const muteRule = guardRule(locked, 'mute');
  const masterFaderDisabled = disabled || (locked && !masterPermitted);

  return (
    <main class="mixer reaper-mixer reaper-portrait" aria-label="REAPER Native Mixer">
      <div class="reaper-portrait-list" role="region" aria-label="REAPER Tracks">
        <header class="mobile-portrait-header">
          <div class="mobile-portrait-brand">
            <span class="mobile-portrait-badge" aria-hidden="true">GK</span>
            <strong>GigKrew</strong>
            <span class="mobile-portrait-meta">{snapshot.tracks.length} tracks</span>
          </div>
        </header>
        {visible.length === 0 ? (
          <div class="reaper-empty">No tracks in current REAPER project.</div>
        ) : (
          visible.flatMap(entry => {
            const { track, collapsed, hiddenCount } = entry;
            const displayName = track.name.trim() || `Track ${track.index}`;
            const isOpen = expandedTrack === track.index;
            const clampedDepth = Math.min(track.folder_depth, 4);
            const rowStyle: Record<string, string> = {};
            if (track.color) rowStyle['--track-color'] = track.color;
            if (clampedDepth > 0) rowStyle['--portrait-indent'] = `${clampedDepth * 18}px`;

            const row = (
              <section
                key={`p-${track.index}`}
                class="reaper-portrait-row"
                data-track={track.index}
                data-open={isOpen || undefined}
                data-folder={track.is_folder || undefined}
                data-depth={clampedDepth}
                aria-label={displayName}
                style={rowStyle}
              >
                <div class="reaper-portrait-head">
                  {track.is_folder && (
                    <button
                      type="button"
                      class="reaper-chev"
                      data-collapsed={collapsed || undefined}
                      aria-expanded={!collapsed}
                      aria-label={collapsed ? `Expand folder ${displayName}` : `Collapse folder ${displayName}`}
                      title={collapsed && hiddenCount > 0 ? `Expand ${displayName} (+${hiddenCount})` : `Collapse ${displayName}`}
                      onClick={() => toggleFolder(track.index)}
                    >
                      <ChevronIcon direction={collapsed ? 'right' : 'down'} />
                    </button>
                  )}
                  <button
                    type="button"
                    class="reaper-portrait-title-btn"
                    aria-expanded={isOpen}
                    aria-label={`Toggle controls for ${displayName}`}
                    onClick={() => setExpandedTrack(prev => (prev === track.index ? null : track.index))}
                  >
                    <span class="reaper-portrait-name">{displayName}</span>
                    <span class="reaper-portrait-meta">
                      {track.mute && <span class="reaper-pill is-mute">M</span>}
                      {track.solo && <span class="reaper-pill is-solo">S</span>}
                      {track.rec_arm && <span class="reaper-pill is-rec">R</span>}
                      {Math.abs(track.pan) >= 0.01 && <span class="reaper-pill is-pan">{formatPan(track.pan)}</span>}
                      {track.has_fx && <span class="reaper-pill is-fx">FX</span>}
                      <span class="reaper-portrait-db">{formatDbTenths(track.db_tenths)}</span>
                    </span>
                  </button>
                </div>

                <ReaperHorizontalFader
                  volumeNorm={track.volume_norm}
                  dbTenths={track.db_tenths}
                  label={`${displayName}, Track ${track.index} Fader`}
                  disabled={faderBlocked}
                  onChange={(volume_norm, touch_end) => send({ type: 'reaper', action: { type: 'set_volume', track: track.index, volume_norm, touch_end } })}
                />
                <ReaperMeter peak={track.meter_peak} clip={track.meter_clip} label={`${displayName} Meter`} horizontal />

                {isOpen && (
                  <div class="reaper-portrait-tray">
                    <div class="reaper-portrait-actions">
                      <button
                        type="button"
                        class="led strip-button rec"
                        data-led={track.rec_arm ? 'on' : 'off'}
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
                )}
              </section>
            );
            return track.spacer_before
              ? [<div key={`psp-${track.index}`} class="reaper-spacer-v" aria-hidden="true" />, row]
              : [row];
          })
        )}
      </div>

      <section class="reaper-portrait-master" aria-label="Master">
        <div class="reaper-portrait-head reaper-portrait-master-head">
          <button
            type="button"
            class="reaper-portrait-title-btn"
            disabled={disabled}
            aria-label="Open Master FX"
            onClick={() => openInspector(0)}
          >
            <span class="reaper-portrait-name">Master</span>
            <span class="reaper-portrait-meta">
              {snapshot.master.mute && <span class="reaper-pill is-mute">M</span>}
              <span class="reaper-portrait-db">{formatDbTenths(snapshot.master.db_tenths)}</span>
            </span>
          </button>
          {locked && (
            <HoldButton
              className="reaper-portrait-unlock"
              label={masterPermitted ? 'Open' : 'Hold'}
              accessibleLabel={masterPermitted ? 'Master Fader unlocked' : 'Hold to unlock Master Fader'}
              pressed={masterPermitted}
              disabled={disabled}
              hold
              action={() => setMasterPermitted(true)}
            />
          )}
          <HoldButton
            label="Mute"
            accessibleLabel="Mute, Master"
            className="led strip-button mute reaper-portrait-mute"
            led={snapshot.master.mute ? 'on' : 'off'}
            pressed={snapshot.master.mute}
            disabled={disabled || muteRule === 'blocked'}
            hold={muteRule === 'hold'}
            action={() => send({ type: 'reaper', action: { type: 'toggle_mute', track: 0 } })}
          />
        </div>
        <ReaperHorizontalFader
          volumeNorm={snapshot.master.volume_norm}
          dbTenths={snapshot.master.db_tenths}
          label="Master Fader"
          disabled={masterFaderDisabled}
          onChange={(volume_norm, touch_end) => {
            send({ type: 'reaper', action: { type: 'set_volume', track: 0, volume_norm, touch_end } });
            if (locked && touch_end) setMasterPermitted(false);
          }}
        />
        <ReaperMeter peak={snapshot.master.meter_peak} clip={snapshot.master.meter_clip} label="Master Meter" horizontal />
      </section>
    </main>
  );
}

export interface ReaperDeckProps {
  snapshot: ReaperSnapshot;
  disabled: boolean;
  locked: boolean;
  layout?: ReaperLayoutMode;
  send(command: RigCommand): void;
  openInspector(track: number, tab?: 'fx' | 'sends'): void;
}

export function ReaperDeck({ snapshot, disabled, locked, layout: layoutOverride, send, openInspector }: ReaperDeckProps) {
  const detectedLayout = useReaperLayout();
  const layout = layoutOverride ?? detectedLayout;
  const [collapsedIds, setCollapsedIds] = useState<number[]>([]);
  const collapsedSet = new Set(collapsedIds);
  const visible = reaperVisibleTracks(snapshot.tracks, collapsedSet);
  const totalTracks = snapshot.tracks.length;
  const hiddenTotal = totalTracks - visible.length;

  function toggleFolder(index: number) {
    setCollapsedIds(prev => (prev.includes(index) ? prev.filter(id => id !== index) : [...prev, index]));
  }

  if (layout === 'phone-portrait') {
    return (
      <ReaperPortraitView
        snapshot={snapshot}
        visible={visible}
        disabled={disabled}
        locked={locked}
        send={send}
        toggleFolder={toggleFolder}
        openInspector={openInspector}
      />
    );
  }

  const compact = layout === 'phone-landscape';

  return (
    <main class={`mixer reaper-mixer${compact ? ' reaper-landscape' : ''}`} aria-label="REAPER Native Mixer">
      {!compact && (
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
      )}
      <div class="reaper-deck" data-locked={locked} data-compact={compact || undefined}>
        <ReaperMasterStrip
          master={snapshot.master}
          compact={compact}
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
                  compact={compact}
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
