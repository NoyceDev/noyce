// Opens a chat image over the workspace instead of taking a pane. Click the backdrop or press
// Escape to close; focus goes back to the thumbnail that opened it. "Open in pane" keeps the
// same picture, scope and position for side-by-side viewing.
import { useContext, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { ImageGallery } from '../data/image-gallery';
import { lightboxStep } from './lightbox-step';
import { useFocusTrap } from './focus-trap';
import { Icon } from './Icon';
import { ImageViewer } from './ImageViewer';
import { SendToAgent } from './SendToAgent';

export interface LightboxImage {
  name: string;
  /** The picture's path, when it is a file: said to the agent with an area of it. */
  path?: string;
  dataUrl: string;
  gallery?: ImageGallery;
  chatGallery?: ImageGallery;
}

export function Lightbox({ image, onClose, onOpenInPane }: {
  image: LightboxImage;
  onClose: () => void;
  /** Moves the shown picture to a pane, with the scope and gallery that were open. */
  onOpenInPane?: (shown: { name: string; dataUrl: string; scope: 'reply' | 'chat'; gallery?: ImageGallery }) => void;
}) {
  const [scope, setScope] = useState<'reply' | 'chat'>('reply');
  const gallery = scope === 'chat' ? image.chatGallery : image.gallery;
  // The shown picture by its key, not its place: a gallery grows on both sides while its pictures load.
  const [key, setKey] = useState(() => image.gallery?.items[image.gallery.index]?.focusKey);
  const items = gallery?.items ?? [];
  const placeOf = (wanted: string | undefined) => Math.max(0, items.findIndex((item) => item.focusKey === wanted));
  const index = placeOf(key);
  const shown = items[index] ?? { name: image.name, dataUrl: image.dataUrl, focusKey: '' };
  const invoker = useRef<Element | null>(document.activeElement);
  const dialog = useRef<HTMLDivElement>(null);
  const downOnBackdrop = useRef(false);

  const close = () => {
    onClose();
    const back = invoker.current;
    requestAnimationFrame(() => {
      const key = shown.focusKey;
      const thumb = key ? document.querySelector<HTMLElement>(`[data-thumb-key="${CSS.escape(key)}"]`) : null;
      (thumb ?? (back instanceof HTMLElement ? back : null))?.focus({ preventScroll: true });
    });
  };

  // The picture takes focus, so the arrow keys browse and zoom at once, as in a pane.
  useEffect(() => {
    const root = dialog.current;
    (root?.querySelector<HTMLElement>('.img-stage') ?? root?.querySelector<HTMLElement>('.lightbox-close'))?.focus({ preventScroll: true });
  }, []);

  // An area sent to the agent ends up in a message box behind this popup, so the popup steps aside.
  const to = useContext(SendToAgent);
  const target = to && {
    ...to,
    add: (text: string, files: File[]) => { onClose(); to.add(text, files); },
    side: to.side && ((text: string, files: File[]) => { onClose(); to.side!(text, files); }),
  };

  useFocusTrap(dialog);
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape') { event.stopPropagation(); close(); }
  };

  const move = (by: number) => setKey((at) => items[lightboxStep(placeOf(at), by, items.length)]?.focusKey);
  const switchScope = (next: 'reply' | 'chat') => {
    const target = next === 'chat' ? image.chatGallery : image.gallery;
    setScope(next);
    if (!target?.items.some((item) => item.focusKey === shown.focusKey)) setKey(target?.items[target.index]?.focusKey);
  };
  const canWiden = Boolean(image.chatGallery && image.chatGallery.items.length > (image.gallery?.items.length ?? 0));

  return createPortal(
    <div
      className="lightbox-backdrop"
      // Only a press that starts and ends on the backdrop closes it: dragging or zooming the
      // picture and releasing outside must not.
      onPointerDown={(event) => { downOnBackdrop.current = event.target === event.currentTarget; }}
      onPointerUp={(event) => { if (downOnBackdrop.current && event.target === event.currentTarget) close(); downOnBackdrop.current = false; }}
    >
      <div ref={dialog} className="lightbox" role="dialog" aria-modal="true" aria-label={shown.name} onKeyDown={onKeyDown}>
        <header className="lightbox-head">
          <span className="grow ellipsis" title={shown.name}>{shown.name}</span>
          {canWiden && (
            <button type="button" className="btn ghost sm" aria-pressed={scope === 'chat'} onClick={() => switchScope(scope === 'chat' ? 'reply' : 'chat')}>
              {scope === 'chat' ? 'This reply' : 'Whole chat'}
            </button>
          )}
          {onOpenInPane && <button type="button" className="btn ghost sm" onClick={() => { onOpenInPane({ name: shown.name, dataUrl: shown.dataUrl, scope, gallery: gallery ? { items, index } : undefined }); onClose(); }}>
            Open in pane
          </button>}
          <button type="button" className="btn ghost sm lightbox-close" aria-label="Close image" onClick={close}>
            <Icon name="close" size={16} />
          </button>
        </header>
        <div className="lightbox-stage">
          <SendToAgent.Provider value={target}><ImageViewer
            src={shown.dataUrl}
            alt={shown.name}
            path={shown.dataUrl === image.dataUrl ? image.path : undefined}
            position={items.length > 1 ? `${index + 1} of ${items.length}` : undefined}
            onPrev={items.length > 1 ? () => move(-1) : undefined}
            onNext={items.length > 1 ? () => move(1) : undefined}
            onEscape={close}
          /></SendToAgent.Provider>
        </div>
      </div>
    </div>,
    document.body,
  );
}
