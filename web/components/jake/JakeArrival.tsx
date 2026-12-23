/** How he got here. Flies past once while the page opens (see "entrances" in jake-page.css) and is gone after that. */
export default function JakeArrival() {
  return <div className="jk-ufo" aria-hidden="true"><svg viewBox="0 0 120 62">
    <path d="M36 28C36 12 46 4 60 4s24 8 24 24z" fill="#8fb7be" />
    <path d="M45 22c1-6 4-9 9-11" fill="none" stroke="#fff" strokeWidth="3.4" strokeLinecap="round" opacity=".8" />
    <rect x="4" y="26" width="112" height="20" rx="10" fill="#e8e2d8" />
    <path d="M4 36a10 10 0 0 0 10 10h92a10 10 0 0 0 10-10z" fill="#bdb5a8" />
    <path d="M38 46h44l-7 9a6 6 0 0 1-5 2H50a6 6 0 0 1-5-2z" fill="#8b8478" />
    {[24, 48, 72, 96].map((x) => <circle key={x} cx={x} cy="36" r="4" fill="#dd9064" />)}
  </svg></div>;
}
