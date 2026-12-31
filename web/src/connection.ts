import { MASTER_FADER, parseServerEvent, reaperNormToDbTenths, serializeCommand } from './protocol';
import type { BridgeMode, FaderSnapshot, MixerSnapshot, ReaperSnapshot, RigCommand } from './protocol';

export interface SocketHandlers {
  open(): void;
  message(text: string): void;
  close(error?: string): void;
}

export interface SocketHandle {
  send(text: string): void;
  close(): void;
}

export interface SocketAdapter {
  // Handlers are notified after open returns, just like a browser WebSocket.
  open(url: string, handlers: SocketHandlers): SocketHandle;
}

export class BrowserSocketAdapter implements SocketAdapter {
  open(url: string, handlers: SocketHandlers): SocketHandle {
    const socket = new WebSocket(url);
    socket.addEventListener('open', handlers.open);
    socket.addEventListener('message', event => {
      if (typeof event.data === 'string') handlers.message(event.data);
    });
    socket.addEventListener('error', () => handlers.close('Could not reach the Bridge'));
    socket.addEventListener('close', () => handlers.close());
    return {
      send(text) {
        if (socket.readyState !== WebSocket.OPEN) throw new Error('Socket is not open');
        socket.send(text);
      },
      close: () => socket.close(),
    };
  }
}

export interface RigState {
  status: 'disconnected' | 'connecting' | 'connected' | 'reconnecting' | 'auth_required';
  snapshot: MixerSnapshot | null;
  reaperSnapshot?: ReaperSnapshot | null;
  error: string | null;
}

type Listener = (state: RigState) => void;
type ScheduleFrame = (callback: () => void) => void;
const TOUCH_REFRESH_MS = 1_000;

export interface ConnectionOptions {
  fetch?: typeof fetch;
  storage?: Storage;
  schedule?: (callback: () => void, delay: number) => ReturnType<typeof setTimeout>;
  cancel?: (timer: ReturnType<typeof setTimeout>) => void;
  token?: string | null;
}

export class RigConnection {
  private socket: SocketHandle | null = null;
  private generation = 0;
  private framePending = false;
  private touchTimer: ReturnType<typeof setInterval> | undefined;
  private readonly pending = new Map<number, number>();
  private readonly touched = new Map<number, FaderSnapshot>();
  private readonly reaperVolPending = new Map<number, number>();
  private readonly reaperVolTouched = new Map<number, number>();
  private readonly reaperPanPending = new Map<number, number>();
  private readonly reaperPanTouched = new Map<number, number>();
  private readonly listeners = new Set<Listener>();
  private state: RigState = { status: 'disconnected', snapshot: null, error: null };
  private url = '';
  private token: string | null;
  private retry = 0;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private stopped = true;

  constructor(
    private readonly adapter: SocketAdapter,
    private readonly scheduleFrame: ScheduleFrame = callback => requestAnimationFrame(callback),
    private readonly options: ConnectionOptions = {},
  ) {
    this.token = options.token ?? options.storage?.getItem('gigkrew_token') ?? null;
    if (options.token) options.storage?.setItem('gigkrew_token', options.token);
  }

  get reaperSnapshot(): ReaperSnapshot | null {
    return this.view().reaperSnapshot ?? null;
  }

  get mode(): BridgeMode | null {
    const current = this.state;
    return current.reaperSnapshot ? 'reaper' : (current.snapshot?.mode ?? null);
  }

  connect(url: string): void {
    this.url = url;
    this.stopped = false;
    this.retry = 0;
    this.attempt(false);
  }

  private attempt(reconnecting: boolean): void {
    this.clearRetry();
    this.resetSocket();
    const generation = this.generation;
    this.update({ status: reconnecting ? 'reconnecting' : 'connecting', error: null, snapshot: null, reaperSnapshot: undefined });
    if (this.options.fetch) {
      void this.checkAuth(generation);
    } else {
      this.openSocket(generation);
    }
  }

