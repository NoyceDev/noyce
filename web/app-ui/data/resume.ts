import type { Source } from './source';

export type ResumeFeedback = { state: 'waiting' | 'checking' | 'resuming' | 'resumed' | 'failed' | 'cancelled'; message: string; eligible_after?: string; mode?: string };

/** Only a server receipt establishes whether a reset continuation is armed or cancelled. */
export async function changeResume(command: Source['command'], id: string, enabled: boolean): Promise<ResumeFeedback> {
  const reply = await command({ type: 'resume_on_reset', session_id: id, enabled }, 'resume_on_reset_ack');
  const feedback = reply.resume as ResumeFeedback | undefined;
  if (!feedback?.state) throw new Error('The desktop did not confirm resume status. Refresh before retrying.');
  return feedback;
}
