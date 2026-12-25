---
name: noyce
description: Calm, conversation-first workspace for AI coding agents; datasheet precision for numbers.
colors:
  primary-dark: "#c9f24b"
  primary-text-dark: "#c9f24b"
  on-primary-dark: "#0a0d02"
  primary-light: "#33450a"
  on-primary-light: "#ddf686"
  attention-dark: "#f2b544"
  attention-light: "#8a5300"
  canvas-dark: "#000000"
  surface-dark: "#050505"
  surface-raised-dark: "#0d0d0d"
  overlay-dark: "#151515"
  border-dark: "#1c1c1c"
  border-strong-dark: "#2c2c2c"
  text-dark: "#f5eee5"
  text-secondary-dark: "#ddd6cc"
  text-muted-dark: "#aba49b"
  canvas-light: "#f6f6ec"
  surface-light: "#fcfcf6"
  surface-raised-light: "#ffffff"
  border-light: "#dedfce"
  border-strong-light: "#b3b59c"
  text-light: "#14180a"
  text-secondary-light: "#2c3220"
  text-muted-light: "#565b47"
  ok-dark: "#bcd1c1"
  warn-dark: "#e3b65e"
  danger-dark: "#ff7a8f"
  ok-light: "#2f6b4a"
  warn-light: "#8a5300"
  danger-light: "#b0123a"
  brand-lime: "#c9f24b"
  on-lime: "#0a0d02"
  brand-moss: "#33450a"
  secondary-dark: "#55720f"
  secondary-light: "#4c650c"
  selected-dark: "#1c220b"
  selected-light: "#e9f2c8"
  jake-copper: "#dd9064"
  lime-scale: ["#f8fde3", "#eefabf", "#ddf686", "#c9f24b", "#aedb2a", "#8cb518", "#6a8b10", "#4c650c", "#33450a", "#1f2b08", "#111904"]
  sage: "#bcd1c1"
  cream: "#f5eee5"
  icon-tile: "#000000"
  heat-dark: ["#0d0d0d", "#1f2b08", "#4c650c", "#8cb518", "#c9f24b"]
  heat-light: ["#edeedd", "#ddf686", "#aedb2a", "#6a8b10", "#33450a"]
typography:
  family: "Inter (self-hosted), -apple-system, Segoe UI, sans-serif"
  display-family: "Geist (self-hosted), Inter, sans-serif"
  mono-family: "JetBrains Mono (self-hosted), ui-monospace, Consolas, monospace"
  mono: "JetBrains Mono (self-hosted), for code, commands and terminals only"
  display: { fontSize: "clamp(40px, 4.3vw, 56px)", fontWeight: 600, letterSpacing: "-0.03em" }
  title: { fontSize: "15px", fontWeight: 600, letterSpacing: "-0.01em" }
  section: { fontSize: "16px", fontWeight: 600 }
  page-heading: { fontSize: "20-22px", fontWeight: 600 }
  body: { fontSize: "14px", lineHeight: 1.6 }
  conversation: { fontSize: "14px", lineHeight: 1.7 }
  control: { fontSize: "13px", fontWeight: 500 }
  data: { fontSize: "12px", fontVariantNumeric: "tabular-nums" }
  column-head: { fontSize: "11px", fontWeight: 600, letterSpacing: "0.05em", textTransform: "uppercase" }
  spec-value: { fontSize: "28px", fontWeight: 600, letterSpacing: "-0.02em" }
rounded:
  code: "4px"
  control: "8px"
  card: "10px"
  popover: "10px"
  dialog: "14px"
  composer: "14px console, 16px Remote"
  bubble: "16px with a 6px tail corner"
spacing:
  tight: "4px"
  small: "8px"
  control: "12px"
  regular: "16px"
  section: "24px"
  wide: "32px"
  large: "48px"
  spacious: "64px"
controls:
  page-action: "36px high, 0 14px padding"
  dense: "32px high, 0 10px padding (history column, conversation header, banners, tools pane, menus)"
  touch: "44px minimum at 899px and below or on coarse pointers"
  icon-only: "square, ghost, accessible name"
---

# Design System: noyce

## Overview

**Creative North Star: "Datasheet, conversation first."** Redesign of 2026-11-25, with the Lime & Moss palette applied on 2026-12-24. Owner brief: replace the visual world, cover the whole app including marketing. Owner pin: simple and functional like the Claude app on a phone. The world comes from a component datasheet, where every number is a specification with its condition stated. It lends type, palette, density and one signature move; navigation and controls stay platform-standard.

