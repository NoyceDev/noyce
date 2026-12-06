#!/usr/bin/env node
/**
 * Local development relay server for Noyce Remote companion.
 * Bridges desktop and phone/browser WebSocket connections for a pairing room.
 */
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { applyLease, LEASE_PATH, MAX_BODY } from './fly/lease.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);

let WebSocketServer;
try {
  WebSocketServer = require('ws').Server;
} catch {
  WebSocketServer = require(path.resolve(__dirname, '../../apps/desktop/node_modules/ws')).Server;
}

const PORT = parseInt(process.env.PORT || '8787', 10);
const rooms = new Map(); // roomId -> Map(ws -> role)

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
  for (const [k, lease] of leases) if (lease.expires <= now) leases.delete(k);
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
    res.end(JSON.stringify({ ok: true, service: 'noyce-local-relay' }));
    return;
  }
  res.writeHead(404);
  res.end('Not Found');
});

const wss = new WebSocketServer({ noServer: true });

server.on('upgrade', (req, socket, head) => {
  const url = new URL(req.url, `http://localhost:${PORT}`);
  const match = url.pathname.match(/^\/relay\/([a-zA-Z0-9_-]{16,128})$/);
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
  let room = rooms.get(roomId);
  if (!room) {
    room = new Map();
    rooms.set(roomId, room);
  }
  if (room.size >= 2 || [...room.values()].includes(role)) {
    socket.write('HTTP/1.1 409 Conflict\r\n\r\n');
    socket.destroy();
    return;
  }

  wss.handleUpgrade(req, socket, head, (ws) => {
    room.set(ws, role);
    console.log(`[relay] Connected ${role} to room ${roomId} (peers: ${room.size})`);

    const cleanup = () => {
      if (!room.has(ws)) return;
      room.delete(ws);
      console.log(`[relay] Disconnected ${role} from room ${roomId}`);
      for (const [peer] of room) {
        try { peer.close(1000, 'Peer disconnected'); } catch {}
      }
      room.clear();
      rooms.delete(roomId);
    };

    ws.on('message', (data, isBinary) => {
      const len = data.length || (data.byteLength ?? 0);
      if (len < 1 || len > 65536) {
        ws.close(1009, 'Frame too large');
        cleanup();
        return;
      }
      for (const [peer] of room) {
        if (peer !== ws && peer.readyState === 1) {
          peer.send(data, { binary: isBinary });
        }
      }
    });

    ws.on('close', cleanup);
    ws.on('error', cleanup);
  });
});

server.listen(PORT, '127.0.0.1', () => {
  console.log(`[relay] Noyce local relay running on ws://127.0.0.1:${PORT}/relay`);
  console.log(`[relay] Set environment variable: NOYCE_REMOTE_RELAY_URL=ws://127.0.0.1:${PORT}/relay`);
});
