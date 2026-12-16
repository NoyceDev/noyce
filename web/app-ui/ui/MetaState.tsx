// The right-hand state of an Overview row. An empty state ("None yet", "Not open") shows no words:
// the row dims instead, and the words stay as the tooltip and for screen readers.
export function MetaState({ text, empty, className = '' }: { text: string; empty: boolean; className?: string }) {
  if (!empty) return <span className={`meta${className ? ` ${className}` : ''}`}>{text}</span>;
  return <span className={`meta meta-empty${className ? ` ${className}` : ''}`} title={text}><span className="sr-only">{text}</span></span>;
}
