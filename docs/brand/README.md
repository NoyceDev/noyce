# Noyce brand files

Noyce, the open-source Agentic Development Environment. How the name and logo may be used is in [TRADEMARKS.md](../../TRADEMARKS.md); colours and type are in [DESIGN.md](../../DESIGN.md).

| Folder | What is in it |
| :--- | :--- |
| `logo/` | The mark and the wordmark, as SVG and transparent PNG: for dark grounds, light grounds, all black and all white. |
| `icon-lime/` | The app icon inverted, finished as SVG, PNG, ICO and ICNS. `node scripts/generate-brand-assets.mjs lime` switches every platform to it; the same command without `lime` switches back. |
| `jake/` | Jake in each of his outfits, as SVG. His copper colour stays as it is. |
| `social/` | Headers, covers, profile pictures, link previews and posts, named after where they go and their size in pixels. Some headers are twice that size, so they stay sharp. |

`node scripts/make-brand-kit.mjs` draws `social/` again, and with a name (`x-header`) only that picture.

| Place | File in `social/` |
| :--- | :--- |
| GitHub: Settings, General, Social preview | `github-social-preview-1280x640.png` |
| X: header, profile picture, post | `x-header-1500x500.png`, `profile-picture-400.png`, `x-post-1600x900.png` |
| Discord: server icon, banner, invite background, event cover, bot profile | `profile-picture-1024.png`, `discord-server-banner-960x540.png`, `discord-invite-background-1920x1080.png`, `discord-event-cover-800x320.png`, `discord-profile-banner-680x240.png` |
| YouTube: channel banner, video thumbnail | `youtube-banner-2560x1440.png`, `youtube-thumbnail-1280x720.png` |
| LinkedIn: company page, your own profile | `linkedin-company-cover-1128x191.png`, `linkedin-personal-cover-1584x396.png` |
| Facebook, Reddit, Bluesky and Mastodon | `facebook-cover-851x315.png`, `reddit-banner-1920x384.png`, `bluesky-mastodon-header-1500x500.png` |
| Instagram, stories, any feed | `square-post-1080x1080.png`, `portrait-post-1080x1350.png`, `story-1080x1920.png` |
| Product Hunt thumbnail, Google Play | `product-hunt-thumbnail-240.png`, `google-play-feature-1024x500.png` |
| Links to noyce.dev | `link-preview-1200x630.png` (also `web/public/og-image.png`) |
