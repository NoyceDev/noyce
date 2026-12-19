import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
export const metadata = pageMetadata("/docs/media-player", "Media controls in the status bar | Noyce", "See what is playing and control it from the Noyce status bar, using your computer's own media controls.");
export default function Page() { return <DocPage path="/docs/media-player" published="2026-12-07" updated="2026-12-19" title={"Media player"} answer={"When something is playing on your computer, the status bar shows the song and artist with previous, play or pause and next. Click it for a larger player with seek, shuffle, repeat and a choice of player. It uses the operating system's media controls, so there is no sign-in."}>
<section><h2>{"Platforms"}</h2><ul><li>{"Windows: the system media sessions. Volume is not available."}</li><li>{"Linux: players that support MPRIS, through playerctl, which you need to install."}</li><li>{"macOS: Spotify and Apple Music only, without cover art."}</li></ul></section>
<section><h2>{"Privacy and settings"}</h2><p>{"Nothing is sent over the network, and track names are not logged or saved. Turn it off in Settings > Appearance > Show what is playing. The player is on the desktop only: a phone or browser connected through Remote does not show it and cannot control playback."}</p></section>
<section><h2>Related reading</h2><p><a href="/docs/workspace-layout">Workspace layout</a> · <a href="/docs/settings-reference">Settings reference</a></p></section>
</DocPage>; }
