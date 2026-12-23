#!/usr/bin/env node
/**
 * Zero-knowledge E2EE relay for Noyce Remote companion, run as a plain
 * long-lived process on Fly.io (Machines) instead of Cloudflare Workers.
 *
 * Same contract as workers/remote-relay/src/index.mjs: forwards raw sealed
 * ciphertext frames between exactly two WebSocket peers (one "desktop", one
 * "phone") in a room keyed by room id. Never inspects or stores message
 * content. Rooms live only in this process's memory; a restart drops all
 * in-flight connections, which is fine since clients already retry pairing.
 *
 * Two things a device may say about itself when it connects, so a phone is back at once:
 * - a phone sends `id`, a random name of its own. The same one again is the same phone, so its old
 *   socket makes way without being asked whether it is still there.
 * - a desktop sends `stays=1` when it can start over on the connection it has. It is told `left` in
 *   a text frame when its phone is gone and answers with one; until then, what it still sends is
 *   sealed for the phone that left and is dropped.
 */
import http from 'node:http';
import { WebSocketServer } from 'ws';
import { applyLease, EPOCH_RETENTION_MS, LEASE_PATH, MAX_BODY } from './lease.mjs';

const PORT = parseInt(process.env.PORT || '8080', 10);
const MAX_FRAME_BYTES = 65536;
// Most bytes waiting to reach one receiver. A phone on a slow or stalled link stops reading;
// past this its link is dropped (both devices reconnect and resend from their receipts) rather
// than the relay holding an ever-growing queue for it. 64 full frames by default.
const MAX_PEER_BUFFER_BYTES = parseInt(process.env.MAX_PEER_BUFFER_BYTES || String(64 * MAX_FRAME_BYTES), 10);
const HEARTBEAT_MS = parseInt(process.env.HEARTBEAT_MS || '20000', 10);
const ROOM_PATH = /^\/relay\/([a-zA-Z0-9_-]{16,128})$/;

/** roomId -> Map(ws -> role) */
const rooms = new Map();

/** Reads a small JSON body; `null` when it is too large or not JSON. */
function readJson(req, limit) {
  return new Promise((resolve) => {
    let size = 0;
    const parts = [];
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > limit) { resolve(null); req.destroy(); return; }
      parts.push(chunk);
    });
    req.on('end', () => {
      try { resolve(JSON.parse(Buffer.concat(parts).toString('utf8'))); } catch { resolve(null); }
    });
    req.on('error', () => resolve(null));
  });
}

/** Bot leases, kept in memory: a restart frees them, and holders claim them again on renew. */
const leases = new Map();

async function serveLease(req, res, key) {
  const send = (status, body) => {
    res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    res.end(JSON.stringify(body));
  };
  if (req.method !== 'POST') return send(405, { error: 'post_only' });
  const request = await readJson(req, MAX_BODY);
  if (!request) return send(400, { error: 'bad_body' });
  const now = Date.now();
  const { status, body, next } = applyLease(leases.get(key), request, now);
  if (next === null) leases.delete(key);
  else if (next) leases.set(key, next);
  for (const [k, lease] of leases) {
    if ((lease.updatedAt ?? lease.expires) + EPOCH_RETENTION_MS <= now) leases.delete(k);
  }
  return send(status, body);
}

const server = http.createServer((req, res) => {
  const url = new URL(req.url, `http://localhost:${PORT}`);
  const lease = url.pathname.match(LEASE_PATH);
  if (lease) {
    void serveLease(req, res, lease[1]);
    return;
  }
  if (url.pathname === '/health') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true, service: 'noyce-relay', rooms: rooms.size }));
    return;
  }
  res.writeHead(404);
  res.end('Not Found');
});

/** True when the socket answers a ping within `ms` (a dead or locked-out peer stays silent). */
function answers(ws, ms = 2500) {
  if (ws.readyState !== ws.OPEN) return Promise.resolve(false);
  return new Promise((resolve) => {
    const done = (alive) => { clearTimeout(timer); ws.off('pong', onPong); resolve(alive); };
    const onPong = () => done(true);
    const timer = setTimeout(() => done(false), ms);
    ws.on('pong', onPong);
    try { ws.ping(); } catch { done(false); }
  });
}

/** Takes a peer out of its room. The one it was talking to is closed, or told if it can start over. */
function leave(roomId, ws) {
  const room = rooms.get(roomId);
  if (!room?.delete(ws)) return;
  for (const [peer] of room) {
    if (peer.stays) {
      peer.settling += 1;
      try { peer.send('left'); } catch { /* closing */ }
      continue;
    }
    room.delete(peer);
    try { peer.close(1000, 'Peer disconnected'); } catch { /* already closed */ }
  }
  if (!room.size) rooms.delete(roomId);
}

