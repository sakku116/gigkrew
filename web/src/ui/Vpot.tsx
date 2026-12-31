import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { RigCommand, VpotSnapshot } from '../protocol';

interface Props {
  strip: number;
  label: string;
  ring?: VpotSnapshot;
  disabled: boolean;
  turnOnly?: boolean;
  send(command: RigCommand): void;
}

type Pointer = JSX.TargetedPointerEvent<HTMLButtonElement>;
const LEDS = Array.from({ length: 11 }, (_, i) => {
  const angle = (-135 + 27 * i) * Math.PI / 180;
  return { cx: 32 + Math.sin(angle) * 25, cy: 32 - Math.cos(angle) * 25 };
});

export function ringLedOn(ring: VpotSnapshot | undefined, led: number): boolean {
  if (!ring?.value) return false;
  const { mode, value } = ring;
  switch (mode) {
    case 'single': return led === value;
    case 'boost_cut': return led >= Math.min(6, value) && led <= Math.max(6, value);
    case 'wrap': return led <= value;
    case 'spread': return Math.abs(led - 6) < value;
  }
}

export function Vpot({ strip, label, ring, disabled, turnOnly, send }: Props) {
  const gesture = useRef<{ id: number; anchor: number; turned: boolean } | null>(null);
  const [active, setActive] = useState(false);
  const press = () => { if (!turnOnly) send({ type: 'vpot_press', strip }); };
  const turn = (delta: number) => send({ type: 'vpot_turn', strip, delta });
  const axis = (event: Pointer) => event.clientX - event.clientY;

  useEffect(() => {
    if (disabled) {
      gesture.current = null;
      setActive(false);
    }
  }, [disabled]);

  function rotate(event: Pointer) {
    const active = gesture.current;
    if (disabled || active?.id !== event.pointerId) return;
    const steps = Math.trunc((axis(event) - active.anchor) / 6);
    if (steps === 0) return;
    active.anchor += steps * 6;
    active.turned = true;
    turn(Math.max(-15, Math.min(15, steps)));
  }

  return (
    <button
      type="button"
      class="vpot"
      data-active={active}
      disabled={disabled}
      aria-label={label}
      aria-description={turnOnly ? 'Use the arrow keys to turn.' : 'Use the arrow keys to turn. Press Space or Enter to push.'}
      title={turnOnly ? 'Drag to turn' : 'Drag to turn; tap to press'}
      onPointerDown={event => {
        if (event.button !== 0 || gesture.current) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        gesture.current = { id: event.pointerId, anchor: axis(event), turned: false };
        setActive(true);
      }}
      onPointerMove={rotate}
      onPointerUp={event => {
        if (gesture.current?.id !== event.pointerId) return;
        rotate(event);
        if (!disabled && !gesture.current.turned) press();
        gesture.current = null;
        setActive(false);
      }}
      onLostPointerCapture={event => {
        if (gesture.current?.id === event.pointerId) {
          gesture.current = null;
          setActive(false);
        }
      }}
      onClick={event => { if (event.detail === 0) press(); }}
      onKeyDown={event => {
        if (event.key === 'ArrowUp' || event.key === 'ArrowRight') {
          event.preventDefault();
          turn(1);
        } else if (event.key === 'ArrowDown' || event.key === 'ArrowLeft') {
          event.preventDefault();
          turn(-1);
        }
      }}
    >
      <svg viewBox="0 0 64 56" aria-hidden="true">
        <circle class="vpot-bezel" cx="32" cy="32" r="18" />
        <circle class="vpot-knob" cx="32" cy="32" r="14.5" />
        <circle class="vpot-cap" cx="32" cy="32" r="10" />
        {LEDS.map(({ cx, cy }, i) => (
          <circle key={i} class="vpot-led" data-lit={ringLedOn(ring, i + 1)} cx={cx} cy={cy} r="2.4" />
        ))}
        <circle class="vpot-led vpot-led-center" data-lit={ring?.center_led ?? false} cx="32" cy="52" r="2.5" />
      </svg>
    </button>
  );
}
