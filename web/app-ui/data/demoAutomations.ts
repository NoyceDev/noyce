// The website demo's scheduled tasks and runs: kept for one visit, shaped like the desktop's answers.
import type { Job, Run } from '../screens/automations/scheduleForm';

const minutesAgo = (n: number) => new Date(Date.now() - n * 60_000).toISOString();

function nextDaily(time: string, weekdays: boolean): string {
  const [h, m] = time.split(':').map(Number);
  const now = new Date();
  for (let day = 0; day < 9; day += 1) {
    const at = new Date(now.getFullYear(), now.getMonth(), now.getDate() + day, h, m);
    if (at > now && !(weekdays && (at.getDay() === 0 || at.getDay() === 6))) return at.toISOString();
  }
  return now.toISOString();
}

export class DemoAutomations {
  private jobs: Job[] = [
    { id: 'demo-tests', name: 'Morning test run', repo: '~/code/storefront', agent: 'claude-code', prompt: 'Run the tests. If any fail, find the cause and fix it, then summarise what you changed.', trigger_kind: 'interval', repeat: 'weekdays', interval_minutes: 60, time_of_day: '09:00', paused: false, cancelled: false, next_run_at: nextDaily('09:00', true), access: 'project', ask_before_run: false, timeout_minutes: 60, missed: 'run_once', last_skip: null },
    { id: 'demo-deps', name: 'Dependency check', repo: '~/code/infra', agent: 'codex', prompt: 'Check for outdated dependencies and list the ones with security fixes.', trigger_kind: 'interval', repeat: 'interval', interval_minutes: 360, time_of_day: null, paused: false, cancelled: false, next_run_at: minutesAgo(-140), access: 'commands', ask_before_run: false, timeout_minutes: 30, missed: 'skip', last_skip: { at: minutesAgo(220), reason: 'still_running' } },
    { id: 'demo-pr', name: 'Review new pull requests', repo: '~/code/storefront', agent: 'codex', prompt: 'Review the pull request for bugs and list anything that needs a fix.', trigger_kind: 'pr_opened', repeat: 'interval', interval_minutes: 60, time_of_day: null, paused: true, cancelled: false, next_run_at: minutesAgo(0), access: 'edits', ask_before_run: true, timeout_minutes: 60, missed: 'run_once', last_skip: null },
  ];

  private runs: Run[] = [
    { id: 'run-demo-1', source: 'job', source_id: 'demo-tests', event_key: `interval:${minutesAgo(1500)}`, name: 'Morning test run', repo: '~/code/storefront', agent: 'claude-code', prompt: this.jobs[0].prompt, session_id: 'checkout', status: 'completed', created_at: minutesAgo(1500), updated_at: minutesAgo(1488), started_at: minutesAgo(1500), finished_at: minutesAgo(1488), launched: true },
    { id: 'run-demo-2', source: 'job', source_id: 'demo-deps', event_key: `interval:${minutesAgo(300)}`, name: 'Dependency check', repo: '~/code/infra', agent: 'codex', prompt: this.jobs[1].prompt, session_id: 'pipeline', status: 'stopped', created_at: minutesAgo(300), updated_at: minutesAgo(270), started_at: minutesAgo(300), finished_at: minutesAgo(270), launched: true, error: 'Stopped after 30 minutes, the time limit for this task. Open the chat to see how far it got, or give it more time in the task’s settings.' },
    { id: 'run-demo-3', source: 'job', source_id: 'demo-deps', event_key: `now:${minutesAgo(12)}`, name: 'Dependency check', repo: '~/code/infra', agent: 'codex', prompt: this.jobs[1].prompt, session_id: 'flaky', status: 'running', created_at: minutesAgo(12), updated_at: minutesAgo(1), started_at: minutesAgo(12), launched: true, needs_you: 'The agent is asking permission for something this task does not allow on its own. Open the chat to answer, or stop the run.' },
  ];

  private change(id: unknown, fn: (job: Job) => void): Job {
    const job = this.jobs.find((item) => item.id === id && !item.cancelled);
    if (!job) throw new Error('This task no longer exists. Refresh the list to see your tasks.');
    fn(job);
    return job;
  }

  private fill(job: Job, request: Record<string, unknown>) {
    Object.assign(job, {
      name: String(request.name), repo: String(request.repo), agent: String(request.agent), prompt: String(request.prompt),
      trigger_kind: request.trigger_kind, repeat: request.repeat, interval_minutes: Number(request.interval_minutes),
      time_of_day: request.repeat === 'interval' ? null : String(request.time_of_day), ask_before_run: request.ask_before_run === true,
      access: request.access, timeout_minutes: Number(request.timeout_minutes), missed: request.missed, last_skip: null,
    });
    job.next_run_at = job.repeat === 'interval' ? new Date(Date.now() + job.interval_minutes * 60_000).toISOString() : nextDaily(job.time_of_day ?? '09:00', job.repeat === 'weekdays');
  }

  /** The answer to an automation command, or null when the command is not one of these. */
  command(request: Record<string, unknown>): Record<string, unknown> | null {
    switch (request.type) {
      case 'automation_jobs_list': return { jobs: this.jobs };
      case 'automation_job_create': {
        const job = { id: `demo-${Date.now()}`, paused: false, cancelled: false } as Job;
        this.fill(job, request);
        this.jobs.push(job);
        return { job, jobs: this.jobs };
      }
      case 'automation_job_update': return { job: this.change(request.id, (job) => this.fill(job, request)), jobs: this.jobs };
      case 'automation_job_pause': return { job: this.change(request.id, (job) => { job.paused = request.paused === true; }), jobs: this.jobs };
      case 'automation_job_cancel': this.change(request.id, (job) => { job.cancelled = true; }); return { jobs: this.jobs };
      case 'automation_job_run': {
        const job = this.change(request.id, () => undefined);
        if (job.paused) throw new Error('This task is turned off. Turn it on, then try again.');
        if (this.runs.some((run) => run.source_id === job.id && ['queued', 'running', 'waiting_for_agent'].includes(run.status))) throw new Error('The previous run of this task is still going. Wait for it to finish, or stop it in Runs.');
        const run: Run = { id: `run-${Date.now()}`, source: 'job', source_id: job.id, event_key: `now:${Date.now()}`, name: job.name, repo: job.repo, agent: job.agent, prompt: job.prompt, session_id: 'checkout', status: job.ask_before_run ? 'awaiting_approval' : 'running', created_at: new Date().toISOString(), updated_at: new Date().toISOString(), started_at: new Date().toISOString(), launched: !job.ask_before_run };
        this.runs.push(run);
        return { run };
      }
      case 'automation_runs_list': return { runs: this.runs };
      case 'project_trust_get': return { trust: 'edits' };
      case 'automation_run_action': {
        const run = this.runs.find((item) => item.id === request.id);
        if (!run) throw new Error('Run not found');
        if (request.action === 'start') Object.assign(run, { status: 'running', launched: true, started_at: new Date().toISOString() });
        else Object.assign(run, { status: 'stopped', needs_you: null, finished_at: new Date().toISOString(), error: 'Stopped by you.' });
        return { run };
      }
      case 'worktree_status': return { worktree: { exists: true, archived: false } };
      case 'worktree_merge': return { message: 'This is a demo. Download Noyce to merge a run’s changes into your project.' };
      case 'worktree_discard': return { message: 'This is a demo. Download Noyce to discard a run’s changes.' };
      default: return null;
    }
  }
}
