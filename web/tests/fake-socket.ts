import type { SocketAdapter, SocketHandle, SocketHandlers } from '../src/connection';

export class FakeSocketAdapter implements SocketAdapter {
  readonly connections: { url: string; handlers: SocketHandlers; closed: boolean; sent: string[] }[] = [];

  open(url: string, handlers: SocketHandlers): SocketHandle {
    const connection = { url, handlers, closed: false, sent: [] as string[] };
    this.connections.push(connection);
    return {
      send: text => connection.sent.push(text),
      close: () => { connection.closed = true; },
    };
  }

  get latest() {
    return this.connections[this.connections.length - 1];
  }
}
