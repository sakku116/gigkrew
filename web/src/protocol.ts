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

export type BridgeMode = 'demo' | 'live';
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
