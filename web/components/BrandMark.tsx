/** The product mark's small-size cut (web/public/noyce-mark-small.svg), inline so it takes the brand colour without a request. */
export function BrandMark({ className = "pm-mark" }: { className?: string }) {
  return <svg className={className} viewBox="0 0 256 256" aria-hidden="true" focusable="false"><path d="M67.13 220 V85 A4 4 0 0 1 74.6 83 L140.27 196.75 A51.5 51.5 0 0 0 236.37 171 V36 H188.87 V171 A4 4 0 0 1 181.4 173 L115.73 59.25 A51.5 51.5 0 0 0 19.63 85 V220 Z" /></svg>;
}
