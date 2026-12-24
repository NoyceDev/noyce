/** The product mark (web/public/noyce-mark.svg), inline so it takes the brand colour without a request. */
export function BrandMark({ className = "pm-mark" }: { className?: string }) {
  return <svg className={className} viewBox="0 0 256 256" aria-hidden="true" focusable="false"><path d="M72 24H115.81L160.48 146.74A8 8 0 0 0 176 144V24H184A48 48 0 0 1 232 72V184A48 48 0 0 1 184 232H140.19L95.52 109.26A8 8 0 0 0 80 112V232H72A48 48 0 0 1 24 184V72A48 48 0 0 1 72 24Z" /></svg>;
}
