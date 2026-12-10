// Encrypted on-device copy of recent chats for offline reading on the phone (A6).
// Keeps up to 30 recent chats and their shown/sent attachments in IndexedDB encrypted with a
// non-extractable AES-GCM key. Never touches account sync or cloud backup.
import type { Chat, Message } from './source';

export const OFFLINE_ENABLED_KEY = 'noyce-offline-history-enabled';
export const OFFLINE_HISTORY_EVENT = 'noyce-offline-history-change';
export const OFFLINE_DB_NAME = 'noyce-offline-history-v1';
export const OFFLINE_CHAT_LIMIT = 30;
export const OFFLINE_TTL_MS = 14 * 24 * 60 * 60 * 1000;
export const OFFLINE_ATTACHMENT_MAX_BYTES = 2 * 1024 * 1024;
export const OFFLINE_ATTACHMENT_TOTAL_BYTES = 25 * 1024 * 1024;

export interface OfflineScope {
  owner: string;
  desktopId: string;
}

export type OfflineTopic = 'sessions' | 'limits' | 'settings';

export interface OfflineChatRecord {
  chat: Chat;
  messages: Message[];
  hasMoreOnDesktop: boolean;
  savedAt: string;
  cursor?: string;
  lastTurn?: number;
}

export interface OfflineTopicRecord<T = unknown> {
  data: T;
  cursor?: string;
  savedAt: string;
}

export interface CachedAttachmentPayload {
  path: string;
  name: string;
  kind: string;
  language: string;
  content?: string;
  data_url?: string;
  attachment?: boolean;
  truncated?: boolean;
}

interface StoredEnvelope {
  scope: string;
  owner: string;
  desktopId: string;
  chatId: string;
  lastAtMs: number;
  savedAtMs: number;
  byteSize: number;
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
}

interface StoredAttachmentEnvelope {
  scope: string;
  owner: string;
  desktopId: string;
  chatId: string;
  path: string;
  savedAtMs: number;
  byteSize: number;
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true });

function notifyChanged() {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new Event(OFFLINE_HISTORY_EVENT));
  }
}

export function isOfflineHistoryEnabled(): boolean {
  try {
    return localStorage.getItem(OFFLINE_ENABLED_KEY) !== 'false';
  } catch {
    return true;
  }
}

export function onOfflineHistoryChange(fn: () => void): () => void {
  if (typeof window === 'undefined') return () => undefined;
  window.addEventListener(OFFLINE_HISTORY_EVENT, fn);
  return () => window.removeEventListener(OFFLINE_HISTORY_EVENT, fn);
}

export function estimateAttachmentBytes(payload: CachedAttachmentPayload): number {
  const textLen = typeof payload.content === 'string' ? encoder.encode(payload.content).byteLength : 0;
  const dataUrlLen = typeof payload.data_url === 'string' ? encoder.encode(payload.data_url).byteLength : 0;
  return textLen + dataUrlLen;
}

function scopeId(scope: OfflineScope): string {
  return `${scope.owner}:${scope.desktopId}`;
}

function chatRecordKey(scope: OfflineScope, chatId: string): string {
  return `${scope.owner}:${scope.desktopId}:${chatId}`;
}

function attachmentRecordKey(scope: OfflineScope, chatId: string, path: string): string {
  return `${scope.owner}:${scope.desktopId}:${chatId}:${path}`;
}

function idleChat(chat: Chat): Chat {
  return {
    ...chat,
    state: 'idle',
    subagents: (chat.subagents || []).map(idleChat),
  };
}

function parseMs(iso: string | undefined, fallback: number): number {
  if (!iso) return fallback;
  const t = Date.parse(iso);
  return Number.isFinite(t) ? t : fallback;
}

interface StoredTopicEnvelope {
  scope: string;
  owner: string;
  desktopId: string;
  topic: OfflineTopic;
  savedAtMs: number;
  byteSize: number;
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
}

function topicRecordKey(scope: OfflineScope, topic: OfflineTopic): string {
  return `${scope.owner}:${scope.desktopId}:${topic}`;
}

