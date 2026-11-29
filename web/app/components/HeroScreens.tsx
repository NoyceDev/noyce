/* eslint-disable @next/next/no-img-element -- the screenshots are already sized WebP files, so a plain img with explicit dimensions is the lightest option */
/** The real app, captured from the demo build: desktop and phone, in the page's current theme. */
function Shot({ name, width, height, alt, priority = false }: { name: string; width: number; height: number; alt: string; priority?: boolean }) {
  return <>
    <img className="sp-shot-dark" src={`/screens/${name}-dark.webp`} width={width} height={height} alt={alt} loading={priority ? "eager" : "lazy"} fetchPriority={priority ? "high" : "auto"} decoding="async" />
    <img className="sp-shot-light" src={`/screens/${name}-light.webp`} width={width} height={height} alt="" aria-hidden="true" loading="lazy" decoding="async" />
  </>;
}

export default function HeroScreens() {
  return <figure className="sp-hero-screens">
    <div className="sp-screen-desktop">
      <Shot name="chat" width={1280} height={800} priority alt="Gnomcode desktop app: a sidebar of projects and chats from different agents, a conversation with an agent, and an overview panel with the terminal, changes and files." />
    </div>
    <div className="sp-screen-phone">
      <Shot name="phone-insights" width={390} height={800} alt="Gnomcode on a phone: usage for the last 30 days, then the limits of Claude Code, Codex and Antigravity." />
    </div>
    <figcaption>The real app, on your computer and on your phone.</figcaption>
  </figure>;
}
