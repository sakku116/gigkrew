import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { BrowserSocketAdapter, RigConnection } from './connection';
import type { RigState } from './connection';
import type { RigCommand } from './protocol';
import { DetailOverlay } from './ui/DetailOverlay';
import { MarkerDrawer } from './ui/MarkerDrawer';
import { MixerDeck } from './ui/MixerDeck';
import { ChevronIcon, ReaperDeck, useReaperLayout } from './ui/ReaperDeck';
import { TopBar } from './ui/TopBar';
import { TrackInspector } from './ui/TrackInspector';
import { SetupModal, getMidiStatus } from './ui/SetupModal';
import type { MidiStatus } from './ui/SetupModal';
import './style.css';

const pageUrl = new URL(location.href);
const token = pageUrl.searchParams.get('token');
if (token) {
  pageUrl.searchParams.delete('token');
  history.replaceState(history.state, '', pageUrl.href);
}
const rig = new RigConnection(new BrowserSocketAdapter(), undefined, { fetch, storage: sessionStorage, token });
const request = (path: string, init?: RequestInit) => rig.request(path, init);
const socketUrl = new URL('/ws', location.href);
socketUrl.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
const reconnect = () => rig.connect(socketUrl.href);
const send = (command: RigCommand) => rig.send(command);

function Surface() {
  const [state, setState] = useState<RigState>({ status: 'connecting', snapshot: null, error: null });
  const [midi, setMidi] = useState<MidiStatus | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [topOpen, setTopOpen] = useState(false);
  const [markersOpen, setMarkersOpen] = useState(false);
  const [panelOpen, setPanelOpen] = useState(false);
  const [inspectedTrack, setInspectedTrack] = useState<number | null>(null);
  const [locked, setLocked] = useState(false);
  const [pin, setPin] = useState('');
  const [loginError, setLoginError] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const layout = useReaperLayout();
  const { snapshot } = state;
  const reaperSnapshot = state.reaperSnapshot ?? null;
  const isReaper = reaperSnapshot !== null;
  const mobileReaper = isReaper && layout !== 'desktop';
  const detailMode = isReaper || !snapshot ? null : snapshot.assign_mode.plugin !== 'off' ? 'plugin'
    : snapshot.assign_mode.send !== 'off' ? 'send' : null;
  useEffect(() => {
    if (!detailMode) setPanelOpen(false);
  }, [detailMode]);
  useEffect(() => {
    if (!isReaper) setInspectedTrack(null);
    if (!mobileReaper) setTopOpen(false);
  }, [isReaper, mobileReaper]);
  const markerLed = snapshot?.transport.marker_mode ?? 'off';
  const prevMarkerLed = useRef(markerLed);
  useEffect(() => {
    if (prevMarkerLed.current !== markerLed) {
      prevMarkerLed.current = markerLed;
      setMarkersOpen(markerLed !== 'off');
    }
  }, [markerLed]);
  useEffect(() => {
    if (state.status !== 'connected') return;
    const refresh = () => { void getMidiStatus(request).then(setMidi).catch(() => setMidi(null)); };
    refresh();
    const timer = window.setInterval(refresh, 5000);
    return () => window.clearInterval(timer);
  }, [state.status, state.snapshot?.mode, isReaper]);
  useEffect(() => {
    const unsubscribe = rig.subscribe(setState);
    reconnect();
    return () => {
      unsubscribe();
      rig.disconnect();
    };
  }, []);
  const disabled = state.status !== 'connected' || (!isReaper && snapshot === null);
  const midiLabel = isReaper || midi?.mode === 'reaper'
    ? 'REAPER'
    : midi?.mode === 'demo' ? 'DEMO' : midi?.connected ? 'LIVE' : 'NO MIDI';
  const inspectedInfo = isReaper && inspectedTrack !== null
    ? inspectedTrack === 0
      ? { track: 0, name: 'Master', color: null, sendCount: 0, trackState: null, masterState: reaperSnapshot.master }
      : (() => {
          const found = reaperSnapshot.tracks.find(t => t.index === inspectedTrack);
          return found
            ? {
                track: found.index,
                name: found.name.trim() || `Track ${found.index}`,
                color: found.color,
                sendCount: found.send_count,
                trackState: found,
                masterState: null,
              }
            : null;
        })()
    : null;
  const topBarNode = (
    <TopBar
      state={state}
      disabled={disabled}
      reconnect={reconnect}
      send={send}
      midiLabel={midiLabel}
      openSetup={() => { setTopOpen(false); setSetupOpen(true); }}
      markersOpen={markersOpen}
      toggleMarkers={() => setMarkersOpen(open => !open)}
      detailMode={detailMode}
      panelOpen={panelOpen && !!detailMode}
      togglePanel={() => setPanelOpen(open => !open)}
      locked={locked}
      toggleLock={() => setLocked(value => !value)}
      onClose={mobileReaper ? () => setTopOpen(false) : undefined}
    />
  );
  return (
    <div class="surface" data-locked={locked} data-mobile-reaper={mobileReaper || undefined}>
      {mobileReaper ? (
        <>
          {layout === 'phone-portrait' ? (
            <header class="mobile-portrait-header">
              <div class="mobile-portrait-brand">
                <span class="mobile-portrait-badge" aria-hidden="true">GK</span>
                <strong>GigKrew</strong>
                {reaperSnapshot && (
                  <span class="mobile-portrait-meta">
                    {reaperSnapshot.tracks.length} tracks
                  </span>
                )}
              </div>
              <button
                type="button"
                class="app-fab app-fab-inline"
                data-open={topOpen || undefined}
                data-playing={reaperSnapshot?.transport.playing || undefined}
                aria-expanded={topOpen}
                aria-label={topOpen ? 'Hide app top panel' : 'Show app top panel'}
                onClick={() => setTopOpen(open => !open)}
              >
                <span class="app-fab-dot" aria-hidden="true" />
                <span>GK</span>
                <ChevronIcon direction={topOpen ? 'up' : 'down'} />
              </button>
            </header>
          ) : !topOpen && (
            <button
              type="button"
              class="app-fab"
              data-playing={reaperSnapshot?.transport.playing || undefined}
              aria-expanded={false}
              aria-label="Show app top panel"
              onClick={() => setTopOpen(true)}
            >
              <span class="app-fab-dot" aria-hidden="true" />
              <span>GK</span>
              <ChevronIcon direction="down" />
            </button>
          )}
          {topOpen && (
            <div class="top-overlay" onClick={() => setTopOpen(false)}>
              <div class="top-overlay-sheet" onClick={event => event.stopPropagation()}>
                {topBarNode}
              </div>
              <button
                type="button"
                class="top-overlay-collapse"
                aria-expanded={true}
                aria-label="Hide app top panel"
                onClick={event => {
                  event.stopPropagation();
                  setTopOpen(false);
                }}
              >
                <span class="app-fab-dot" aria-hidden="true" />
                <span>GK</span>
                <ChevronIcon direction="up" />
              </button>
            </div>
          )}
        </>
      ) : topBarNode}
      {!isReaper && markersOpen && (
        <MarkerDrawer
          snapshot={snapshot}
          reaperSnapshot={reaperSnapshot}
          disabled={disabled || locked}
          send={send}
        />
      )}
      {setupOpen && state.status !== 'auth_required' && (
        <SetupModal status={midi} update={setMidi} close={() => setSetupOpen(false)} request={request} locked={locked} />
      )}
      {inspectedInfo && reaperSnapshot && state.status !== 'auth_required' && (
        <TrackInspector
          track={inspectedInfo.track}
          name={inspectedInfo.name}
          color={inspectedInfo.color}
          sendCount={inspectedInfo.sendCount}
          fxBridgeReady={reaperSnapshot.fx_bridge_ready}
          locked={locked}
          disabled={disabled}
          trackState={inspectedInfo.trackState}
          masterState={inspectedInfo.masterState}
          showQuickControls={layout === 'phone-landscape'}
          send={send}
          request={request}
          close={() => setInspectedTrack(null)}
        />
      )}
      {state.status === 'auth_required' && (
        <div class="setup-backdrop">
          <form
            class="setup-modal access-gate"
            role="dialog"
            aria-modal="true"
            aria-labelledby="access-gate-title"
            onSubmit={event => {
              event.preventDefault();
              if (submitting) return;
              setSubmitting(true);
              setLoginError('');
              void rig.login(pin)
                .then(ok => {
                  if (!ok) setLoginError('Incorrect PIN. Check the Bridge terminal and try again.');
                })
                .catch(() => setLoginError('Could not reach the Bridge. Verify Wi-Fi connection.'))
                .finally(() => setSubmitting(false));
            }}
          >
            <div class="access-gate-brand" translate={false}>
              <span aria-hidden="true">GK</span>
              <div>
                <h2 id="access-gate-title">Access Gate</h2>
                <small>GigKrew Surface</small>
              </div>
            </div>
            <p id="access-gate-hint" class="setup-copy">Enter the 4-digit PIN shown on the Bridge.</p>
            <label htmlFor="access-gate-pin">
              Bridge PIN
              <input
                id="access-gate-pin"
                name="pin"
                class="pin-input"
                required
                inputMode="numeric"
                autoComplete="one-time-code"
                spellcheck={false}
                pattern="[0-9]{4}"
                maxLength={4}
                placeholder="0000"
                value={pin}
                aria-invalid={loginError ? true : undefined}
                aria-describedby={loginError ? 'access-gate-error' : 'access-gate-hint'}
                onInput={event => {
                  setPin(event.currentTarget.value);
                  if (loginError) setLoginError('');
                }}
              />
            </label>
            {loginError && <p id="access-gate-error" class="setup-alert" role="alert">{loginError}</p>}
            <button type="submit" class="setup-primary access-gate-submit" disabled={submitting}>
              {submitting ? 'Connecting\u2026' : 'Connect to Rig'}
            </button>
          </form>
        </div>
      )}
      {state.error && <div class="connection-error" role="alert">{state.error}</div>}
      {isReaper && reaperSnapshot ? (
        <ReaperDeck
          snapshot={reaperSnapshot}
          disabled={disabled}
          locked={locked}
          layout={layout}
          send={send}
          openInspector={setInspectedTrack}
        />
      ) : panelOpen && snapshot && detailMode
        ? <DetailOverlay key={detailMode} mode={detailMode} snapshot={snapshot} disabled={disabled || locked} send={send} />
        : <MixerDeck snapshot={snapshot} disabled={disabled} locked={locked} send={send} />}
    </div>
  );
}

render(<Surface />, document.getElementById('app')!);