function openOfflineDb(factory: IDBFactory): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = factory.open(OFFLINE_DB_NAME, 2);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains('keys')) db.createObjectStore('keys');
      if (!db.objectStoreNames.contains('chats')) db.createObjectStore('chats');
      if (!db.objectStoreNames.contains('attachments')) db.createObjectStore('attachments');
      if (!db.objectStoreNames.contains('topics')) db.createObjectStore('topics');
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

function idbReq<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

function idbTxDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

export interface OfflineStoreDeps {
  idb?: IDBFactory | null;
  cryptoObj?: Crypto | null;
  now?: () => number;
  isEnabled?: () => boolean;
}

export class OfflineChatStore {
  private readonly getIdb: () => IDBFactory | null;
  private readonly getCrypto: () => Crypto | null;
  private readonly now: () => number;
  private readonly isEnabled: () => boolean;
  private persistRequested = false;

  constructor(deps: OfflineStoreDeps = {}) {
    this.getIdb = () => (deps.idb !== undefined ? deps.idb : typeof indexedDB !== 'undefined' ? indexedDB : null);
    this.getCrypto = () => (deps.cryptoObj !== undefined ? deps.cryptoObj : typeof crypto !== 'undefined' ? crypto : null);
    this.now = deps.now || (() => Date.now());
    this.isEnabled = deps.isEnabled || isOfflineHistoryEnabled;
  }

  private requestPersistentStorage() {
    if (this.persistRequested) return;
    this.persistRequested = true;
    try {
      if (typeof navigator !== 'undefined' && navigator.storage?.persist) {
        void navigator.storage.persist().catch(() => undefined);
      }
    } catch {
      // ignore if unavailable
    }
  }

  private async getOrCreateKey(db: IDBDatabase, cryptoObj: Crypto): Promise<CryptoKey> {
    const readTx = db.transaction('keys', 'readonly');
    const existing = await idbReq<CryptoKey | undefined>(readTx.objectStore('keys').get('master'));
    if (existing) return existing;
    const key = await cryptoObj.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
    const writeTx = db.transaction('keys', 'readwrite');
    writeTx.objectStore('keys').put(key, 'master');
    await idbTxDone(writeTx);
    return key;
  }

  private async getExistingKey(db: IDBDatabase): Promise<CryptoKey | null> {
    const readTx = db.transaction('keys', 'readonly');
    const existing = await idbReq<CryptoKey | undefined>(readTx.objectStore('keys').get('master'));
    return existing || null;
  }

  private async seal(cryptoObj: Crypto, key: CryptoKey, value: unknown): Promise<{ iv: Uint8Array; ciphertext: ArrayBuffer; byteSize: number }> {
    const iv = cryptoObj.getRandomValues(new Uint8Array(12));
    const plain = encoder.encode(JSON.stringify(value));
    const ciphertext = await cryptoObj.subtle.encrypt({ name: 'AES-GCM', iv }, key, plain);
    return { iv, ciphertext, byteSize: ciphertext.byteLength };
  }

  private async open<T>(cryptoObj: Crypto, key: CryptoKey, iv: Uint8Array, ciphertext: ArrayBuffer): Promise<T | null> {
    try {
      const plain = await cryptoObj.subtle.decrypt({ name: 'AES-GCM', iv: new Uint8Array(iv) }, key, ciphertext);
      return JSON.parse(decoder.decode(plain)) as T;
    } catch {
      return null;
    }
  }

