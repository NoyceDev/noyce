// What Noyce writes to its local log when a screen fails to draw. An error's own words can quote a
// chat ("Unexpected token in ..."), so only its kind and the places in Noyce's script are kept.

export interface ScreenError {
  where: string;
  kind: string;
  /** React's own error number, when it was React that refused. */
  react?: number;
  /** `file.js:line:column`, innermost first. */
  at: string[];
}

export function errorRecord(where: string, error: unknown): ScreenError {
  const { name, message, stack } = error instanceof Error ? error : { name: 'Unknown', message: '', stack: '' };
  const react = /^Minified React error #(\d{1,4});/.exec(message)?.[1];
  // Only the lines of the stack that are places: it starts with the error's words.
  const places = (stack ?? '').split('\n').filter((line) => /^\s*at |^[^\s]*@/.test(line) && !message.includes(line.trim()));
  return {
    where,
    kind: /^[A-Za-z]{1,40}$/.test(name) ? name : 'Error',
    ...(react ? { react: Number(react) } : {}),
    at: places.flatMap((line) => /([\w-]{1,60}\.js)(?:\?[^\s:]*)?:(\d{1,9}):(\d{1,9})\)?$/.exec(line)?.slice(1, 4).join(':') ?? []).slice(0, 12),
  };
}
