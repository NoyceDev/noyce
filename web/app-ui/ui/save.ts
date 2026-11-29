// Saves a file or picture you are looking at to the device. Desktop and web download it; a phone
// opens its share sheet, which has "Save to device". Nothing is uploaded.

/** Decodes a base64 data address into a Blob without fetching it (the page's policy blocks that). */
export function dataUrlToBlob(dataUrl: string): Blob | null {
  const match = /^data:([^;,]+)?(;base64)?,(.*)$/s.exec(dataUrl);
  if (!match) return null;
  const type = match[1] || 'application/octet-stream';
  if (!match[2]) return new Blob([decodeURIComponent(match[3])], { type });
  const binary = atob(match[3]);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return new Blob([bytes], { type });
}

const EXTENSION: Record<string, string> = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/webp': 'webp', 'image/bmp': 'bmp', 'application/pdf': 'pdf' };

/** A file name for a download: the given one, with an extension from the type when it has none. */
export function downloadName(name: string, type: string): string {
  const clean = name.replace(/[\\/:*?"<>|]+/g, '_').trim() || 'file';
  return /\.[A-Za-z0-9]{1,8}$/.test(clean) ? clean : `${clean}.${EXTENSION[type] || 'bin'}`;
}

export async function saveToDevice(name: string, data: { dataUrl?: string; text?: string }): Promise<'saved' | 'shared' | 'failed'> {
  try {
    const blob = data.dataUrl ? dataUrlToBlob(data.dataUrl) : new Blob([data.text ?? ''], { type: 'text/plain;charset=utf-8' });
    if (!blob) return 'failed';
    const fileName = downloadName(name, blob.type);
    const file = new File([blob], fileName, { type: blob.type });
    if (matchMedia('(pointer: coarse)').matches && navigator.canShare?.({ files: [file] })) {
      await navigator.share({ files: [file], title: fileName });
      return 'shared';
    }
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = fileName;
    document.body.appendChild(link);
    link.click();
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 30000);
    return 'saved';
  } catch (error) {
    return (error as Error).name === 'AbortError' ? 'shared' : 'failed';
  }
}