  async saveChat(scope: OfflineScope, chat: Chat, messages: Message[], hasMoreOnDesktop: boolean, cursor?: string, lastTurn?: number): Promise<void> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId || !chat.id) return;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return;
    this.requestPersistentStorage();
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getOrCreateKey(db, cryptoObj);
      const nowMs = this.now();
      const savedAt = new Date(nowMs).toISOString();
      const payload: OfflineChatRecord = {
        chat: idleChat(chat),
        messages,
        hasMoreOnDesktop,
        savedAt,
        ...(cursor ? { cursor } : {}),
        ...(lastTurn !== undefined ? { lastTurn } : {}),
      };
      const sealed = await this.seal(cryptoObj, key, payload);
      const record: StoredEnvelope = {
        scope: scopeId(scope),
        owner: scope.owner,
        desktopId: scope.desktopId,
        chatId: chat.id,
        lastAtMs: parseMs(chat.lastAt, nowMs),
        savedAtMs: nowMs,
        byteSize: sealed.byteSize,
        iv: sealed.iv,
        ciphertext: sealed.ciphertext,
      };
      const tx = db.transaction('chats', 'readwrite');
      tx.objectStore('chats').put(record, chatRecordKey(scope, chat.id));
      await idbTxDone(tx);
      await this.enforceChatLimit(db, scope);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  private async enforceChatLimit(db: IDBDatabase, scope: OfflineScope): Promise<void> {
    const sId = scopeId(scope);
    const nowMs = this.now();
    const readTx = db.transaction('chats', 'readonly');
    const store = readTx.objectStore('chats');
    const keys = await idbReq<IDBValidKey[]>(store.getAllKeys());
    const values = await idbReq<StoredEnvelope[]>(store.getAll());
    const inScope: { key: IDBValidKey; chatId: string; lastAtMs: number; expired: boolean }[] = [];
    for (let i = 0; i < keys.length; i++) {
      const v = values[i];
      if (!v || v.scope !== sId) continue;
      inScope.push({ key: keys[i], chatId: v.chatId, lastAtMs: v.lastAtMs, expired: nowMs - v.savedAtMs > OFFLINE_TTL_MS });
    }
    const expired = inScope.filter((e) => e.expired);
    const active = inScope.filter((e) => !e.expired).sort((a, b) => b.lastAtMs - a.lastAtMs);
    const overflow = active.slice(OFFLINE_CHAT_LIMIT);
    const toDelete = [...expired, ...overflow];
    if (!toDelete.length) return;
    const evictedChatIds = new Set(toDelete.map((d) => d.chatId));
    const attachKeys = await this.findAttachmentKeysForChats(db, sId, evictedChatIds);
    const tx2 = db.transaction(['chats', 'attachments'], 'readwrite');
    for (const item of toDelete) tx2.objectStore('chats').delete(item.key);
    for (const ak of attachKeys) tx2.objectStore('attachments').delete(ak);
    await idbTxDone(tx2);
  }

  private async findAttachmentKeysForChats(db: IDBDatabase, sId: string, chatIds: Set<string>): Promise<IDBValidKey[]> {
    if (!chatIds.size) return [];
    const readTx = db.transaction('attachments', 'readonly');
    const attachStore = readTx.objectStore('attachments');
    const [keys, values] = await Promise.all([
      idbReq<IDBValidKey[]>(attachStore.getAllKeys()),
      idbReq<StoredAttachmentEnvelope[]>(attachStore.getAll()),
    ]);
    const matched: IDBValidKey[] = [];
    for (let i = 0; i < keys.length; i++) {
      const v = values[i];
      if (v && v.scope === sId && chatIds.has(v.chatId)) matched.push(keys[i]);
    }
    return matched;
  }

  async getChat(scope: OfflineScope, chatId: string): Promise<OfflineChatRecord | null> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId || !chatId) return null;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return null;
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getExistingKey(db);
      if (!key) return null;
      const tx = db.transaction('chats', 'readonly');
      const row = await idbReq<StoredEnvelope | undefined>(tx.objectStore('chats').get(chatRecordKey(scope, chatId)));
      if (!row) return null;
      if (this.now() - row.savedAtMs > OFFLINE_TTL_MS) {
        await this.deleteChat(scope, chatId);
        return null;
      }
      const opened = await this.open<OfflineChatRecord>(cryptoObj, key, row.iv, row.ciphertext);
      if (!opened) return null;
      return { ...opened, chat: idleChat(opened.chat) };
    } finally {
      db.close();
    }
  }

  async listChats(scope: OfflineScope): Promise<{ chats: Chat[]; savedAtByChat: Record<string, string>; newestSavedAt?: string }> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId) return { chats: [], savedAtByChat: {} };
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return { chats: [], savedAtByChat: {} };
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getExistingKey(db);
      if (!key) return { chats: [], savedAtByChat: {} };
      const tx = db.transaction('chats', 'readonly');
      const store = tx.objectStore('chats');
      const keys = await idbReq<IDBValidKey[]>(store.getAllKeys());
      const rows = await idbReq<StoredEnvelope[]>(store.getAll());
      const sId = scopeId(scope);
      const nowMs = this.now();
      const expiredKeys: IDBValidKey[] = [];
      const expiredChatIds = new Set<string>();
      const validRows: StoredEnvelope[] = [];
      for (let i = 0; i < rows.length; i++) {
        const r = rows[i];
        if (!r || r.scope !== sId) continue;
        if (nowMs - r.savedAtMs > OFFLINE_TTL_MS) {
          expiredKeys.push(keys[i]);
          expiredChatIds.add(r.chatId);
        } else {
          validRows.push(r);
        }
      }
      if (expiredKeys.length) {
        const attachKeys = await this.findAttachmentKeysForChats(db, sId, expiredChatIds);
        const cleanTx = db.transaction(['chats', 'attachments'], 'readwrite');
        for (const k of expiredKeys) cleanTx.objectStore('chats').delete(k);
        for (const ak of attachKeys) cleanTx.objectStore('attachments').delete(ak);
        await idbTxDone(cleanTx);
      }
      validRows.sort((a, b) => b.lastAtMs - a.lastAtMs);
      const chats: Chat[] = [];
      const savedAtByChat: Record<string, string> = {};
      let newestMs = 0;
      let newestSavedAt: string | undefined;
      for (const r of validRows.slice(0, OFFLINE_CHAT_LIMIT)) {
        const opened = await this.open<OfflineChatRecord>(cryptoObj, key, r.iv, r.ciphertext);
        if (!opened) continue;
        chats.push(idleChat(opened.chat));
        savedAtByChat[opened.chat.id] = opened.savedAt;
        if (r.savedAtMs > newestMs) {
          newestMs = r.savedAtMs;
          newestSavedAt = opened.savedAt;
        }
      }
      return { chats, savedAtByChat, newestSavedAt };
    } finally {
      db.close();
    }
  }

  async pruneDeletedChats(scope: OfflineScope, liveChatIds: Set<string>): Promise<void> {
    if (!scope.owner || !scope.desktopId) return;
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      const sId = scopeId(scope);
      const tx = db.transaction('chats', 'readonly');
      const store = tx.objectStore('chats');
      const keys = await idbReq<IDBValidKey[]>(store.getAllKeys());
      const rows = await idbReq<StoredEnvelope[]>(store.getAll());
      const staleKeys: IDBValidKey[] = [];
      const staleChatIds = new Set<string>();
      for (let i = 0; i < rows.length; i++) {
        const r = rows[i];
        if (!r || r.scope !== sId) continue;
        if (!liveChatIds.has(r.chatId)) {
          staleKeys.push(keys[i]);
          staleChatIds.add(r.chatId);
        }
      }
      if (!staleKeys.length) return;
      const attachKeys = await this.findAttachmentKeysForChats(db, sId, staleChatIds);
      const writeTx = db.transaction(['chats', 'attachments'], 'readwrite');
      for (const k of staleKeys) writeTx.objectStore('chats').delete(k);
      for (const ak of attachKeys) writeTx.objectStore('attachments').delete(ak);
      await idbTxDone(writeTx);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  async deleteChat(scope: OfflineScope, chatId: string): Promise<void> {
    if (!scope.owner || !scope.desktopId || !chatId) return;
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      const attachKeys = await this.findAttachmentKeysForChats(db, scopeId(scope), new Set([chatId]));
      const writeTx = db.transaction(['chats', 'attachments'], 'readwrite');
      writeTx.objectStore('chats').delete(chatRecordKey(scope, chatId));
      for (const ak of attachKeys) writeTx.objectStore('attachments').delete(ak);
      await idbTxDone(writeTx);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  async saveAttachment(scope: OfflineScope, chatId: string, path: string, payload: CachedAttachmentPayload): Promise<void> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId || !chatId || !path) return;
    if (estimateAttachmentBytes(payload) > OFFLINE_ATTACHMENT_MAX_BYTES) return;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return;
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getOrCreateKey(db, cryptoObj);
      const nowMs = this.now();
      const sealed = await this.seal(cryptoObj, key, { ...payload, path });
      if (sealed.byteSize > OFFLINE_ATTACHMENT_MAX_BYTES + 4096) return;
      const record: StoredAttachmentEnvelope = {
        scope: scopeId(scope),
        owner: scope.owner,
        desktopId: scope.desktopId,
        chatId,
        path,
        savedAtMs: nowMs,
        byteSize: sealed.byteSize,
        iv: sealed.iv,
        ciphertext: sealed.ciphertext,
      };
      const tx = db.transaction('attachments', 'readwrite');
      tx.objectStore('attachments').put(record, attachmentRecordKey(scope, chatId, path));
      await idbTxDone(tx);
      await this.enforceAttachmentLimit(db);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  private async enforceAttachmentLimit(db: IDBDatabase): Promise<void> {
    const readTx = db.transaction('attachments', 'readonly');
    const store = readTx.objectStore('attachments');
    const keys = await idbReq<IDBValidKey[]>(store.getAllKeys());
    const rows = await idbReq<StoredAttachmentEnvelope[]>(store.getAll());
    const nowMs = this.now();
    const toDelete: IDBValidKey[] = [];
    const active: { key: IDBValidKey; savedAtMs: number; byteSize: number }[] = [];
    let total = 0;
    for (let i = 0; i < rows.length; i++) {
      const r = rows[i];
      if (!r) continue;
      if (nowMs - r.savedAtMs > OFFLINE_TTL_MS) {
        toDelete.push(keys[i]);
      } else {
        total += r.byteSize || 0;
        active.push({ key: keys[i], savedAtMs: r.savedAtMs, byteSize: r.byteSize || 0 });
      }
    }
    if (total > OFFLINE_ATTACHMENT_TOTAL_BYTES) {
      active.sort((a, b) => a.savedAtMs - b.savedAtMs);
      for (const item of active) {
        if (total <= OFFLINE_ATTACHMENT_TOTAL_BYTES) break;
        toDelete.push(item.key);
        total -= item.byteSize;
      }
    }
    if (!toDelete.length) return;
    const writeTx = db.transaction('attachments', 'readwrite');
    const attachStore = writeTx.objectStore('attachments');
    for (const k of toDelete) attachStore.delete(k);
    await idbTxDone(writeTx);
  }

  async getAttachment(scope: OfflineScope, chatId: string, path: string): Promise<CachedAttachmentPayload | null> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId || !chatId || !path) return null;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return null;
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getExistingKey(db);
      if (!key) return null;
      const tx = db.transaction('attachments', 'readonly');
      const row = await idbReq<StoredAttachmentEnvelope | undefined>(tx.objectStore('attachments').get(attachmentRecordKey(scope, chatId, path)));
      if (!row) return null;
      if (this.now() - row.savedAtMs > OFFLINE_TTL_MS) {
        const delTx = db.transaction('attachments', 'readwrite');
        delTx.objectStore('attachments').delete(attachmentRecordKey(scope, chatId, path));
        await idbTxDone(delTx);
        return null;
      }
      return await this.open<CachedAttachmentPayload>(cryptoObj, key, row.iv, row.ciphertext);
    } finally {
      db.close();
    }
  }

  async storageUsage(): Promise<{ bytes: number; chatCount: number }> {
    const idb = this.getIdb();
    if (!idb) return { bytes: 0, chatCount: 0 };
    const db = await openOfflineDb(idb);
    try {
      const tx = db.transaction(['chats', 'attachments'], 'readonly');
      const [chats, attachments] = await Promise.all([
        idbReq<StoredEnvelope[]>(tx.objectStore('chats').getAll()),
        idbReq<StoredAttachmentEnvelope[]>(tx.objectStore('attachments').getAll()),
      ]);
      const nowMs = this.now();
      let totalBytes = 0;
      let chatCount = 0;
      for (const c of chats) {
        if (c && nowMs - c.savedAtMs <= OFFLINE_TTL_MS) {
          totalBytes += c.byteSize || 0;
          chatCount += 1;
        }
      }
      for (const a of attachments) {
        if (a && nowMs - a.savedAtMs <= OFFLINE_TTL_MS) {
          totalBytes += a.byteSize || 0;
        }
      }
      return { bytes: totalBytes, chatCount };
    } finally {
      db.close();
    }
  }

  async saveTopic<T>(scope: OfflineScope, topic: OfflineTopic, data: T, cursor?: string): Promise<void> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId) return;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return;
    const db = await openOfflineDb(idb);
    try {
      if (!db.objectStoreNames.contains('topics')) return;
      const key = await this.getOrCreateKey(db, cryptoObj);
      const nowMs = this.now();
      const payload: OfflineTopicRecord<T> = {
        data,
        savedAt: new Date(nowMs).toISOString(),
        ...(cursor ? { cursor } : {}),
      };
      const sealed = await this.seal(cryptoObj, key, payload);
      const record: StoredTopicEnvelope = {
        scope: scopeId(scope),
        owner: scope.owner,
        desktopId: scope.desktopId,
        topic,
        savedAtMs: nowMs,
        byteSize: sealed.byteSize,
        iv: sealed.iv,
        ciphertext: sealed.ciphertext,
      };
      const tx = db.transaction('topics', 'readwrite');
      tx.objectStore('topics').put(record, topicRecordKey(scope, topic));
      await idbTxDone(tx);
    } finally {
      db.close();
    }
  }

  async getTopic<T>(scope: OfflineScope, topic: OfflineTopic): Promise<OfflineTopicRecord<T> | null> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId) return null;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return null;
    const db = await openOfflineDb(idb);
    try {
      if (!db.objectStoreNames.contains('topics')) return null;
      const key = await this.getExistingKey(db);
      if (!key) return null;
      const tx = db.transaction('topics', 'readonly');
      const row = await idbReq<StoredTopicEnvelope | undefined>(tx.objectStore('topics').get(topicRecordKey(scope, topic)));
      if (!row) return null;
      if (this.now() - row.savedAtMs > OFFLINE_TTL_MS) {
        const delTx = db.transaction('topics', 'readwrite');
        delTx.objectStore('topics').delete(topicRecordKey(scope, topic));
        await idbTxDone(delTx);
        return null;
      }
      return await this.open<OfflineTopicRecord<T>>(cryptoObj, key, row.iv, row.ciphertext);
    } finally {
      db.close();
    }
  }

  async clearScope(owner: string, desktopId?: string): Promise<void> {
    const idb = this.getIdb();
    if (!idb || !owner) return;
    const db = await openOfflineDb(idb);
    try {
      const storeNames = (['chats', 'attachments', 'topics'] as const).filter((n) => db.objectStoreNames.contains(n));
      const targets: { store: 'chats' | 'attachments' | 'topics'; keys: IDBValidKey[] }[] = [];
      const readTx = db.transaction(storeNames, 'readonly');
      for (const storeName of storeNames) {
        const store = readTx.objectStore(storeName);
        const [keys, rows] = await Promise.all([
          idbReq<IDBValidKey[]>(store.getAllKeys()),
          idbReq<{ owner?: string; desktopId?: string }[]>(store.getAll()),
        ]);
        const matched: IDBValidKey[] = [];
        for (let i = 0; i < rows.length; i++) {
          const r = rows[i];
          if (r?.owner === owner && (!desktopId || r.desktopId === desktopId)) matched.push(keys[i]);
        }
        targets.push({ store: storeName, keys: matched });
      }
      const writeTx = db.transaction(storeNames, 'readwrite');
      for (const t of targets) {
        const store = writeTx.objectStore(t.store);
        for (const k of t.keys) store.delete(k);
      }
      await idbTxDone(writeTx);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  async clearAll(): Promise<void> {
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      const storeNames = (['keys', 'chats', 'attachments', 'topics'] as const).filter((n) => db.objectStoreNames.contains(n));
      const tx = db.transaction(storeNames, 'readwrite');
      for (const name of storeNames) tx.objectStore(name).clear();
      await idbTxDone(tx);
      notifyChanged();
    } finally {
      db.close();
    }
  }
}

export const offlineChatStore = new OfflineChatStore();

export async function setOfflineHistoryEnabled(enabled: boolean): Promise<void> {
  try {
    localStorage.setItem(OFFLINE_ENABLED_KEY, enabled ? 'true' : 'false');
  } catch {
    // storage unavailable
  }
  if (!enabled) {
    await offlineChatStore.clearAll().catch(() => undefined);
  }
  notifyChanged();
}

export async function clearAllOfflineHistory(): Promise<void> {
  await offlineChatStore.clearAll();
}
