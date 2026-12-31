import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { FADER_MAX } from '../protocol';
import type { FaderSnapshot, RigCommand } from '../protocol';

interface Props {
  fader: number;
  label: string;
  level?: FaderSnapshot;
  valueText?: string;
  disabled: boolean;
  send(command: RigCommand): void;
}

type Pointer = JSX.TargetedPointerEvent<HTMLDivElement>;

export function Fader({ fader, label, level, valueText, disabled, send }: Props) {
  const gesture = useRef<{ id: number; offset: number } | null>(null);
  const travel = useRef<HTMLDivElement>(null);
  const cap = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [active, setActive] = useState(false);
  const position = level?.position ?? 0;
  const db = !level ? '--' : level.db_tenths === null ? '\u2212\u221e'
    : `${level.db_tenths > 0 ? '+' : ''}${(level.db_tenths / 10).toFixed(1)}`;
  const percent = position / FADER_MAX * 100;

  useEffect(() => {
    if (!disabled || !gesture.current) return;
    const { id } = gesture.current;
    gesture.current = null;
    setActive(false);
    send({ type: 'fader_touch', fader, touched: false });
    if (cap.current?.hasPointerCapture(id)) cap.current.releasePointerCapture(id);
  }, [disabled]);
  useEffect(() => () => {
    if (gesture.current) send({ type: 'fader_touch', fader, touched: false });
  }, [fader, send]);

  function move(next: number) {
    send({ type: 'fader_move', fader, position: Math.round(Math.max(0, Math.min(FADER_MAX, next))) });
  }

  function onPointerDown(event: Pointer) {
    if (disabled || event.button !== 0 || gesture.current || !travel.current) return;
    const bounds = travel.current.getBoundingClientRect();
    const offset = event.clientY - (bounds.bottom - bounds.height * position / FADER_MAX);
    event.preventDefault();
    event.stopPropagation();
    input.current?.focus({ preventScroll: true });
    event.currentTarget.setPointerCapture(event.pointerId);
    gesture.current = { id: event.pointerId, offset };
    setActive(true);
    send({ type: 'fader_touch', fader, touched: true });
  }

  function onPointerMove(event: Pointer) {
    const active = gesture.current;
    if (!active || active.id !== event.pointerId || !travel.current) return;
    const bounds = travel.current.getBoundingClientRect();
    if (bounds.height > 0) move((bounds.bottom + active.offset - event.clientY) / bounds.height * FADER_MAX);
  }

  function finish(event: Pointer) {
    if (gesture.current?.id !== event.pointerId) return;
    gesture.current = null;
    setActive(false);
    send({ type: 'fader_touch', fader, touched: false });
  }

  function onKeyDown(event: JSX.TargetedKeyboardEvent<HTMLInputElement>) {
    const delta = { ArrowUp: 164, ArrowRight: 164, ArrowDown: -164, ArrowLeft: -164,
      PageUp: 1638, PageDown: -1638 }[event.key];
    if (typeof delta !== 'number') return;
    event.preventDefault();
    move(position + delta);
  }

  return (
    <div class="fader">
      <div class="fader-control" data-active={active}>
        <div class="fader-travel" ref={travel} style={{ '--level': `${percent}%` }}>
          <div class="fader-slot" aria-hidden="true" />
          <div class="fader-ticks" aria-hidden="true" />
          {valueText === undefined && <div class="fader-unity" aria-hidden="true" />}
          <div
            ref={cap}
            class="fader-cap"
            data-disabled={disabled}
            aria-hidden="true"
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={finish}
            onPointerCancel={finish}
            onLostPointerCapture={finish}
          />
        </div>
        <input
          ref={input}
          type="range"
          min={0}
          max={FADER_MAX}
          value={position}
          disabled={disabled}
          aria-label={label}
          aria-valuetext={valueText ?? `${db} dB`}
          aria-orientation="vertical"
          onKeyDown={onKeyDown}
          onInput={() => {}}
        />
      </div>
      <div class="fader-readout" data-active={active} aria-hidden="true">
        {valueText ?? <>{db}<span> dB</span></>}
      </div>
    </div>
  );
}
