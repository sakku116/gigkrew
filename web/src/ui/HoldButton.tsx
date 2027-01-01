import { useEffect, useRef, useState } from 'preact/hooks';
import type { ComponentChildren, JSX } from 'preact';
import { HOLD_MS, holdConfirmed } from '../guard';

interface Props {
  label: ComponentChildren;
  className?: string;
  accessibleLabel?: string;
  title?: string;
  disabled?: boolean;
  pressed?: boolean;
  led?: string;
  hold: boolean;
  action(): void;
}

export function HoldButton({ label, accessibleLabel = typeof label === 'string' ? label : '', title, className, disabled, pressed, led, hold, action }: Props) {
  const timer = useRef<ReturnType<typeof setTimeout>>();
  const [holding, setHolding] = useState(false);
  function cancel() {
    clearTimeout(timer.current);
    timer.current = undefined;
    setHolding(false);
  }
  useEffect(() => { if (disabled || !hold) cancel(); }, [disabled, hold]);
  useEffect(() => () => clearTimeout(timer.current), []);
  function start(event: JSX.TargetedPointerEvent<HTMLButtonElement>) {
    if (!hold || disabled || event.button !== 0 || timer.current) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setHolding(true);
    const started = performance.now();
    timer.current = setTimeout(() => {
      timer.current = undefined;
      setHolding(false);
      if (holdConfirmed(performance.now() - started)) action();
    }, HOLD_MS);
  }
  return <button type="button" class={className} data-led={led} data-guard={hold ? 'hold' : undefined} data-holding={holding}
    title={title} aria-label={hold ? `${accessibleLabel}, hold to confirm` : accessibleLabel} aria-pressed={pressed} disabled={disabled}
    onPointerDown={start} onPointerUp={cancel} onPointerCancel={cancel} onLostPointerCapture={cancel}
    onPointerMove={event => {
      if (!timer.current) return;
      const rect = event.currentTarget.getBoundingClientRect();
      if (event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom) cancel();
    }}
    onClick={() => { if (!hold) action(); }}
    onKeyDown={event => {
      if (!hold || event.repeat || (event.key !== ' ' && event.key !== 'Enter') || timer.current) return;
      event.preventDefault();
      setHolding(true);
      const started = performance.now();
      timer.current = setTimeout(() => { timer.current = undefined; setHolding(false); if (holdConfirmed(performance.now() - started)) action(); }, HOLD_MS);
    }}
    onKeyUp={event => { if (hold && (event.key === ' ' || event.key === 'Enter')) { event.preventDefault(); cancel(); } }}
    onBlur={cancel}>{label}</button>;
}
