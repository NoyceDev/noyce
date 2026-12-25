// Encrypted on-device copy of recent chats for offline reading on the phone (A6).
// Keeps up to 30 recent chats and their shown/sent attachments in IndexedDB encrypted with a
// non-extractable AES-GCM key. Never touches account sync or cloud backup.
import type { Chat, Message } from './source';
import { dropPushed, keepPushed } from '../../lib/pushed';

export const OFFLINE_ENABLED_KEY = 'noyce-offline-history-enabled';
export const OFFLINE_CAP_KEY = 'noyce-offline-cap-mb';
export const OFFLINE_DEFAULT_CAP_MB = 250;
export const OFFLINE_CAP_OPTIONS_MB = [100, 250, 500, 1024] as const;
export const OFFLINE_HISTORY_EVENT = 'noyce-offline-history-change';
export const OFFLINE_DB_NAME = 'noyce-offline-history-v1';
export const OFFLINE_CHAT_LIMIT = 30;
export const OFFLINE_TTL_MS = 30 * 24 * 60 * 60 * 1000;
export const OFFLINE_ATTACHMENT_MAX_BYTES = 2 * 1024 * 1024;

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
  lastSeq?: number;
  pinned?: boolean;
}

export interface OfflineStorageBreakdown {
  totalBytes: number;
  chatBytes: number;
  attachmentBytes: number;
  capBytes: number;
  chatCount: number;
  attachmentCount: number;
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
  pinned?: boolean;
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

/** Encrypts a value for this device's storage. */
export async function sealJson(cryptoObj: Crypto, key: CryptoKey, value: unknown): Promise<{ iv: Uint8Array; ciphertext: ArrayBuffer; byteSize: number }> {
  const iv = cryptoObj.getRandomValues(new Uint8Array(12));
  const plain = encoder.encode(JSON.stringify(value));
  const ciphertext = await cryptoObj.subtle.encrypt({ name: 'AES-GCM', iv }, key, plain);
  return { iv, ciphertext, byteSize: ciphertext.byteLength };
}

/** Reads what `sealJson` wrote; null when this key cannot. */
export async function openJson<T>(cryptoObj: Crypto, key: CryptoKey, iv: Uint8Array, ciphertext: ArrayBuffer): Promise<T | null> {
  try {
    const plain = await cryptoObj.subtle.decrypt({ name: 'AES-GCM', iv: new Uint8Array(iv) }, key, ciphertext);
    return JSON.parse(decoder.decode(plain)) as T;
  } catch {
    return null;
  }
}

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

export function getOfflineCapMb(): number {
  try {
    const raw = Number(localStorage.getItem(OFFLINE_CAP_KEY));
    if (OFFLINE_CAP_OPTIONS_MB.includes(raw as (typeof OFFLINE_CAP_OPTIONS_MB)[number])) {
      return raw;
    }
  } catch {
    // storage unavailable
  }
  return OFFLINE_DEFAULT_CAP_MB;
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

export function idbReq<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

export function idbTxDone(tx: IDBTransaction): Promise<void> {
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
  getCapBytes?: () => number;
}

/**
 * What a chat save did. `saved` only once the encrypted copy is committed to this device's
 * storage; otherwise whether offline history is turned off or this browser cannot store it.
 */
export type OfflineSave = { saved: true; savedAt: string } | { saved: false; reason: 'off' | 'unavailable' };

export class OfflineChatStore {
  private readonly getIdb: () => IDBFactory | null;
  private readonly getCrypto: () => Crypto | null;
  private readonly now: () => number;
  private readonly isEnabled: () => boolean;
  private readonly getCapBytes: () => number;
  private persistRequested = false;

  constructor(deps: OfflineStoreDeps = {}) {
    this.getIdb = () => (deps.idb !== undefined ? deps.idb : typeof indexedDB !== 'undefined' ? indexedDB : null);
    this.getCrypto = () => (deps.cryptoObj !== undefined ? deps.cryptoObj : typeof crypto !== 'undefined' ? crypto : null);
    this.now = deps.now || (() => Date.now());
    this.isEnabled = deps.isEnabled || isOfflineHistoryEnabled;
    this.getCapBytes = deps.getCapBytes || (() => getOfflineCapMb() * 1024 * 1024);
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

  async saveChat(
    scope: OfflineScope,
    chat: Chat,
    messages: Message[],
    hasMoreOnDesktop: boolean,
    cursor?: string,
    lastTurn?: number,
    lastSeq?: number,
    pinned?: boolean,
    /** When the computer was last asked, for a copy that got one message from a notification. */
    askedAt?: number,
  ): Promise<OfflineSave> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId || !chat.id) return { saved: false, reason: 'off' };
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return { saved: false, reason: 'unavailable' };
    this.requestPersistentStorage();
    const db = await openOfflineDb(idb);
    try {
      const key = await this.getOrCreateKey(db, cryptoObj);
      const nowMs = askedAt ?? this.now();
      const savedAt = new Date(nowMs).toISOString();
      const payload: OfflineChatRecord = {
        chat: idleChat(chat),
        messages,
        hasMoreOnDesktop,
        savedAt,
        ...(cursor ? { cursor } : {}),
        ...(lastTurn !== undefined ? { lastTurn } : {}),
        ...(lastSeq !== undefined ? { lastSeq } : {}),
        ...(pinned !== undefined ? { pinned } : {}),
      };
      const sealed = await sealJson(cryptoObj, key, payload);
      const record: StoredEnvelope = {
        scope: scopeId(scope),
        owner: scope.owner,
        desktopId: scope.desktopId,
        chatId: chat.id,
        lastAtMs: parseMs(chat.lastAt, nowMs),
        savedAtMs: nowMs,
        byteSize: sealed.byteSize,
        pinned: Boolean(pinned),
        iv: sealed.iv,
        ciphertext: sealed.ciphertext,
      };
      const tx = db.transaction('chats', 'readwrite');
      tx.objectStore('chats').put(record, chatRecordKey(scope, chat.id));
      await idbTxDone(tx);
      await this.enforceStorageLimit(db);
      notifyChanged();
      return { saved: true, savedAt };
    } finally {
      db.close();
    }
  }

  async enforceLimitsNow(): Promise<void> {
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      await this.enforceStorageLimit(db);
    } finally {
      db.close();
    }
  }

