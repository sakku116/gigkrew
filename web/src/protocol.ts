export const STRIP_COUNT = 8;
export const MASTER_FADER = STRIP_COUNT;
export const FADER_MAX = 16_383;

export const stripButtons = ['rec', 'solo', 'mute', 'select'] as const;
export const navigationButtons = ['bank_left', 'bank_right', 'channel_left', 'channel_right'] as const;
export const transportButtons = ['rewind', 'fast_forward', 'stop', 'play', 'record', 'marker_mode'] as const;
export const markerActionButtons = ['marker_prev', 'marker_next'] as const;

export type BridgeMode = 'demo' | 'live';
export type LedState = 'off' | 'flash' | 'on';
export type StripButton = typeof stripButtons[number];
export type NavigationButton = typeof navigationButtons[number];
export type TransportButton = typeof transportButtons[number];
export type MarkerActionButton = typeof markerActionButtons[number];
export type ButtonId =
  | { kind: StripButton; strip: number }
  | { kind: NavigationButton }
  | { kind: TransportButton }
  | { kind: MarkerActionButton };

export type RigCommand =
  | { type: 'fader_touch'; fader: number; touched: boolean }
  | { type: 'fader_move'; fader: number; position: number }
  | { type: 'button'; button: ButtonId }
  | { type: 'select_press'; strip: number; pressed: boolean }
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
  const { type, fader, position, touched, button, strip, delta, pressed } = message;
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
      if (!isRecord(button)) return null;
      const { kind, strip } = button;
      if (oneOf(kind, navigationButtons) || oneOf(kind, transportButtons) || oneOf(kind, markerActionButtons)) {
        return { type, button: { kind } };
      }
      if (oneOf(kind, stripButtons) && intInRange(strip, 0, STRIP_COUNT - 1)) {
        return { type, button: { kind, strip } };
      }
      return null;
    }
    default:
      return null;
  }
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
  const { strips, master, mode, navigation, transport, timecode, assignment } = value;
  return (mode === 'demo' || mode === 'live') && isFader(master)
    && Array.isArray(strips) && strips.length === STRIP_COUNT && strips.every(isStrip)
    && isRecord(navigation) && navigationButtons.every(key => isLed(navigation[key]))
    && isRecord(transport) && transportButtons.every(key => isLed(transport[key]))
    && isDisplayText(timecode, 10, 20) && isDisplayText(assignment, 2, 4);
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
