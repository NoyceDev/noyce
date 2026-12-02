// Loading placeholders shaped like what they stand in for, so content settles into place
// instead of a line of "Loading..." text. All shimmer together and stop for reduced motion.
import type { CSSProperties } from 'react';

const Bar = ({ w = '100%', h = 12, style }: { w?: string | number; h?: number; style?: CSSProperties }) => (
  <span className="sk" style={{ width: w, height: h, ...style }} />
);

/** Rows with an icon and a label of varying length: lists, file trees, menus. */
export function SkRows({ n = 5, icon = true }: { n?: number; icon?: boolean }) {
  return (
    <div className="sk-rows" role="status" aria-label="Loading">
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="sk-row">
          {icon && <Bar w={16} h={16} style={{ borderRadius: 4 }} />}
          <Bar w={`${[72, 54, 66, 40, 60, 48][i % 6]}%`} />
        </div>
      ))}
    </div>
  );
}

/** A conversation: a request on the right, a reply of a few lines on the left. */
export function SkChat() {
  return (
    <div className="sk-chat" role="status" aria-label="Loading the conversation">
      <Bar w="42%" h={40} style={{ alignSelf: 'flex-end', borderRadius: 14 }} />
      <div className="sk-lines"><Bar w="92%" /><Bar w="86%" /><Bar w="64%" /></div>
      <Bar w="30%" h={14} />
      <Bar w="36%" h={40} style={{ alignSelf: 'flex-end', borderRadius: 14 }} />
      <div className="sk-lines"><Bar w="88%" /><Bar w="72%" /></div>
    </div>
  );
}

/** A settings card: title and description on the left, a control on the right. */
export function SkSettings({ rows = 3 }: { rows?: number }) {
  return (
    <div className="set-card sk-card" role="status" aria-label="Loading settings">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="set-row">
          <div className="grow sk-lines"><Bar w={`${[38, 46, 30][i % 3]}%`} h={14} /><Bar w={`${[62, 70, 54][i % 3]}%`} h={11} /></div>
          <Bar w={44} h={24} style={{ borderRadius: 12 }} />
        </div>
      ))}
    </div>
  );
}

/** Insights: the summary sentence, the activity grid and a table. */
export function SkInsights() {
  return (
    <div className="sk-insights" role="status" aria-label="Adding up your usage">
      <div className="sk-lines"><Bar w="88%" h={18} /><Bar w="52%" h={18} /></div>
      <div className="sk-heat">{Array.from({ length: 7 * 26 }, (_, i) => <span key={i} className="sk" />)}</div>
      <div className="sk-lines" style={{ gap: 'var(--s4)' }}>{Array.from({ length: 4 }, (_, i) => <Bar key={i} w="100%" h={16} />)}</div>
    </div>
  );
}

/** Limit cards: a name, a bar and a reset line each. */
export function SkLimits({ n = 3 }: { n?: number }) {
  return (
    <>
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="limit-card" role="status" aria-label="Loading limits">
          <Bar w="40%" h={14} />
          <div className="sk-lines"><Bar w="100%" h={4} /><Bar w="45%" h={11} /></div>
        </div>
      ))}
    </>
  );
}

/** A short inline placeholder for a value that is still arriving, such as a count. */
export const SkInline = ({ w = 28 }: { w?: number }) => <Bar w={w} h={10} style={{ display: 'inline-block', verticalAlign: 'middle' }} />;
