import type { ReactNode } from 'react';
import { Icon } from './Icon';

/** Docs pages on noyce.dev that an Overview section can point to. */
export type DocSlug = 'tasks' | 'pull-requests' | 'workers' | 'orchestration-and-qa' | 'browser-pane' | 'devices-and-targets' | 'proof' | 'remote-ssh';

/**
 * "How this works" line at the top of an expanded Overview section: one or two plain sentences on
 * what the section is for, plus a link to its docs page. Desktop opens target=_blank links in the
 * user's browser (apps/desktop/src/links.ts).
 */
export function SectionHelp({ doc, topic, children }: { doc: DocSlug; topic: string; children: ReactNode }) {
  return (
    <p className="sec-help">
      <span>{children}</span>{' '}
      <a className="sec-help-link" href={`https://noyce.dev/docs/${doc}`} target="_blank" rel="noopener noreferrer">
        Learn more<span className="sr-only"> about {topic}</span><Icon name="external" size={12} />
      </a>
    </p>
  );
}