Noyce keeps its lowercase wordmark; its mark is a letter N cut from a rounded square. Interface chrome is calm: true black (dark) and pale paper (light) grounds, hairline rules, lime (moss on light) for the brand, the main action, links and focus, a darker moss for switches and selection, amber for what needs the user, and Inter throughout (Geist for display type). The activity heat ramp runs from the ground into lime.

**Signature: the spec row.** Metrics read as an 11px uppercase column head, a tabular value, a smaller unit and, when a number is not exact, that in plain words or as a ~. There are no trust badges. Used for Insights totals, status bar limits, the conversation header and the site's illustrative tour.

**Key Characteristics:**

- One brand colour (lime on dark, moss on light) for focus, links and the one main action of a screen, and a darker moss (`secondary`) for switches, selection and quiet buttons; state colours only where they carry meaning.
- Inter for the interface and site voice, Geist for display type; monospace only for code, commands and terminals.
- Flat at rest with one shadow for floating layers; hairlines organise content.
- Shape tells function: chevrons disclose, carets open menus and pickers, three dots open overflow, arrows navigate.

## Colors

`web/app/noyce-tokens.css` is the runtime source; the frontmatter records its values. Pairings meet WCAG 2.2 AA in both themes (text at least 4.5:1).

### Primary

- **Primary** (`primary-dark` / `primary-light`) is the control colour. Text on it uses `on-primary`. **Attention** (amber) marks what needs the user.
- **Activity heat ramp** runs from the raised neutral to lime in five steps (to moss on light), so activity reads as the brand colour. Its legend labels the scale; colour never stands alone.
- **Lime** (`brand-lime`) is the mark colour on dark grounds, always with near-black (`on-lime`) on top of it; on light grounds the mark and actions turn **moss** (`brand-moss`), because lime is not readable there. **Secondary** moss fills switches and quiet buttons. **Copper** (`jake-copper`) belongs to Jake alone: his body, never a control, state or mark. Sage (`sage`) is the calm success tone.

### Secondary

- State colours (`ok`, `warn`, `danger`) carry status and always pair with a text label. `danger` marks destructive actions: outlined in menus and lists, filled only in the confirming step.

### Neutral

