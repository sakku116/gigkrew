export const STRIP_COUNT = 8;
export const MASTER_FADER = STRIP_COUNT;
export const FADER_MAX = 16_383;

export const stripButtons = ['rec', 'solo', 'mute', 'select'] as const;
export const navigationButtons = ['bank_left', 'bank_right', 'channel_left', 'channel_right'] as const;
export const transportButtons = ['rewind', 'fast_forward', 'stop', 'play', 'record', 'marker_mode'] as const;
export const markerActionButtons = ['marker_prev', 'marker_next'] as const;
export const assignModes = ['pan', 'send', 'plugin', 'track', 'eq', 'instrument'] as const;
export const modifiers = ['shift', 'option', 'control', 'alt'] as const;
const globalButtons = [
  ...navigationButtons,
  ...transportButtons,
  ...markerActionButtons,
  ...assignModes.map(mode => `assign_${mode}` as const),
  'flip',
] as const;

export type BridgeMode = 'demo' | 'live' | 'reaper';
export const REAPER_UNITY_NORM = 0.70794576;
export const REAPER_MAX_VOLUME = 3.9810717055;

export const reaperTransportCommands = [
  'play',
  'stop',
  'record',
  'repeat',
  'rewind',
  'fast_forward',
  'prev_marker',
  'next_marker',
] as const;
export type ReaperTransportCommand = typeof reaperTransportCommands[number];

export type ReaperAction =
  | { type: 'set_volume'; track: number; volume_norm: number; touch_end: boolean }
  | { type: 'set_pan'; track: number; pan: number; touch_end: boolean }
  | { type: 'toggle_mute'; track: number }
  | { type: 'toggle_solo'; track: number }
  | { type: 'toggle_rec_arm'; track: number }
  | { type: 'select_track'; track: number }
  | { type: 'transport'; command: ReaperTransportCommand }
  | { type: 'jump_marker'; id: number };

export interface ReaperTrackSnapshot {
  index: number;
  name: string;
  color: string | null;
  folder_depth: number;
  is_folder: boolean;
  parent_index: number | null;
  spacer_before?: boolean;
  volume_norm: number;
  db_tenths: number | null;
  pan: number;
  mute: boolean;
  solo: boolean;
  rec_arm: boolean;
  selected: boolean;
  has_fx: boolean;
  send_count: number;
  meter_peak: number;
  meter_clip: boolean;
}

export interface ReaperMasterSnapshot {
  volume_norm: number;
  db_tenths: number | null;
  pan: number;
  mute: boolean;
  meter_peak: number;
  meter_clip: boolean;
}

export interface ReaperTransportSnapshot {
  playing: boolean;
  paused: boolean;
  recording: boolean;
  repeat: boolean;
  position_str: string;
  beats_str: string;
}

export interface ReaperMarkerSnapshot {
  id: number;
  name: string;
  position: number;
  color: string | null;
}

export interface ReaperSnapshot {
  connected: boolean;
  url: string;
  fx_bridge_ready: boolean;
  fx_bridge_version?: number;
  master: ReaperMasterSnapshot;
  tracks: ReaperTrackSnapshot[];
  transport: ReaperTransportSnapshot;
  markers: ReaperMarkerSnapshot[];
}

export interface ReaperSendSnapshot {
  index: number;
  target_track: number;
  target_name: string;
  volume_norm: number;
  db_tenths: number | null;
  pan: number;
  mute: boolean;
}

export interface ReaperFxInfo {
  index: number;
  name: string;
  enabled: boolean;
  offline: boolean;
  param_count: number;
}

export interface ReaperFxParam {
  index: number;
  name: string;
  value: number;
  display: string;
}

export interface ReaperFxParamResult {
  value: number;
  display: string;
}

export interface ReaperFxBypassResult {
  enabled: boolean;
}

export interface VisibleReaperTrack {
  track: ReaperTrackSnapshot;
  collapsed: boolean;
  hiddenCount: number;
  folderColor: string | null;
  parentName: string | null;
}
export type LedState = 'off' | 'flash' | 'on';
export type StripButton = typeof stripButtons[number];
export type NavigationButton = typeof navigationButtons[number];
export type TransportButton = typeof transportButtons[number];
export type MarkerActionButton = typeof markerActionButtons[number];
export type AssignMode = typeof assignModes[number];
export type Modifier = typeof modifiers[number];
export type ButtonId =
  | { kind: StripButton; strip: number }
  | { kind: typeof globalButtons[number] }
  | { kind: 'modifier'; modifier: Modifier }
  | { kind: 'function_key'; index: number };
export type ModifiedAction =
  | { type: 'button'; button: Exclude<ButtonId, { kind: 'modifier' }> }
  | { type: 'vpot_press'; strip: number };

