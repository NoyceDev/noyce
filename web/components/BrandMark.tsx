/** The product mark, inline so it takes the brand colour without a request. */
export function BrandMark({ className = "pm-mark" }: { className?: string }) {
  return <svg className={className} viewBox="0 0 2048 2048" aria-hidden="true" focusable="false"><path d="M291.47 291.47 L1146.09 291.47 L1146.09 973.64 L657.74 485.29 L657.74 1756.53 L291.47 1756.53Z" /><path d="M1756.53 1756.53 L901.91 1756.53 L901.91 1074.36 L1390.26 1562.71 L1390.26 291.47 L1756.53 291.47Z" /></svg>;
}
