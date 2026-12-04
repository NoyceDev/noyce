import { useEffect, type MouseEvent } from 'react';

/** Native dialog backdrops target the dialog itself; padding inside it must stay interactive. */
export function clickedDialogBackdrop(event: MouseEvent<HTMLDialogElement>): boolean {
  if (event.target !== event.currentTarget) return false;
  const rect = event.currentTarget.getBoundingClientRect();
  return event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom;
}

/** Floating details menus dismiss consistently; inline content disclosures stay open. */
export function useDismissMenus(): void {
  useEffect(() => {
    const menus = () => [...document.querySelectorAll<HTMLDetailsElement>(
      'details.folder-menu[open], details.add-pane[open], details.workspace-tool-controls[open], details.chat-approval-settings[open]',
    )];
    const outside = (event: PointerEvent) => {
      if (!(event.target instanceof Element) || event.target.closest('.modal-backdrop, dialog[open], [aria-modal="true"]')) return;
      for (const menu of menus()) if (!menu.contains(event.target)) menu.open = false;
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented || document.querySelector('dialog[open], [aria-modal="true"], :popover-open')) return;
      const menu = menus().at(-1);
      if (!menu) return;
      menu.open = false;
      menu.querySelector('summary')?.focus();
      event.preventDefault();
    };
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('keydown', escape);
    };
  }, []);
}