export type RigCommand =
  | { type: 'reaper'; action: ReaperAction }
  | { type: 'fader_touch'; fader: number; touched: boolean }
  | { type: 'fader_move'; fader: number; position: number }
  | { type: 'button'; button: ButtonId }
  | { type: 'select_press'; strip: number; pressed: boolean }
  | { type: 'send_select'; slot: number }
  | { type: 'modified'; modifier: Modifier; action: ModifiedAction }
  | { type: 'vpot_turn'; strip: number; delta: number }
  | { type: 'vpot_press'; strip: number };

export interface FaderSnapshot {
  position: number;
  db_tenths: number | null;
}

export interface MeterSnapshot {
  peak: number;
  clip: boolean;
}

const vpotRingModes = ['single', 'boost_cut', 'wrap', 'spread'] as const;
export interface VpotSnapshot {
  mode: typeof vpotRingModes[number];
  value: number;
  center_led: boolean;
}

export type StripSnapshot = Record<StripButton, LedState> & {
  scribble_top: string;
  scribble_bottom: string;
  fader: FaderSnapshot;
  meter: MeterSnapshot;
  vpot: VpotSnapshot;
};

export interface MixerSnapshot {
  mode: BridgeMode;
  strips: StripSnapshot[];
  master: FaderSnapshot;
  navigation: Record<NavigationButton, LedState>;
  transport: Record<TransportButton, LedState>;
  timecode: string;
  assignment: string;
  assign_mode: Record<AssignMode, LedState>;
  flip: LedState;
  modifiers: Record<Modifier, LedState>;
  function_keys: LedState[];
}

export type ServerEvent =
  | { type: 'reaper_snapshot'; snapshot: ReaperSnapshot }
  | { type: 'snapshot'; snapshot: MixerSnapshot }
  | { type: 'meters'; meters: MeterSnapshot[] }
  | { type: 'error'; message: string };

const version = { v: 'v1' } as const;

export function serializeCommand(command: RigCommand): string {
  return JSON.stringify({ ...command, ...version });
}

export function parseCommand(text: string): RigCommand | null {
  const message = parseWire(text);
  if (!message) return null;
  const { type, fader, position, touched, strip, delta, pressed, slot, modifier, action } = message;
  switch (type) {
    case 'reaper': {
      const reaperAction = parseReaperAction(action);
      return reaperAction ? { type, action: reaperAction } : null;
    }
    case 'fader_touch':
      return intInRange(fader, 0, MASTER_FADER) && typeof touched === 'boolean'
        ? { type, fader, touched } : null;
    case 'fader_move':
      return intInRange(fader, 0, MASTER_FADER) && intInRange(position, 0, FADER_MAX)
        ? { type, fader, position } : null;
    case 'select_press':
      return intInRange(strip, 0, STRIP_COUNT - 1) && typeof pressed === 'boolean'
        ? { type, strip, pressed } : null;
    case 'vpot_turn':
      return intInRange(strip, 0, STRIP_COUNT - 1) && intInRange(delta, -128, 127) && delta !== 0
        ? { type, strip, delta } : null;
    case 'vpot_press':
      return intInRange(strip, 0, STRIP_COUNT - 1) ? { type, strip } : null;
    case 'button': {
      const button = parseButton(message.button);
      return button ? { type, button } : null;
    }
    case 'send_select':
      return intInRange(slot, 0, STRIP_COUNT - 1) ? { type, slot } : null;
    case 'modified': {
      if (!oneOf(modifier, modifiers) || !isRecord(action)) return null;
      if (action.type === 'vpot_press' && intInRange(action.strip, 0, STRIP_COUNT - 1)) {
        return { type, modifier, action: { type: 'vpot_press', strip: action.strip } };
      }
      const button = action.type === 'button' ? parseButton(action.button) : null;
      return button && button.kind !== 'modifier' ? { type, modifier, action: { type: 'button', button } } : null;
    }
    default:
      return null;
  }
}

function parseButton(value: unknown): ButtonId | null {
  if (!isRecord(value)) return null;
  const { kind, strip, modifier, index } = value;
  if (oneOf(kind, globalButtons)) return { kind };
  if (oneOf(kind, stripButtons) && intInRange(strip, 0, STRIP_COUNT - 1)) return { kind, strip };
  if (kind === 'modifier' && oneOf(modifier, modifiers)) return { kind, modifier };
  if (kind === 'function_key' && intInRange(index, 0, 3)) return { kind, index };
  return null;
}

