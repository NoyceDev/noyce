import { useEffect, useRef, useState } from 'react';

/**
 * A list with what is chosen in it beside it, where a narrow page has room for only one of them. It
 * shows the list until the person opens something, and Back returns to where the list was. A wide
 * page shows both and hides Back, so there none of this can be seen.
 *
 * The split carries `data-open`, the chosen row `aria-pressed`, and Back `data-back`.
 */
export function useListDetail(selected: string | null) {
  const [opened, setOpened] = useState('');
  const backRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const isOpen = selected !== null && selected === opened;
  // Does nothing where Back is hidden.
  useEffect(() => { if (isOpen) backRef.current?.focus(); }, [isOpen]);
  const back = () => {
    setOpened('');
    requestAnimationFrame(() => listRef.current?.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus());
  };
  return { isOpen, open: setOpened, back, backRef, listRef };
}