- Canvas, surface, raised and overlay form a four-step ladder: rail and history on canvas, the work pane on surface, controls and user bubbles on raised, menus and dialogs on overlay.
- In dark the canvas is true black (#000000), so no surface carries a tint: panels, controls and menus step up in neutral greys and hairlines keep them apart.
- Hover, pressed and selected are shared tints (`--sp-hover`, `--sp-pressed`, `--sp-selected`), so every control responds the same way.

**The Foreground Pair Rule.** A control's foreground and background switch theme together; never carry a light foreground onto a light fill or the reverse.

Status and numeric trust remain separate from colour. Use short human-readable statuses such as Running, Waiting, Idle and Ended. Declare numeric provenance at section or column level and label estimated money visibly. Colour never substitutes for the label.

## Typography

Inter (self-hosted, no remote font request) is the application and site family, with Geist for display headings, with `cv05`/`cv08` for an unambiguous l and I in paths and tabular numerals for aligned metrics. Monospace is reserved for code, executable commands and terminals and is never decoration for labels or navigation.

- **Display:** marketing headlines only.
- **Titles:** 15px semibold for the toolbar and conversation title; 16px for section heads; 20-22px for Settings and Account page headings.
- **Body and conversation:** 14px; conversation leading 1.7.
- **Column heads:** 11px uppercase with 0.05em tracking, for spec labels and grouped list heads only. No kicker or eyebrow labels above headings.
- **Controls:** 13px medium, sentence case.

**The Task Before Chrome Rule.** Application headings identify the current task; they do not repeat a marketing hero above it.

## Layout

Use the established spacing rhythm in frontmatter. Marketing content remains centered around a 1200px maximum, with narrower mobile gutters. Open sections and aligned grids separate content without introducing a floating card for every group.

The local and account web consoles occupy a bounded viewport. A compact desktop primary rail (64px) expands only through its toggle (176px), pushing content rather than covering it. Workspace history owns an independent resizable column (260px by default, 220-440px within desktop layouts). The page toolbar is a separate row (52px); notices flow beneath it within a bounded scrolling region. Page chrome, history, transcript and tools each own their available space, without adding document scrolling.

At compact widths (899px and below), labeled bottom navigation (56px) replaces the desktop rail and history opens as a full-work-area drawer above it. Selecting a session or New closes the drawer. Compact interactive targets are at least 44px; short landscape windows arrange history controls across a small grid, preserving space for the scrollable list. The compact page toolbar is 48px. On a phone (760px and below) with a chat open, the top bar holds only the sidebar toggle, the chat title (which takes the remaining width and truncates), the overview toggle and the chat's three-dot overflow menu; search and the connected computer move into that menu; with more than one paired computer the menu lists each one and switches to it in one tap. The bar grows by the top safe-area inset and pads by the side insets. Phone menus, including the chat and Git menus, open as titled bottom sheets with a close button over a dimmed backdrop, inset from every safe-area edge. Electron adds its own titlebar above the same layout, rather than changing page composition.

The conversation transcript takes the remaining workspace height and scrolls independently above its composer. Both use a readable maximum width (800px). The Tools control opens an anchored overview menu; a selected tool docks beside the conversation at a preferred 560px, resizable from 360px to 960px and bounded to 55% of the available workspace width. Resize handles support pointer dragging, arrow keys and Home reset; overlay tools hide their resize handle. When the workspace container is 880px or narrower, that tool occupies the conversation area instead of squeezing it. Workspace resources have independent pane identities in a logical grid of up to nine rows and nine columns. Workspace shells and hosted agent terminals initially group as tabs; dragging a tab to another pane edge detaches that same running resource. Multiple file editors and browser previews can remain visible together. Resize feedback highlights the existing pane edge on hover, keyboard focus, and drag, without a second gutter line. Controls inherit one shared height within each toolbar or form row; vertical form controls share their column width and token-based spacing. File navigation stacks above the preview below a 600px tool-content width. Remote retains its own encrypted data adapter and bounded visual-viewport treatment; its transport and permissions remain separate from account snapshots.

The new chat screen centres a greeting and the composer; limits show in the status bar and in Insights. Insights owns reporting periods, refresh, activity and cost information. Insights content can extend to 1440px; Settings uses a 1200px maximum with a 200px category column, switching to its section selector below 1100px. Unknown values and estimates remain explicit. Route-specific capability and security behavior belongs in the product specification rather than this visual system.

The landing tour preserves its compact illustrative overview: three KPIs, a short chart and short activity rows. Full daily grids and session details belong in the relevant tour views. Keep KPI labels, values and trust aligned; narrow tour rows omit a column consistently rather than changing tracks per row.

## Elevation & Depth

Flat surfaces and hairlines provide the default depth; cards declare a border, never a border plus a wide shadow. Menus, popovers, dialogs, toasts and the Remote composer use the overlay surface and the single popover shadow. Dialogs sit over a theme-aware scrim and enter with one 180ms rise, which reduced motion removes.

**The Flat At Rest Rule.** Elevation communicates a floating interaction layer, not decoration behind content.

## Shapes

Controls use the 8px control radius; cards and popovers 10px; dialogs 14px; composers 14-16px; user bubbles 16px with a 6px tail corner. Segmented controls (theme, conversation filters) use a raised track with a surface thumb. Grid cells, dividers and reporting rows keep straight edges. Borders remain 1px.

The canonical logo is the letter N cut from a rounded square, from `web/public/noyce-mark.svg`: 48-unit corners on a 208-unit square, two wedges at 20 degrees with 8-unit rounded tips, and nothing inside the cuts. One drawing serves every size. It is lime on dark grounds and moss on light ones, because lime is not readable on white. App icons (`web/public/noyce-icon.svg`) are a lime N on a black tile with rounded, transparent corners; platforms that cut the corners themselves (iOS, Android, maskable) get the full square. Platform icons are generated by `scripts/generate-brand-assets.mjs`. The inverted icon, a black N on a lime tile, is kept finished in `docs/brand/icon-lime/`; `node scripts/generate-brand-assets.mjs lime` switches every platform to it.

## Components

### Buttons and fields

One control scale: page actions are 36px high with 14px side padding; dense panes (history column, conversation header, banners, tools pane, menus) use 32px with 10px; every control is at least 44px at 899px and below or on coarse pointers. Labels and icons centre on one axis with a 6px gap. Primary is filled with the action colour, secondary an outlined surface, and ghost controls (header tools, icon-only buttons) stay transparent until hover. Destructive actions are outlined in danger and filled only in the confirming step. Pressed state applies immediately; disabled controls drop to 50% with a not-allowed cursor.

Focus is a 2px outline in the focus colour with a 2px offset on every interactive element. Composers show focus once, on the outer frame; the editor inside has no outline or border. Fields use the surface fill with the strong border; placeholders use muted text at full opacity. Binary settings are switches (a styled native checkbox that falls back to the system control in forced colors). Never render missing values as `undefined` or `NaN`.

Accessible names contain the visible label (WCAG 2.5.3): a button that shows "Tools" is named Tools, and the limits trigger reads "Remaining limits:" followed by its visible text. Scrollable regions are keyboard focusable. An axe-core WCAG 2.2 AA audit (in `web/e2e/app.spec.ts`) runs on every console view in both themes at desktop and phone widths.

### Navigation and theme

Marketing headers carry Product, Agents, Jake, Docs, Changelog, GitHub, an account link and Download. Log in/Console is the primary action. Desktop places secondary Download to its left; phone headers keep the account action visible and put Download in the menu. The landing hero illustrates a concise conversation handoff between agents. Its full-width moving agent strip remains a separate section, with a static reduced-motion fallback; usage reporting stays in the lower product tour. The account link shows Console and opens it directly for a signed-in user; a signed-out user sees Log in. Mobile menus originate beneath their trigger, expose expanded state, dismiss on Escape and restore focus.

Application navigation uses New chat, Jake, Tasks, Running, Insights, Automations and Settings in the left rail, above the project and chat list, and a compact current-view toolbar. Settings contains theme, account and devices. Theme is a three-option segmented radio group (System, Light, Dark) with arrow-key selection. The app is Dark until the person chooses; System is a saved choice and follows the OS. The saved mode, background and text size apply before first paint. Light and Dark each have a preset (Noyce's own or a plugin's), background, foreground and accent; `lookColors()` in `web/lib/theme.ts` derives every surface from them and moves a colour only as far as its text needs to stay readable. The marketing footer retains its small theme control; Auth's phone menu also exposes it.

Desktop rail: its button pins the sidebar open (taking layout space) or unpins it. Unpinned, pointing at the rail for a moment, or moving keyboard focus into it, opens the full sidebar over the workspace without reflowing it; leaving with both pointer and focus closes it, and Escape closes it. The pinned state is announced and persisted. Touch and phone layouts never depend on hover. Its tab orientation is vertical on desktop and horizontal in compact bottom navigation. Shared state transitions use the recorded easing and duration; remove nonessential looping or travel for reduced motion while preserving clear state changes. The supported-agent strip becomes a static wrapping list in reduced motion. Workspace itself avoids an entry transform that would offset the fixed drawer.

### Reporting containers and badges

Reporting uses hairline grids, divided rows and truthful unavailable states. Repeated trust badges are replaced by plain-language section labels and a source-details disclosure. Keep labels separate from values and align comparable rows. Shared thin scrollbars follow theme surfaces and text tones; forced-colors restores the system scrollbar palette. Dense populated metadata tables may use an explicit scroll container; empty-state text must fit the phone without horizontal scrolling.

### Conversation bubbles and composer

User prompts align right on a bordered neutral surface. Agent replies align left directly on the conversation surface, with metadata beneath the reply. Submission provides optimistic user and waiting feedback. Reconcile that feedback with recorded history without duplicating messages; failed delivery preserves the draft. Keep user prompts literal. Replies may render the supported safe Markdown subset, with headings, lists, links, code and tables fitting the bubble. Long code lines wrap without changing copied text; simple tables fit their width, while wide phone tables become labeled rows. Bubble content must not require sideways scrolling.

The composer separates a scrollable editor region from its fixed model, attachment and Send toolbar. Text grows within the available editor region; the toolbar never joins that scrolling area. Short compact landscape windows preserve an editor region of at least 44px, reduce the field height and omit message-count-only status and keyboard-help copy when needed to retain input and Send. Focus is shown once, on the outer composer: its existing 1px border changes to the theme accent with no shadow. The inner textarea has no separate rectangular outline or shadow. Local and Remote composers share this treatment. The provider/model control belongs beside the composer, groups choices by provider and includes each provider's default model. Selecting a model requests the change immediately within the same visible conversation. Distinguish the request from agent-observed confirmation using centered status text and a centered timestamp, without side rules. Keep CLI commands, session IDs and generated continuation briefings out of ordinary chat. Preserve the title, history, selection and draft across provider switches. Saved supported chats offer Resume conversation on desktop and mobile; mobile requires the laptop and Noyce online. Conversation headers show compact remaining-limit readings with source details available on demand, refreshed with incoming observations; unknown and older readings remain explicit. Handoff also supports a workspace outside Git. Put secondary session actions in an anchored menu. Keep per-session drafts and delivery feedback independent of history updates, and preserve the reader's position when new messages arrive. The workspace path field includes a compact geometric folder control rather than a separate bulky button. A same-workspace xterm pane keeps interactive terminal controls beside the conversation; preserve its terminal rendering and keyboard behavior rather than presenting it as chat output.

### Jake

Jake's screen is one lasting conversation: his bubbles left, the person's right, both filled, with one header, a floating message box and a fade beneath it only while the chat scrolls. He is drawn from `web/lib/jake-outfits.ts` and `web/lib/jake-motion.ts` and never redrawn. His costume and mood come from the real state of his tasks, decided in Rust; they move, respect reduced motion, and are never the only sign that he needs someone. Small marks (chat list, tray) stay plain.

### Settings, pairing and feedback

Settings uses open sections and aligned action groups. Advanced settings use disclosures. Account connection distinguishes account state from publication state, masks the desktop token field, names the actual web action, and offers a separate Disconnect action when connected.

Devices is one account-wide screen. Before linking a native app through either sign-in or browser-account transfer, show the existing confirmation modal explaining that every current and future device signed into the account can access this native app's available conversations and supported controls. Cancel submits nothing. After confirmation, phones and browsers connect automatically without approval steps or code fields. Existing links require this new confirmation before broader access is enabled. Devices shows each native app's availability and can disable that host for every signed-in device. Re-enabling on native uses the same disclosure. Approval does not expire with updates or inactivity. Keep connection availability separate from account permission, preserve drafts during bounded recovery, and never expose credentials or proof material.

Remote history without a live Noyce-controlled agent offers Resume conversation where supported, otherwise Read-only history and New conversation. Mobile chat uses direct conversation-list, new-chat and desktop-connection controls; no generic Actions menu. Desktop connection and model selection use separate labeled bottom sheets with close controls. Keep model selection beside the composer. During reconnection, retain visible chat and the draft, disable delivery, and offer Try again plus Dashboard/Profile navigation without requiring the user to forget their desktop. The desktop-folder dialog scrolls its directory list independently while Cancel and Use this folder remain in a fixed footer.

Confirmation dialogs describe the action and consequence, focus Cancel initially, use an explicit action label and cancel on Escape. Ordinary feedback uses a dismissible app notice rather than a blocking browser alert.

### Command snippets

Commands keep an integrated clipboard icon with a 44px target, an accessible name, keyboard focus and visible success/failure feedback. Copy the exact displayed command. Long snippets safely wrap or use a deliberate code container while the copy control remains visible.

### Empty states

A place with nothing in it uses `EmptyState` (`web/app-ui/ui/Primitives.tsx`), in one of three sizes: `fill` in the middle of a screen or pane that is empty as a whole, `block` at the head of a list on a page, `inline` for one quiet line in a menu or section. The first two say what will show there and carry the one useful next action, if there is one; an inline one is undecorated. Only `fill` takes an icon, and it is an icon the place already has. Jake is shown only where the place is his.

Say which of these it is, in different words: nothing yet ("No runs yet"), nothing matches ("No chats match", with the way to clear the filter), or not available here ("Downloads need Noyce Desktop"). A read that failed is never an empty state: it is `LoadError`, with the reason and a retry. Until the first read ends, show the loading rows, so an empty state never flashes before the content.

### Reporting and workspace primitives

The runtime token file owns the 4-64px spacing scale and application type roles. Reporting cards use the panel radius, controls the restrained control radius, and meters the small meter radius. Provider cards are collapsed disclosures with a monochrome provider mark, current summary, status label and optional command or recovery action. Session rows keep the title above agent/status metadata and a timestamp; their separate action control uses the shared geometric SVG treatment. Filters and selected tabs use a neutral raised fill rather than a new accent color.

Keep numeric trust at the section or value that needs it. Meter state, descriptive statuses, source disclosures and explicit empty/error/loading states remain separate from decoration. Use a small component vocabulary across New chat, Workspace, Insights, Automations and Settings; preserve distinct states without repeating a floating container around each subsection.

## Do's and Don'ts

### Do:

- **Do** use the canonical mark, the action colour and theme-specific foreground/background pairs.
- **Do** use restrained control corners, aligned action groups and visible keyboard focus.
- **Do** keep application chrome compact and make mobile conversation content fit its bubble.
- **Do** label unknown values and numeric trust accurately, preserving the Rust-owned reporting boundary.
- **Do** verify both themes, narrow layouts, open menus, dialogs and actual loading/error states.

### Don't:

- **Don't** use emojis, oversized pills, decorative gradients or color-only status indicators.
- **Don't** restore the oversized console hero, duplicate top navigation or debug-style action toolbar.
- **Don't** turn ordinary dashboard sections into nested floating cards.
- **Don't** use monospace for labels, navigation or decoration; it is for code, commands and terminals.
- **Don't** infer release readiness, physical-device support or security certification from design captures.
