import { STRIP_COUNT } from '../protocol';
import type { MixerSnapshot, ReaperSnapshot, RigCommand } from '../protocol';

interface Props {
  snapshot: MixerSnapshot | null;
  reaperSnapshot?: ReaperSnapshot | null;
  disabled: boolean;
  send(command: RigCommand): void;
}

function formatMarkerTime(seconds: number): string {
  const safe = Number.isFinite(seconds) && seconds >= 0 ? seconds : 0;
  const mins = Math.floor(safe / 60);
  const secs = safe - mins * 60;
  return `${mins}:${secs.toFixed(1).padStart(4, '0')}`;
}

export function MarkerDrawer({ snapshot, reaperSnapshot, disabled, send }: Props) {
  if (reaperSnapshot) {
    return (
      <section class="marker-drawer reaper-marker-drawer" aria-label="REAPER Project Markers">
        <div class="marker-nav">
          <button
            type="button"
            class="marker-step"
            disabled={disabled}
            onClick={() => send({ type: 'reaper', action: { type: 'transport', command: 'prev_marker' } })}
          >{'\u25c0'} Prev Marker</button>
          <button
            type="button"
            class="marker-step"
            disabled={disabled}
            onClick={() => send({ type: 'reaper', action: { type: 'transport', command: 'next_marker' } })}
          >Next Marker {'\u25b6'}</button>
        </div>
        {reaperSnapshot.markers.length === 0 ? (
          <p class="marker-hint">No markers in current REAPER project.</p>
        ) : (
          <div class="reaper-marker-grid" role="group" aria-label="REAPER Marker Jump">
            {reaperSnapshot.markers.map(marker => (
              <button
                key={marker.id}
                type="button"
                class="marker-jump reaper-marker-jump"
                disabled={disabled}
                title={`${marker.name || `Marker ${marker.id}`} (${formatMarkerTime(marker.position)})`}
                onClick={() => send({ type: 'reaper', action: { type: 'jump_marker', id: marker.id } })}
              >
                <span class="reaper-marker-head">
                  {marker.color && <span class="reaper-marker-dot" style={{ backgroundColor: marker.color }} aria-hidden="true" />}
                  <span class="reaper-marker-name">{marker.name.trim() || `Marker ${marker.id}`}</span>
                </span>
                <small>#{marker.id} | {formatMarkerTime(marker.position)}</small>
              </button>
            ))}
          </div>
        )}
      </section>
    );
  }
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
