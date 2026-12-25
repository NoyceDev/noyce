import type { Page } from '@playwright/test';

/** What React drew again in one part of the page: how many times, and how many elements in all. */
export type Redraws = { times: number; elements: number };
type Counts = { transcript: Redraws; sidebar: Redraws };

/**
 * Counts what React draws again in the entries of the open chat (messages, replies, steps) and in the sidebar, on the shipped
 * bundle, through the hook React offers its developer tools. An element counts when React made it
 * anew, whether or not the page looks different afterwards. Call before the page opens.
 */
export async function countRedraws(page: Page): Promise<{ since: () => Promise<Counts>; reset: () => Promise<void> }> {
  await page.addInitScript(() => {
    type Fiber = { tag: number; memoizedProps: unknown; stateNode: unknown; child: Fiber | null; sibling: Fiber | null; alternate: Fiber | null };
    type Part = 'transcript' | 'sidebar';
    const HOST = 5;
    const zero = () => ({ transcript: { times: 0, elements: 0 }, sidebar: { times: 0, elements: 0 } });
    const shown = window as unknown as { noyceRedraws: ReturnType<typeof zero>; noyceRedrawsReset: () => void; __REACT_DEVTOOLS_GLOBAL_HOOK__: unknown };
    shown.noyceRedraws = zero();
    shown.noyceRedrawsReset = () => { shown.noyceRedraws = zero(); };
    const partOf = (element: Element): Part | null => (element.matches('.chat-column :is(.bubble-wrap, .reply, .tool-group)') ? 'transcript' : element.matches('nav.sidebar') ? 'sidebar' : null);
    shown.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
      renderers: new Map(),
      supportsFiber: true,
      inject: () => 1,
      onCommitFiberUnmount: () => undefined,
      onPostCommitFiberRoot: () => undefined,
      onCommitFiberRoot: (_renderer: number, root: { current: Fiber }) => {
        const drawn: Record<Part, number> = { transcript: 0, sidebar: 0 };
        const walk = (fiber: Fiber, before: Fiber | null, part: Part | null) => {
          let here = part;
          if (fiber.tag === HOST) {
            here = part ?? partOf(fiber.stateNode as Element);
            if (here && fiber.memoizedProps !== before?.memoizedProps) drawn[here] += 1;
          }
          // The same children as before: nothing under here was looked at.
          if (before && fiber.child === before.child) return;
          for (let child = fiber.child; child; child = child.sibling) walk(child, child.alternate, here);
        };
        walk(root.current, root.current.alternate, null);
        for (const part of ['transcript', 'sidebar'] as const) {
          if (!drawn[part]) continue;
          shown.noyceRedraws[part].times += 1;
          shown.noyceRedraws[part].elements += drawn[part];
        }
      },
    };
  });
  return {
    since: () => page.evaluate(() => (window as unknown as { noyceRedraws: Counts }).noyceRedraws),
    reset: () => page.evaluate(() => (window as unknown as { noyceRedrawsReset: () => void }).noyceRedrawsReset()),
  };
}
