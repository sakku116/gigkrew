export type GuardControl = 'strip_fader' | 'strip_button' | 'navigation' | 'mute' | 'master' | 'transport';
export type GuardRule = 'allowed' | 'blocked' | 'hold';
export const HOLD_MS = 600;

export function guardRule(locked: boolean, control: GuardControl): GuardRule {
  if (!locked) return 'allowed';
  return control === 'mute' || control === 'master' || control === 'transport' ? 'hold' : 'blocked';
}

export function holdConfirmed(elapsedMs: number): boolean {
  return elapsedMs >= HOLD_MS;
}