export function parseServerEvent(text: string): ServerEvent | null {
  const event = parseWire(text);
  if (!event) return null;
  if (event.type === 'reaper_snapshot' && isReaperSnapshot(event.snapshot)) {
    return { type: 'reaper_snapshot', snapshot: event.snapshot };
  }
  if (event.type === 'snapshot' && isSnapshot(event.snapshot)) {
    return { type: 'snapshot', snapshot: event.snapshot };
  }
  if (event.type === 'meters' && Array.isArray(event.meters)
    && event.meters.length === STRIP_COUNT && event.meters.every(isMeter)) {
    return { type: 'meters', meters: event.meters };
  }
  if (event.type === 'error' && typeof event.message === 'string') {
    return { type: 'error', message: event.message };
  }
  return null;
}

export function reaperNormToDbTenths(norm: number): number | null {
  const clamped = Math.max(0, Math.min(1, norm));
  const vol = REAPER_MAX_VOLUME * (clamped ** 4);
  return vol > 0 ? Math.round(200 * Math.log10(vol)) : null;
}

export function formatDbTenths(db_tenths: number | null): string {
  if (db_tenths === null) return '-inf';
  const sign = db_tenths >= 0 ? '+' : '';
  return `${sign}${(db_tenths / 10).toFixed(1)} dB`;
}

export function formatPan(pan: number): string {
  const clamped = Math.max(-1, Math.min(1, Number.isFinite(pan) ? pan : 0));
  const pct = Math.round(Math.abs(clamped) * 100);
  if (pct === 0) return 'C';
  return clamped < 0 ? `${pct}%L` : `${pct}%R`;
}

export function reaperVisibleTracks(
  tracks: readonly ReaperTrackSnapshot[],
  collapsedFolderIds: ReadonlySet<number>,
): VisibleReaperTrack[] {
  const byIndex = new Map<number, ReaperTrackSnapshot>();
  for (const track of tracks) byIndex.set(track.index, track);

  const hiddenBy = new Map<number, number>();
  const visible: ReaperTrackSnapshot[] = [];
  const ancestorColor = new Map<number, string | null>();

  for (const track of tracks) {
    let outermostCollapsed: number | null = null;
    let nearestColor: string | null = null;
    let parentId = track.parent_index;
    let steps = 0;
    while (parentId !== null && steps < tracks.length) {
      const parent = byIndex.get(parentId);
      if (!parent) break;
      if (nearestColor === null && parent.color) nearestColor = parent.color;
      if (collapsedFolderIds.has(parent.index)) outermostCollapsed = parent.index;
      parentId = parent.parent_index;
      steps++;
    }
    if (outermostCollapsed !== null) {
      hiddenBy.set(outermostCollapsed, (hiddenBy.get(outermostCollapsed) ?? 0) + 1);
    } else {
      visible.push(track);
      ancestorColor.set(track.index, nearestColor);
    }
  }

  return visible.map(track => {
    const parent = track.parent_index !== null ? byIndex.get(track.parent_index) : undefined;
    return {
      track,
      collapsed: track.is_folder && collapsedFolderIds.has(track.index),
      hiddenCount: hiddenBy.get(track.index) ?? 0,
      folderColor: ancestorColor.get(track.index) ?? null,
      parentName: parent ? (parent.name.trim() || `Track ${parent.index}`) : null,
    };
  });
}

function parseReaperAction(value: unknown): ReaperAction | null {
  if (!isRecord(value)) return null;
  const { type, track, volume_norm, pan, touch_end, command, id } = value;
  switch (type) {
    case 'set_volume':
      return nonNegInt(track) && finiteInRange(volume_norm, 0, 1) && typeof touch_end === 'boolean'
        ? { type, track, volume_norm, touch_end } : null;
    case 'set_pan':
      return nonNegInt(track) && finiteInRange(pan, -1, 1) && typeof touch_end === 'boolean'
        ? { type, track, pan, touch_end } : null;
    case 'toggle_mute':
    case 'toggle_solo':
    case 'toggle_rec_arm':
    case 'select_track':
      return nonNegInt(track) ? { type, track } : null;
    case 'transport':
      return oneOf(command, reaperTransportCommands) ? { type, command } : null;
    case 'jump_marker':
      return nonNegInt(id) ? { type, id } : null;
    default:
      return null;
  }
}

function isReaperSnapshot(value: unknown): value is ReaperSnapshot {
  if (!isRecord(value)) return false;
  return typeof value.connected === 'boolean'
    && typeof value.url === 'string'
    && typeof value.fx_bridge_ready === 'boolean'
    && (value.fx_bridge_version === undefined || nonNegInt(value.fx_bridge_version))
    && isReaperMaster(value.master)
    && Array.isArray(value.tracks) && value.tracks.every(isReaperTrack)
    && isReaperTransport(value.transport)
    && Array.isArray(value.markers) && value.markers.every(isReaperMarker);
}

