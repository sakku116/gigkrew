import { MASTER_FADER, parseServerEvent, serializeCommand } from './protocol';
import type { FaderSnapshot, MixerSnapshot, RigCommand } from './protocol';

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
  status: 'disconnected' | 'connecting' | 'connected';
  snapshot: MixerSnapshot | null;
  error: string | null;
}

type Listener = (state: RigState) => void;
type ScheduleFrame = (callback: () => void) => void;
const TOUCH_REFRESH_MS = 1_000;

export class RigConnection {
  private socket: SocketHandle | null = null;
  private generation = 0;
  private framePending = false;
  private touchTimer: ReturnType<typeof setInterval> | undefined;
  private readonly pending = new Map<number, number>();
  private readonly touched = new Map<number, FaderSnapshot>();
  private readonly listeners = new Set<Listener>();
  private state: RigState = { status: 'disconnected', snapshot: null, error: null };

  constructor(
    private readonly adapter: SocketAdapter,
    private readonly scheduleFrame: ScheduleFrame = callback => requestAnimationFrame(callback),
  ) {}

  connect(url: string): void {
    this.resetSocket();
    const generation = this.generation;
    this.update({ status: 'connecting', error: null, snapshot: null });
    try {
      this.socket = this.adapter.open(url, {
        open: () => {
          if (this.generation === generation) this.update({ status: 'connected' });
        },
        message: text => {
          if (this.generation === generation) this.receive(text);
        },
        close: error => {
          if (this.generation === generation) this.disconnect(error);
        },
      });
    } catch {
      this.disconnect('Could not open a Bridge connection');
    }
  }

  disconnect(error: string | null = null): void {
    this.resetSocket();
    this.update({ status: 'disconnected', error, snapshot: null });
  }

  send(command: RigCommand): void {
    if (this.state.status !== 'connected') return;
    if (command.type === 'fader_move') {
      const { fader, position } = command;
      const held = this.touched.get(fader);
      if (held) this.touched.set(fader, { ...held, position });
      this.pending.set(fader, position);
      if (!this.framePending) {
        this.framePending = true;
        const generation = this.generation;
        this.scheduleFrame(() => {
          if (generation !== this.generation) return;
          this.framePending = false;
          this.flushMoves();
          this.emit();
        });
      }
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
    const snapshot = event.snapshot;
    for (const [fader, held] of this.touched) {
      const level = this.level(snapshot, fader);
      if (level.position === held.position) this.touched.set(fader, level);
    }
    this.update({ snapshot, error: null });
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

  private view(): RigState {
    const { snapshot } = this.state;
    return snapshot && this.touched.size > 0
      ? { ...this.state, snapshot: this.withLevels(snapshot, this.touched) }
      : this.state;
  }

  private update(next: Partial<RigState>): void {
    this.state = { ...this.state, ...next };
    this.emit();
  }

  private emit(): void {
    const state = this.view();
    for (const listener of this.listeners) listener(state);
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
  }

  private write(command: RigCommand): void {
    try {
      this.socket?.send(serializeCommand(command));
    } catch {
      this.disconnect('Connection to the Bridge was lost');
    }
  }

  private resetSocket(): void {
    this.generation++;
    const socket = this.socket;
    this.socket = null;
    socket?.close();
    this.pending.clear();
    this.framePending = false;
    this.touched.clear();
    this.syncTouchTimer();
  }
}