  private async checkAuth(generation: number): Promise<void> {
    try {
      const fetchFn = this.options.fetch!;
      const response = await fetchFn('/api/auth/status', { headers: this.authHeaders() });
      if (this.generation !== generation || this.stopped) return;
      if (response.status === 401) { this.requireAuth(); return; }
      if (!response.ok) throw new Error('Auth status unavailable');
      const status = await response.json() as { auth_required: boolean; authenticated: boolean };
      if (this.generation !== generation || this.stopped) return;
      if (status.auth_required && !status.authenticated) { this.requireAuth(); return; }
      this.openSocket(generation);
    } catch {
      if (this.generation === generation && !this.stopped) this.scheduleReconnect();
    }
  }

  private openSocket(generation: number): void {
    const url = new URL(this.url);
    if (this.token) url.searchParams.set('token', this.token);
    try {
      this.socket = this.adapter.open(url.href, {
        open: () => {
          if (this.generation === generation) { this.retry = 0; this.update({ status: 'connected' }); }
        },
        message: text => {
          if (this.generation === generation) this.receive(text);
        },
        close: error => {
          if (this.generation === generation && !this.stopped) this.scheduleReconnect(error);
        },
      });
    } catch {
      this.scheduleReconnect('Could not open a Bridge connection');
    }
  }

  private scheduleReconnect(error: string | null = null): void {
    this.resetSocket();
    this.update({ status: 'reconnecting', error, snapshot: null, reaperSnapshot: undefined });
    const delay = Math.min(500 * 2 ** this.retry++, 5000);
    const schedule = this.options.schedule ?? setTimeout;
    this.retryTimer = schedule(() => this.attempt(true), delay);
  }

  private clearRetry(): void {
    const cancel = this.options.cancel ?? clearTimeout;
    if (this.retryTimer !== undefined) cancel(this.retryTimer);
    this.retryTimer = undefined;
  }

  private requireAuth(): void {
    this.token = null;
    this.options.storage?.removeItem('gigkrew_token');
    this.clearRetry();
    this.resetSocket();
    this.update({ status: 'auth_required', snapshot: null, reaperSnapshot: undefined, error: null });
  }

  private authHeaders(): Record<string, string> {
    return this.token ? { Authorization: `Bearer ${this.token}` } : {};
  }

  async request(path: string, init: RequestInit = {}): Promise<Response> {
    const headers = new Headers(init.headers);
    if (this.token) headers.set('Authorization', `Bearer ${this.token}`);
    const generation = this.generation;
    const fetchFn = this.options.fetch ?? fetch;
    const response = await fetchFn(path, { ...init, headers });
    if (response.status === 401 && generation === this.generation && !this.stopped) this.requireAuth();
    return response;
  }