  private async enforceStorageLimit(db: IDBDatabase): Promise<void> {
    const nowMs = this.now();
    const readTx = db.transaction(['chats', 'attachments'], 'readonly');
    const chatStore = readTx.objectStore('chats');
    const attachStore = readTx.objectStore('attachments');
    const [chatKeys, chatRows, attachKeys, attachRows] = await Promise.all([
      idbReq<IDBValidKey[]>(chatStore.getAllKeys()),
      idbReq<StoredEnvelope[]>(chatStore.getAll()),
      idbReq<IDBValidKey[]>(attachStore.getAllKeys()),
      idbReq<StoredAttachmentEnvelope[]>(attachStore.getAll()),
    ]);

    const deleteChatKeys: IDBValidKey[] = [];
    const expiredScopeChats = new Set<string>();
    const activeChats: { key: IDBValidKey; lastAtMs: number; savedAtMs: number; byteSize: number; pinned: boolean }[] = [];
    let chatBytes = 0;
    for (let i = 0; i < chatKeys.length; i++) {
      const c = chatRows[i];
      if (!c) continue;
      if (nowMs - c.savedAtMs > OFFLINE_TTL_MS) {
        deleteChatKeys.push(chatKeys[i]);
        expiredScopeChats.add(`${c.scope}:${c.chatId}`);
      } else {
        const size = c.byteSize || 0;
        chatBytes += size;
        activeChats.push({
          key: chatKeys[i],
          lastAtMs: c.lastAtMs,
          savedAtMs: c.savedAtMs,
          byteSize: size,
          pinned: Boolean(c.pinned),
        });
      }
    }

    const deleteAttachKeys: IDBValidKey[] = [];
    const activeAttachments: { key: IDBValidKey; savedAtMs: number; byteSize: number }[] = [];
    let attachmentBytes = 0;
    for (let i = 0; i < attachKeys.length; i++) {
      const a = attachRows[i];
      if (!a) continue;
      if (nowMs - a.savedAtMs > OFFLINE_TTL_MS || expiredScopeChats.has(`${a.scope}:${a.chatId}`)) {
        deleteAttachKeys.push(attachKeys[i]);
      } else {
        const size = a.byteSize || 0;
        attachmentBytes += size;
        activeAttachments.push({ key: attachKeys[i], savedAtMs: a.savedAtMs, byteSize: size });
      }
    }

    const capBytes = Math.max(1, this.getCapBytes());
    const trigger = Math.floor(capBytes * 0.9);
    let total = chatBytes + attachmentBytes;
    if (total > trigger) {
      const tier1Target = Math.floor(capBytes * 0.75);
      activeAttachments.sort((a, b) => a.savedAtMs - b.savedAtMs);
      for (const item of activeAttachments) {
        deleteAttachKeys.push(item.key);
        total -= item.byteSize;
        if (total <= tier1Target) break;
      }
      if (total > trigger) {
        const tier2Target = Math.floor(capBytes * 0.8);
        const evictable = activeChats
          .filter((c) => !c.pinned)
          .sort((a, b) => a.lastAtMs - b.lastAtMs || a.savedAtMs - b.savedAtMs);
        for (const item of evictable) {
          deleteChatKeys.push(item.key);
          total -= item.byteSize;
          if (total <= tier2Target) break;
        }
      }
    }

    if (!deleteChatKeys.length && !deleteAttachKeys.length) return;
    const writeTx = db.transaction(['chats', 'attachments'], 'readwrite');
    for (const k of deleteChatKeys) writeTx.objectStore('chats').delete(k);
    for (const ak of deleteAttachKeys) writeTx.objectStore('attachments').delete(ak);
    await idbTxDone(writeTx);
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
      const opened = await openJson<OfflineChatRecord>(cryptoObj, key, row.iv, row.ciphertext);
      if (!opened) return null;
      return { ...opened, chat: idleChat(opened.chat) };
    } finally {
      db.close();
    }
  }

  /** The computers of `owner` this device keeps chats of. */
  async computers(owner: string): Promise<string[]> {
    const idb = this.getIdb();
    if (!idb || !owner || !this.isEnabled()) return [];
    const db = await openOfflineDb(idb);
    try {
      const rows = await idbReq<StoredEnvelope[]>(db.transaction('chats', 'readonly').objectStore('chats').getAll());
      return [...new Set(rows.filter((row) => row.owner === owner).map((row) => row.desktopId))];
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
      for (const r of validRows) {
        const opened = await openJson<OfflineChatRecord>(cryptoObj, key, r.iv, r.ciphertext);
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
      const sealed = await sealJson(cryptoObj, key, { ...payload, path });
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
      await this.enforceStorageLimit(db);
      notifyChanged();
    } finally {
      db.close();
    }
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
      return await openJson<CachedAttachmentPayload>(cryptoObj, key, row.iv, row.ciphertext);
    } finally {
      db.close();
    }
  }

  async storageUsage(): Promise<{ bytes: number; chatCount: number }> {
    const breakdown = await this.storageBreakdown();
    return { bytes: breakdown.totalBytes, chatCount: breakdown.chatCount };
  }

  async storageBreakdown(scope?: OfflineScope): Promise<OfflineStorageBreakdown> {
    const capBytes = this.getCapBytes();
    const idb = this.getIdb();
    if (!idb) return { totalBytes: 0, chatBytes: 0, attachmentBytes: 0, capBytes, chatCount: 0, attachmentCount: 0 };
    const db = await openOfflineDb(idb);
    try {
      const tx = db.transaction(['chats', 'attachments'], 'readonly');
      const [chats, attachments] = await Promise.all([
        idbReq<StoredEnvelope[]>(tx.objectStore('chats').getAll()),
        idbReq<StoredAttachmentEnvelope[]>(tx.objectStore('attachments').getAll()),
      ]);
      const nowMs = this.now();
      const sId = scope ? scopeId(scope) : null;
      let chatBytes = 0;
      let attachmentBytes = 0;
      let chatCount = 0;
      let attachmentCount = 0;
      for (const c of chats) {
        if (c && (!sId || c.scope === sId) && nowMs - c.savedAtMs <= OFFLINE_TTL_MS) {
          chatBytes += c.byteSize || 0;
          chatCount += 1;
        }
      }
      for (const a of attachments) {
        if (a && (!sId || a.scope === sId) && nowMs - a.savedAtMs <= OFFLINE_TTL_MS) {
          attachmentBytes += a.byteSize || 0;
          attachmentCount += 1;
        }
      }
      return {
        totalBytes: chatBytes + attachmentBytes,
        chatBytes,
        attachmentBytes,
        capBytes,
        chatCount,
        attachmentCount,
      };
    } finally {
      db.close();
    }
  }

  async clearArtifactsOnly(scope?: OfflineScope): Promise<void> {
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      if (!scope) {
        const tx = db.transaction('attachments', 'readwrite');
        tx.objectStore('attachments').clear();
        await idbTxDone(tx);
        notifyChanged();
        return;
      }
      const sId = scopeId(scope);
      const readTx = db.transaction('attachments', 'readonly');
      const store = readTx.objectStore('attachments');
      const [keys, rows] = await Promise.all([
        idbReq<IDBValidKey[]>(store.getAllKeys()),
        idbReq<StoredAttachmentEnvelope[]>(store.getAll()),
      ]);
      const toDelete: IDBValidKey[] = [];
      for (let i = 0; i < rows.length; i++) {
        if (rows[i]?.scope === sId) toDelete.push(keys[i]);
      }
      if (!toDelete.length) return;
      const writeTx = db.transaction('attachments', 'readwrite');
      for (const k of toDelete) writeTx.objectStore('attachments').delete(k);
      await idbTxDone(writeTx);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  async clearStaleChats(scope?: OfflineScope, maxAgeDays = 30): Promise<void> {
    const idb = this.getIdb();
    if (!idb) return;
    const db = await openOfflineDb(idb);
    try {
      const cutoffMs = this.now() - maxAgeDays * 24 * 60 * 60 * 1000;
      const sId = scope ? scopeId(scope) : null;
      const readTx = db.transaction(['chats', 'attachments'], 'readonly');
      const chatStore = readTx.objectStore('chats');
      const attachStore = readTx.objectStore('attachments');
      const [chatKeys, chatRows, attachKeys, attachRows] = await Promise.all([
        idbReq<IDBValidKey[]>(chatStore.getAllKeys()),
        idbReq<StoredEnvelope[]>(chatStore.getAll()),
        idbReq<IDBValidKey[]>(attachStore.getAllKeys()),
        idbReq<StoredAttachmentEnvelope[]>(attachStore.getAll()),
      ]);
      const deleteChatKeys: IDBValidKey[] = [];
      const evictedScopeChats = new Set<string>();
      for (let i = 0; i < chatRows.length; i++) {
        const c = chatRows[i];
        if (!c || (sId && c.scope !== sId)) continue;
        if (!c.pinned && c.savedAtMs < cutoffMs) {
          deleteChatKeys.push(chatKeys[i]);
          evictedScopeChats.add(`${c.scope}:${c.chatId}`);
        }
      }
      if (!deleteChatKeys.length) return;
      const deleteAttachKeys: IDBValidKey[] = [];
      for (let i = 0; i < attachRows.length; i++) {
        const a = attachRows[i];
        if (a && evictedScopeChats.has(`${a.scope}:${a.chatId}`)) {
          deleteAttachKeys.push(attachKeys[i]);
        }
      }
      const writeTx = db.transaction(['chats', 'attachments'], 'readwrite');
      for (const k of deleteChatKeys) writeTx.objectStore('chats').delete(k);
      for (const ak of deleteAttachKeys) writeTx.objectStore('attachments').delete(ak);
      await idbTxDone(writeTx);
      notifyChanged();
    } finally {
      db.close();
    }
  }

  async saveTopic<T>(scope: OfflineScope, topic: OfflineTopic, data: T, cursor?: string, askedAt?: number): Promise<void> {
    if (!this.isEnabled() || !scope.owner || !scope.desktopId) return;
    const idb = this.getIdb();
    const cryptoObj = this.getCrypto();
    if (!idb || !cryptoObj?.subtle) return;
    const db = await openOfflineDb(idb);
    try {
      if (!db.objectStoreNames.contains('topics')) return;
      const key = await this.getOrCreateKey(db, cryptoObj);
      const nowMs = askedAt ?? this.now();
      const payload: OfflineTopicRecord<T> = {
        data,
        savedAt: new Date(nowMs).toISOString(),
        ...(cursor ? { cursor } : {}),
      };
      const sealed = await sealJson(cryptoObj, key, payload);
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
      return await openJson<OfflineTopicRecord<T>>(cryptoObj, key, row.iv, row.ciphertext);
    } finally {
      db.close();
    }
  }

  async clearScope(owner: string, desktopId?: string): Promise<void> {
    await dropPushed();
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
    await keepPushed('');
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

export async function setOfflineCapMb(mb: number): Promise<void> {
  const valid = OFFLINE_CAP_OPTIONS_MB.includes(mb as (typeof OFFLINE_CAP_OPTIONS_MB)[number])
    ? mb
    : OFFLINE_DEFAULT_CAP_MB;
  try {
    localStorage.setItem(OFFLINE_CAP_KEY, String(valid));
  } catch {
    // storage unavailable
  }
  await offlineChatStore.enforceLimitsNow().catch(() => undefined);
  notifyChanged();
}

export async function clearAllOfflineHistory(): Promise<void> {
  await offlineChatStore.clearAll();
}
