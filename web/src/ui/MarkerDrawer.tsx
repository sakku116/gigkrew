import { STRIP_COUNT } from '../protocol';
import type { MixerSnapshot, RigCommand } from '../protocol';

interface Props {
  snapshot: MixerSnapshot | null;
  disabled: boolean;
  send(command: RigCommand): void;
}

export function MarkerDrawer({ snapshot, disabled, send }: Props) {
  const markerModeActive = snapshot !== null && snapshot.transport.marker_mode !== 'off';
  return (
    <section class="marker-drawer" aria-label="Setlist Markers">
      <div class="marker-nav">
        <button
          type="button"
          class="marker-step"
          disabled={disabled}
          onClick={() => send({ type: 'button', button: { kind: 'marker_prev' } })}
        >{'\u25c0'} Prev Song</button>
        <button
          type="button"
          class="marker-step"
          disabled={disabled}
          onClick={() => send({ type: 'button', button: { kind: 'marker_next' } })}
        >Next Song {'\u25b6'}</button>
      </div>
      {!markerModeActive && <p class="marker-hint">Enable Markers in Transport to activate jump pads.</p>}
      <div class="marker-grid" role="group" aria-label="Marker Jump">
        {Array.from({ length: STRIP_COUNT }, (_, strip) => {
          const cell = snapshot?.strips[strip];
          const label = markerModeActive ? (cell?.scribble_top.trim() || `Marker ${strip + 1}`) : `M${strip + 1}`;
          const sub = markerModeActive ? cell?.scribble_bottom.trim() : '';
          const led = markerModeActive && cell ? cell.select : 'off';
          return (
            <button
              key={strip}
              type="button"
              class="led marker-jump"
              data-led={led}
              disabled={disabled || !markerModeActive}
              aria-pressed={markerModeActive && cell?.select === 'on'}
              onClick={() => send({ type: 'button', button: { kind: 'select', strip } })}
            >
              <span>{label}</span>
              {sub && <small>{sub}</small>}
            </button>
          );
        })}
      </div>
    </section>
  );
}
