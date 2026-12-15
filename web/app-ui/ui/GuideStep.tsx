// One numbered step of a guided setup (Settings > Slack and Discord). The number turns into a
// check when the step is done; screen readers hear "(done)".
import type { ReactNode } from 'react';
import { Icon } from './Icon';

export function GuideStep({ n, title, done, children }: { n: number; title: string; done?: boolean; children: ReactNode }) {
  return (
    <li className="guide-step" data-done={done ? 'true' : undefined}>
      <span className="guide-num" aria-hidden="true">{done ? <Icon name="check" size={14} /> : n}</span>
      <div className="guide-body">
        <h3>{title}{done && <span className="sr-only"> (done)</span>}</h3>
        {children}
      </div>
    </li>
  );
}
