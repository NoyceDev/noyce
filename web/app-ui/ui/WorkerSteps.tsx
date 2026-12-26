// What comes after a worker finished: checks, pull request, merge. One-task workers and the
// workers of a plan show the same steps.
import { STEP_TITLES, stepBadge, type WorkerStep } from './workers';

export function WorkerSteps({ steps }: { steps: WorkerStep[] }) {
  return (
    <ol className="wk-steps" aria-label="After it finished">
      {steps.map((s) => {
        const badge = stepBadge(s.state);
        return (
          <li key={s.name} data-state={s.state}>
            <span className="wk-step-name">{STEP_TITLES[s.name]}</span>
            <span className="wk-badge" data-tone={badge.tone}>{badge.label}</span>
            {s.detail && <span className="wk-step-detail">{s.detail}</span>}
          </li>
        );
      })}
    </ol>
  );
}

/** The link to a worker's pull request; `of` names the worker where several are listed. */
export function PullRequestLink({ url, number, of }: { url: string; number?: number | null; of?: string }) {
  const label = `View PR${number ? ` #${number}` : ''}`;
  return <a className="btn sm" href={url} target="_blank" rel="noreferrer" aria-label={of ? `${label} of ${of}` : undefined}>{label}</a>;
}