const wss = new WebSocketServer({ noServer: true });

server.on('upgrade', async (req, socket, head) => {
  const url = new URL(req.url, `http://localhost:${PORT}`);
  const match = url.pathname.match(ROOM_PATH);
  if (!match) {
    socket.write('HTTP/1.1 404 Not Found\r\n\r\n');
    socket.destroy();
    return;
  }
  const role = url.searchParams.get('role');
  if (role !== 'desktop' && role !== 'phone') {
    socket.write('HTTP/1.1 400 Bad Request\r\n\r\n');
    socket.destroy();
    return;
  }
  const roomId = match[1];
  const id = url.searchParams.get('id');
  // The same role connecting again is either that device coming back (its old socket is dead after a
  // lock or a lost signal) or a second live device. Ask the old socket to answer a ping: only one that
  // stays silent is replaced, so two live devices never evict each other in a loop.
  // Only phones are probed. An installed desktop closes its connection when it receives a ping frame, so a
  // desktop is never pinged: a second desktop is refused as before, and a dead desktop socket ends when its
  // TCP connection does.
  for (const [old, oldRole] of [...(rooms.get(roomId) ?? [])]) {
    if (oldRole !== role) continue;
    if (role === 'desktop' || (!(id && old.id === id) && await answers(old))) {
      socket.write('HTTP/1.1 409 Conflict\r\n\r\n');
      socket.destroy();
      return;
    }
    // The desktop still holds the encrypted session of the phone that went away.
    leave(roomId, old);
    try { old.terminate(); } catch { /* already gone */ }
  }
  let room = rooms.get(roomId);
  if (!room) {
    room = new Map();
    rooms.set(roomId, room);
  }
  if (room.size >= 2) {
    socket.write('HTTP/1.1 409 Conflict\r\n\r\n');
    socket.destroy();
    return;
  }

  wss.handleUpgrade(req, socket, head, (ws) => {
    room.set(ws, role);
    ws.role = role;
    ws.id = id;
    ws.stays = role === 'desktop' && url.searchParams.get('stays') === '1';
    // Phones that left and the desktop has not let go of yet.
    ws.settling = 0;
    ws.isAlive = true;
    ws.on('pong', () => { ws.isAlive = true; });

    const cleanup = () => leave(roomId, ws);

    ws.on('message', (data, isBinary) => {
      const len = data.length ?? data.byteLength ?? -1;
      if (len < 1 || len > MAX_FRAME_BYTES) {
        ws.close(1009, 'Frame too large');
        cleanup();
        return;
      }
      if (ws.stays && !isBinary) {
        ws.settling = Math.max(0, ws.settling - 1);
        return;
      }
      if (ws.settling || !room.has(ws)) return;
      for (const [peer] of room) {
        if (peer !== ws && peer.readyState === peer.OPEN) {
          if (peer.bufferedAmount + len > MAX_PEER_BUFFER_BYTES) {
            // The receiver is not keeping up. Drop it at once (a stalled socket would not finish a
            // close handshake) and tell the sender, so both reconnect instead of queueing forever.
            if (ws.stays) {
              leave(roomId, peer);
              try { peer.terminate(); } catch { /* already gone */ }
              return;
            }
            room.delete(peer);
            try { peer.terminate(); } catch { /* already gone */ }
            ws.close(1013, 'Peer too slow');
            cleanup();
            return;
          }
          try {
            peer.send(data, { binary: isBinary });
          } catch {
            ws.close(1011, 'Peer unavailable');
            cleanup();
          }
        }
      }
    });

    ws.on('close', cleanup);
    ws.on('error', cleanup);
  });
});

// Drop sockets that stopped answering (a locked phone, a sleeping laptop) so a returning device
// is not turned away and its peer learns the link is gone.
const heartbeat = setInterval(() => {
  for (const ws of wss.clients) {
    if (ws.role !== 'phone') continue;
    if (ws.isAlive === false) { ws.terminate(); continue; }
    ws.isAlive = false;
    try { ws.ping(); } catch { /* closing */ }
  }
}, HEARTBEAT_MS);
heartbeat.unref();

server.listen(PORT, '0.0.0.0', () => {
  console.log(`[relay] Noyce remote relay listening on 0.0.0.0:${PORT}`);
});
