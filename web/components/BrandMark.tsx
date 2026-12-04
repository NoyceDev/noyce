/** The product mark, inline so it takes the brand colour without a request. */
export function BrandMark({ className = "pm-mark" }: { className?: string }) {
  return <svg className={className} viewBox="0 0 2048 2048" aria-hidden="true" focusable="false"><path d="M290.67 1756.53V291.47h1465.06z" /><path d="M799.39 789.88h957.95v957.95H799.39z" /></svg>;
}