  async login(pin: string): Promise<boolean> {
    const fetchFn = this.options.fetch ?? fetch;
    const response = await fetchFn('/api/auth/login', {
      method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ pin }),
    });
    if (!response.ok) return false;
    const result = await response.json() as { token: string };
    this.token = result.token;
    this.options.storage?.setItem('gigkrew_token', result.token);
    this.stopped = false;
    this.retry = 0;
    this.attempt(false);
    return true;
  }

  disconnect(error: string | null = null): void {
    this.stopped = true;
    this.clearRetry();
    this.resetSocket();
    this.update({ status: 'disconnected', error, snapshot: null, reaperSnapshot: undefined });
  }

  send(command: RigCommand): void {
    if (this.state.status !== 'connected') return;
    if (command.type === 'reaper') {
      const { action } = command;
      if (action.type === 'set_volume' && !action.touch_end) {
        this.reaperVolTouched.set(action.track, action.volume_norm);
        this.reaperVolPending.set(action.track, action.volume_norm);
        this.scheduleFlush();
        this.emit();
        return;
      }
      if (action.type === 'set_pan' && !action.touch_end) {
        this.reaperPanTouched.set(action.track, action.pan);
        this.reaperPanPending.set(action.track, action.pan);
        this.scheduleFlush();
        this.emit();
        return;
      }
      if (action.type === 'set_volume' && action.touch_end) {
        this.reaperVolPending.delete(action.track);
        this.reaperVolTouched.delete(action.track);
        if (this.state.reaperSnapshot) {
          this.state = {
            ...this.state,
            reaperSnapshot: this.withReaperOverrides(
              this.state.reaperSnapshot,
              new Map([[action.track, action.volume_norm]]),
              new Map(),
            ),
          };
        }
      } else if (action.type === 'set_pan' && action.touch_end) {
        this.reaperPanPending.delete(action.track);
        this.reaperPanTouched.delete(action.track);
        if (this.state.reaperSnapshot) {
          this.state = {
            ...this.state,
            reaperSnapshot: this.withReaperOverrides(
              this.state.reaperSnapshot,
              new Map(),
              new Map([[action.track, action.pan]]),
            ),
          };
        }
      }
      this.flushMoves();
      if (this.state.status !== 'connected') return;
      this.write(command);
      this.emit();
      return;
    }
    if (command.type === 'fader_move') {
      const { fader, position } = command;
      const held = this.touched.get(fader);
      if (held) this.touched.set(fader, { ...held, position });
      this.pending.set(fader, position);
      this.scheduleFlush();
      return;
    }

    // A release or navigation command must follow any in-flight moves on the old target.
    this.flushMoves();
    if (this.state.status !== 'connected') return;
    if (command.type === 'fader_touch') {
      const { fader, touched } = command;
      const snapshot = this.state.snapshot;
      const held = this.touched.get(fader);
      if (touched && !held && snapshot) {
        this.touched.set(fader, this.level(snapshot, fader));
      } else if (!touched && held && snapshot) {
        this.state = { ...this.state, snapshot: this.withLevels(snapshot, new Map([[fader, held]])) };
        this.touched.delete(fader);
      }
      this.syncTouchTimer();
    }
    this.write(command);
    this.emit();
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    listener(this.view());
    return () => this.listeners.delete(listener);
  }

  private receive(text: string): void {
    const event = parseServerEvent(text);
    if (!event) {
      this.update({ error: 'Unexpected message from the Bridge' });
      return;
    }
    if (event.type === 'error') {
      this.update({ error: event.message });
      return;
    }
    if (event.type === 'meters') {
      const { snapshot } = this.state;
      if (snapshot) {
        const strips = snapshot.strips.map((strip, index) => ({ ...strip, meter: event.meters[index] }));
        this.update({ snapshot: { ...snapshot, strips } });
      }
      return;
    }
    if (event.type === 'reaper_snapshot') {
      this.pending.clear();
      this.touched.clear();
      this.syncTouchTimer();
      this.update({ snapshot: null, reaperSnapshot: event.snapshot, error: null });
      return;
    }
    this.reaperVolPending.clear();
    this.reaperVolTouched.clear();
    this.reaperPanPending.clear();
    this.reaperPanTouched.clear();
    const snapshot = event.snapshot;
    for (const [fader, held] of this.touched) {
      const level = this.level(snapshot, fader);
      if (level.position === held.position) this.touched.set(fader, level);
    }
    this.update({ snapshot, reaperSnapshot: undefined, error: null });
  }

  private level(snapshot: MixerSnapshot, fader: number): FaderSnapshot {
    return fader === MASTER_FADER ? snapshot.master : snapshot.strips[fader].fader;
  }

  private withLevels(snapshot: MixerSnapshot, levels: ReadonlyMap<number, FaderSnapshot>): MixerSnapshot {
    return {
      ...snapshot,
      master: levels.get(MASTER_FADER) ?? snapshot.master,
      strips: snapshot.strips.map((strip, index) => {
        const fader = levels.get(index);
        return fader ? { ...strip, fader } : strip;
      }),
    };
  }

  private withReaperOverrides(
    snapshot: ReaperSnapshot,
    vols: ReadonlyMap<number, number>,
    pans: ReadonlyMap<number, number>,
  ): ReaperSnapshot {
    const masterVol = vols.get(0);
    const masterPan = pans.get(0);
    const master = masterVol !== undefined || masterPan !== undefined
      ? {
          ...snapshot.master,
          ...(masterVol !== undefined ? { volume_norm: masterVol, db_tenths: reaperNormToDbTenths(masterVol) } : {}),
          ...(masterPan !== undefined ? { pan: masterPan } : {}),
        }
      : snapshot.master;
    const tracks = snapshot.tracks.map(track => {
      const vol = vols.get(track.index);
      const pan = pans.get(track.index);
      if (vol === undefined && pan === undefined) return track;
      return {
        ...track,
        ...(vol !== undefined ? { volume_norm: vol, db_tenths: reaperNormToDbTenths(vol) } : {}),
        ...(pan !== undefined ? { pan } : {}),
      };
    });
    return { ...snapshot, master, tracks };
  }

  private view(): RigState {
    const { snapshot, reaperSnapshot } = this.state;
    if (reaperSnapshot && (this.reaperVolTouched.size > 0 || this.reaperPanTouched.size > 0)) {
      return {
        ...this.state,
        reaperSnapshot: this.withReaperOverrides(reaperSnapshot, this.reaperVolTouched, this.reaperPanTouched),
      };
    }
    return snapshot && this.touched.size > 0
      ? { ...this.state, snapshot: this.withLevels(snapshot, this.touched) }
      : this.state;
  }

  private update(next: Partial<RigState>): void {
    const merged: RigState = { ...this.state, ...next };
    if (merged.reaperSnapshot === undefined) delete merged.reaperSnapshot;
    this.state = merged;
    this.emit();
  }

  private emit(): void {
    const state = this.view();
    for (const listener of this.listeners) listener(state);
  }

  private scheduleFlush(): void {
    if (this.framePending) return;
    this.framePending = true;
    const generation = this.generation;
    this.scheduleFrame(() => {
      if (generation !== this.generation) return;
      this.framePending = false;
      this.flushMoves();
      this.emit();
    });
  }

  private syncTouchTimer(): void {
    if (this.touched.size === 0) {
      clearInterval(this.touchTimer);
      this.touchTimer = undefined;
    } else {
      // A held finger can stop moving without releasing the Bridge's Fader Touch lease.
      this.touchTimer ??= setInterval(() => {
        for (const fader of this.touched.keys()) this.write({ type: 'fader_touch', fader, touched: true });
      }, TOUCH_REFRESH_MS);
    }
  }

  private flushMoves(): void {
    for (const [fader, position] of this.pending) this.write({ type: 'fader_move', fader, position });
    this.pending.clear();
    for (const [track, volume_norm] of this.reaperVolPending) {
      this.write({ type: 'reaper', action: { type: 'set_volume', track, volume_norm, touch_end: false } });
    }
    this.reaperVolPending.clear();
    for (const [track, pan] of this.reaperPanPending) {
      this.write({ type: 'reaper', action: { type: 'set_pan', track, pan, touch_end: false } });
    }
    this.reaperPanPending.clear();
  }

  private write(command: RigCommand): void {
    try {
      this.socket?.send(serializeCommand(command));
    } catch {
      if (!this.stopped) this.scheduleReconnect('Connection to the Bridge was lost');
    }
  }

  private resetSocket(): void {
    this.generation++;
    const socket = this.socket;
    this.socket = null;
    socket?.close();
    this.pending.clear();
    this.reaperVolPending.clear();
    this.reaperVolTouched.clear();
    this.reaperPanPending.clear();
    this.reaperPanTouched.clear();
    this.framePending = false;
    this.touched.clear();
    this.syncTouchTimer();
  }
}
