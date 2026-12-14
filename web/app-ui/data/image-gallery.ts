// Collects image slots across a reply or a whole chat and builds gallery lists for ImageViewer.
import { splitAttachmentsText } from '../shell/sources';

export interface GalleryItem {
  name: string;
  dataUrl: string;
  focusKey: string;
}

export interface ImageGallery {
  items: GalleryItem[];
  index: number;
}

export interface ChatImageSlot {
  eventId: string;
  index: number;
  focusKey: string;
  replyIndex: number;
  isUser: boolean;
}

/** Counts trailing `[Image]` / `[Image: source: ...]` lines in a user message. */
function countUserImages(text: string): number {
  const { body } = splitAttachmentsText(text);
  const lines = body.split('\n');
  let count = 0;
  for (;;) {
    const last = lines.length ? lines[lines.length - 1].trim() : '';
    if (!/^\[Image(?::\s*source:\s*(.+))?\]$/.test(last)) break;
    lines.pop();
    count++;
  }
  return count;
}

/** Collects every image slot in a conversation in chronological order, grouped by turn/reply. */
export function collectChatImageSlots(
  messages: { id: string; role: string; text: string; tool?: string | null }[],
): ChatImageSlot[] {
  const slots: ChatImageSlot[] = [];
  let replyIndex = 0;
  for (const m of messages) {
    if (m.role === 'system') continue;
    if (m.role === 'user') {
      replyIndex++;
      const count = countUserImages(m.text);
      for (let index = 0; index < count; index++) {
        slots.push({ eventId: m.id, index, focusKey: `${m.id}:${index}`, replyIndex, isUser: true });
      }
    } else if (m.role === 'tool' && m.tool === 'image') {
      const count = Math.max(1, m.text.split('[Image]').length - 1);
      for (let index = 0; index < count; index++) {
        slots.push({ eventId: m.id, index, focusKey: `${m.id}:${index}`, replyIndex, isUser: false });
      }
    }
  }
  return slots;
}

/** Stores `key` in `map`, evicting the oldest entries when capacity exceeds `max`. */
export function cacheBounded<V>(map: Map<string, V>, key: string, value: V, max = 32): void {
  if (map.has(key)) map.delete(key);
  map.set(key, value);
  while (map.size > max) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

/** Builds a gallery for `clickedKey` from the currently loaded images in its scope. */
export function buildChatGallery(
  slots: ChatImageSlot[],
  loaded: ReadonlyMap<string, { name: string; dataUrl: string }>,
  clickedKey: string,
  scope: 'reply' | 'chat' = 'chat',
): ImageGallery | undefined {
  const clicked = slots.find((slot) => slot.focusKey === clickedKey);
  if (!clicked) return undefined;
  const items: GalleryItem[] = [];
  for (const slot of slots) {
    if (scope === 'reply' && (slot.replyIndex !== clicked.replyIndex || slot.isUser !== clicked.isUser)) continue;
    const entry = loaded.get(slot.focusKey);
    if (entry?.dataUrl) {
      items.push({ name: entry.name, dataUrl: entry.dataUrl, focusKey: slot.focusKey });
    }
  }
  const index = items.findIndex((item) => item.focusKey === clickedKey);
  return index >= 0 ? { items, index } : undefined;
}

/** Builds a gallery from any ordered list of image items (Sources, Artifacts). */
export function buildListGallery(
  items: { name: string; dataUrl?: string; focusKey: string }[],
  clickedKey: string,
): ImageGallery | undefined {
  const ready: GalleryItem[] = [];
  for (const item of items) {
    if (item.dataUrl) ready.push({ name: item.name, dataUrl: item.dataUrl, focusKey: item.focusKey });
  }
  const index = ready.findIndex((item) => item.focusKey === clickedKey);
  return index >= 0 ? { items: ready, index } : undefined;
}
