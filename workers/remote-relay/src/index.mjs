/**
 * Zero-Knowledge E2EE Relay Worker for Noyce Remote Companion.
 * Forwards sealed ciphertext frames between paired desktop and mobile peers.
 * Never inspects or stores message content.
 * Also keeps bot leases (which one computer runs a chat bot), keyed by a token HMAC.
 */
import { applyLease, LEASE_PATH, MAX_BODY } from '../fly/lease.mjs';

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (url.pathname === '/health') {
      return new Response(JSON.stringify({ ok: true, service: 'noyce-relay' }), {
        headers: { 'Content-Type': 'application/json' },
      });
    }

    const lease = url.pathname.match(LEASE_PATH);
    if (lease) {
      if (request.method !== 'POST') return new Response('Method Not Allowed', { status: 405 });
      const text = await request.text();
      if (text.length > MAX_BODY) return new Response('Too Large', { status: 413 });
      const box = env.BOT_LEASE.get(env.BOT_LEASE.idFromName(lease[1]));
      return box.fetch(new Request('https://lease/', { method: 'POST', body: text }));
    }

    // Match route: /relay/:roomId
    const match = url.pathname.match(/^\/relay\/([a-zA-Z0-9_-]{16,128})$/);
    if (!match) {
      return new Response('Not Found', { status: 404 });
    }

    if (request.headers.get('Upgrade')?.toLowerCase() !== 'websocket') {
      return new Response('Expected WebSocket upgrade', { status: 426 });
    }

    const roomId = match[1];
    const id = env.RELAY_ROOM.idFromName(roomId);
    const room = env.RELAY_ROOM.get(id);
    return room.fetch(request);
  },
};

/** Who may come back at once and who may stay is the same as in `../fly/server.mjs`: see `id` and `stays` there. */
export class RelayRoom {
  peers = new Map();
  /** What a peer said about itself, and how many phones a staying desktop has not let go of yet. */
  about = new WeakMap();

  leave(ws) {
    if (!this.peers.delete(ws)) return;
    for (const peer of this.peers.keys()) {
      const it = this.about.get(peer);
      if (it.stays) {
        it.settling += 1;
        try { peer.send('left'); } catch { /* Closing. */ }
        continue;
      }
      this.peers.delete(peer);
      try { peer.close(1000, 'Peer disconnected'); } catch { /* Already closed. */ }
    }
  }

  async fetch(request) {
    const url = new URL(request.url);
    const role = url.searchParams.get('role');
    if (role !== 'desktop' && role !== 'phone') return new Response('Invalid role', { status: 400 });
    const about = { id: url.searchParams.get('id'), stays: role === 'desktop' && url.searchParams.get('stays') === '1', settling: 0 };
    for (const [old, was] of this.peers) {
      if (role !== 'phone' || was !== role || !about.id || this.about.get(old).id !== about.id) continue;
      this.leave(old);
      try { old.close(1000, 'Replaced'); } catch { /* Already closed. */ }
    }
    if (this.peers.size >= 2 || [...this.peers.values()].includes(role)) {
      return new Response('Room full', { status: 409 });
    }

    // WebSocket pairing
    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];

    server.accept();
    this.peers.set(server, role);
    this.about.set(server, about);

    server.addEventListener('message', (event) => {
      if (about.stays && typeof event.data === 'string') {
        about.settling = Math.max(0, about.settling - 1);
        return;
      }
      const size = event.data instanceof ArrayBuffer ? event.data.byteLength : -1;
      if (size < 1 || size > 65536) {
        server.close(1009, 'Frame too large');
        cleanup();
        return;
      }
      if (about.settling || !this.peers.has(server)) return;
      // Forward raw sealed ciphertext frame to any other peer in this room
      for (const [peer] of this.peers) {
        if (peer !== server) {
          try {
            peer.send(event.data);
          } catch {
            server.close(1011, 'Peer unavailable');
            cleanup();
          }
        }
      }
    });

    const cleanup = () => this.leave(server);

    server.addEventListener('close', cleanup);
    server.addEventListener('error', cleanup);

    return new Response(null, { status: 101, webSocket: client });
  }
}

/** One bot lease, stored durably so a Worker restart keeps it. */
export class BotLease {
  constructor(state) {
    this.storage = state.storage;
  }

  async fetch(request) {
    let body;
    try { body = await request.json(); } catch { body = null; }
    if (!body) return Response.json({ error: 'bad_body' }, { status: 400 });
    const { status, body: answer, next } = applyLease(await this.storage.get('lease'), body, Date.now());
    if (next === null) await this.storage.delete('lease');
    else if (next) await this.storage.put('lease', next);
    return Response.json(answer, { status, headers: { 'Cache-Control': 'no-store' } });
  }
}