function isReaperMaster(value: unknown): value is ReaperMasterSnapshot {
  return isRecord(value)
    && finiteInRange(value.volume_norm, 0, 1)
    && (value.db_tenths === null || intInRange(value.db_tenths, -32768, 32767))
    && finiteInRange(value.pan, -1, 1)
    && typeof value.mute === 'boolean'
    && intInRange(value.meter_peak, 0, 12)
    && typeof value.meter_clip === 'boolean';
}

function isReaperTrack(value: unknown): value is ReaperTrackSnapshot {
  return isRecord(value)
    && nonNegInt(value.index)
    && typeof value.name === 'string'
    && (value.color === null || typeof value.color === 'string')
    && intInRange(value.folder_depth, 0, 255)
    && typeof value.is_folder === 'boolean'
    && (value.parent_index === null || nonNegInt(value.parent_index))
    && (value.spacer_before === undefined || typeof value.spacer_before === 'boolean')
    && finiteInRange(value.volume_norm, 0, 1)
    && (value.db_tenths === null || intInRange(value.db_tenths, -32768, 32767))
    && finiteInRange(value.pan, -1, 1)
    && typeof value.mute === 'boolean'
    && typeof value.solo === 'boolean'
    && typeof value.rec_arm === 'boolean'
    && typeof value.selected === 'boolean'
    && typeof value.has_fx === 'boolean'
    && nonNegInt(value.send_count)
    && intInRange(value.meter_peak, 0, 12)
    && typeof value.meter_clip === 'boolean';
}

function isReaperTransport(value: unknown): value is ReaperTransportSnapshot {
  return isRecord(value)
    && typeof value.playing === 'boolean'
    && typeof value.paused === 'boolean'
    && typeof value.recording === 'boolean'
    && typeof value.repeat === 'boolean'
    && typeof value.position_str === 'string'
    && typeof value.beats_str === 'string';
}

function isReaperMarker(value: unknown): value is ReaperMarkerSnapshot {
  return isRecord(value)
    && nonNegInt(value.id)
    && typeof value.name === 'string'
    && typeof value.position === 'number' && Number.isFinite(value.position)
    && (value.color === null || typeof value.color === 'string');
}

function nonNegInt(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 0xffffffff;
}

function finiteInRange(value: unknown, min: number, max: number): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= min && value <= max;
}

function parseWire(text: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(text);
    return isRecord(value) && value.v === version.v ? value : null;
  } catch {
    return null;
  }
}

function isSnapshot(value: unknown): value is MixerSnapshot {
  if (!isRecord(value)) return false;
  const {
    strips, master, mode, navigation, transport, timecode, assignment,
    assign_mode, flip, modifiers: modifierLeds, function_keys,
  } = value;
  return (mode === 'demo' || mode === 'live') && isFader(master)
    && Array.isArray(strips) && strips.length === STRIP_COUNT && strips.every(isStrip)
    && isLedMap(navigation, navigationButtons)
    && isLedMap(transport, transportButtons)
    && isDisplayText(timecode, 10, 20) && isDisplayText(assignment, 2, 4)
    && isLedMap(assign_mode, assignModes)
    && isLed(flip) && isLedMap(modifierLeds, modifiers)
    && Array.isArray(function_keys) && function_keys.length === 4 && function_keys.every(isLed);
}

function isDisplayText(value: unknown, min: number, max: number): boolean {
  return typeof value === 'string' && value.length >= min && value.length <= max && /^[ -~]+$/.test(value);
}

function isStrip(value: unknown): value is StripSnapshot {
  return isRecord(value) && isCellLine(value.scribble_top) && isCellLine(value.scribble_bottom)
    && isFader(value.fader) && isMeter(value.meter) && isVpot(value.vpot)
    && stripButtons.every(key => isLed(value[key]));
}

function isMeter(value: unknown): value is MeterSnapshot {
  return isRecord(value) && intInRange(value.peak, 0, 12) && typeof value.clip === 'boolean';
}

function isVpot(value: unknown): value is VpotSnapshot {
  return isRecord(value) && oneOf(value.mode, vpotRingModes)
    && intInRange(value.value, 0, 11) && typeof value.center_led === 'boolean';
}

function isCellLine(value: unknown): boolean {
  return typeof value === 'string' && value.length === 7 && /^[ -~]{7}$/.test(value);
}

function isFader(value: unknown): value is FaderSnapshot {
  return isRecord(value) && intInRange(value.position, 0, FADER_MAX)
    && (value.db_tenths === null || intInRange(value.db_tenths, -32768, 32767));
}

function isLedMap(value: unknown, keys: readonly string[]): boolean {
  return isRecord(value) && keys.every(key => isLed(value[key]));
}

function isLed(value: unknown): value is LedState {
  return value === 'off' || value === 'flash' || value === 'on';
}

function intInRange(value: unknown, min: number, max: number): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= min && value <= max;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function oneOf<T extends string>(value: unknown, options: readonly T[]): value is T {
  return options.some(option => value === option);
}
