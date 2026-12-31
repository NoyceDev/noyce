# Guest access to a running Noyce host

Status: View and Suggest are built; the levels that let a guest prompt an agent are not. Not security certified. Research date: 2026-12-30, revised 2026-12-31.
Owner request: invite another person to actually use the app and its agents through a browser, with owner-controlled access.

## Access levels (decided 2026-12-31)

The owner decides, for each person, how much access that person gets. This section replaces the two execution modes and the delivery plan below wherever they differ.

| Level | What the guest can do | Does Noyce enforce it |
| --- | --- | --- |
| **View** | Read the chosen chats, live | Yes. Nothing a guest sends reaches an agent. |
| **Suggest** | View, and write prompts that wait for the owner's yes | Mostly. The owner is the check: a harmful prompt they accept still runs. |
| **Work, isolated** | Prompt agents freely on a computer or VM that holds only what is shared | Yes, by the machine and not by Noyce. |
| **Full trust** | Prompt agents freely on the owner's own computer | No. An agent runs as the owner and can read `daemon.json`, so this equals handing over the computer. Say exactly that before it is turned on. |

New invitations start at View and end after 24 hours. Other choices (which chats, expiry) belong to the invitation. Under Full trust any finer switch is a preference, never described as protection.

### Order

1. **View and Suggest**, for chosen chats. They need no isolation and no provider answers, because only the owner ever prompts an agent.
2. **Work, isolated**, after the provider terms for guest prompts are settled for each agent.
3. **Full trust**, last, behind its own warning.

### How the first step is built

- **A connection of its own.** A guest never reaches `remote.rs`'s connection handler or its dispatcher. `guest_link.rs` answers a closed list of commands and builds every internal request itself from checked values, so a command added to the dispatcher later is not open to guests. This replaces threading an actor through every existing command, which is needed only once guests prompt agents directly.
- **No account and no directory.** The invitation link carries the relay room, the computer's public key and a one-time secret in the URL fragment, which browsers do not send to a server. The guest's browser meets the computer in that room, over the encryption Remote already uses. Nothing is added to Supabase and nothing about guests is stored in an account.
- **The owner lets each person in.** Whoever opens the link first asks to join with a name; both sides show the same six-digit code derived from the encrypted channel, and the owner compares it before accepting. The name is what the guest typed and is shown as such. The link works once.
- **After that the device is known by its key.** The guest's key pair stays in that browser. The channel is derived from it and a fresh nonce, so only that browser can open it again.
- **Every request is checked against the current grant** in the database: accepted, not expired, not revoked, and the chat among those chosen. Revoking also closes the connection.
- **Suggestions are stored on the owner's computer** until accepted or declined, at most 20 waiting for each guest. An accepted one is sent as the owner's own message.

## Recommended product

Add **Invite to use** to a chat and a project. Invitees sign in using their own Noyce account, redeem a single-use invitation, and use the existing console with a guest data source. The host stays online and runs the work. No installation or owner-account sign-in is required for the guest.

The first release supports selected-chat participation and new chats in explicitly selected projects. A guest can send prompts, see streaming replies, upload attachments, answer questions, and request agent work. Owners control agents/models, execution policy, concurrency, expiry and access revocation. Tool approval is a separate permission from sending prompts. Owner-only application settings remain unavailable.

Do not build anonymous executable public links, invitation delegation, organization administration, billing resale, multiplayer text editing, direct network connections or a new cloud agent service in this change. Read-only transcript export remains a separate product feature.

Two execution modes must be named honestly:

1. **Trusted collaborator:** work runs in the owner's existing environment under the agent's configured permissions. Selected-chat access restricts Noyce APIs; it does not confine arbitrary shell execution or promise secrecy from an executable agent. Require an explicit owner acknowledgment before enabling execution. Starting with existing chats belongs in this mode.
2. **Isolated execution:** guest work runs in a dedicated execution environment with separately configured provider access, tools, files and network. This is the mode for enforcing a project boundary against guest-directed code. Initially use a dedicated host/VM running the existing daemon; automated local VM/container provisioning is a later implementation, not an assumed existing capability.

Ship trusted collaboration as an explicit opt-in pilot only after its gates pass. Do not label it a sandbox. Restricted execution becomes generally available only on runner combinations that pass isolation acceptance.

## Comparable products and what to take from them

These are documented behaviors, not hands-on acceptance tests. Availability and plan restrictions may change.

| Product | Verified behavior | Design implication |
| --- | --- | --- |
| Codex | Local-thread sharing is a read-only snapshot; recipients do not gain computer or project access. Cloud offers reusable environments and a separate workspace per task. | Keep transcript sharing distinct from runnable access. Reuse environments while separating task state. |
| Claude Code | Cloud and Remote Control session links let others read conversations and subsequent messages. Shared contents can include tool output and sensitive material. Remote Control continues local execution across devices. | Show exactly what history a grant exposes. Do not interpret readable session sharing as executable guest access. |
| Antigravity / agy | Remote Control drives desktop/CLI from browser or mobile signed into the same Google account. Knowledge Work docs say there is no public chat-sharing link. | Existing self-access is not evidence of cross-account guest authorization. The two documented surfaces have different sharing descriptions. |
| Replit | Invitees actively use Agent in a project, see project history, consume the project's credits and can work in separate task copies. Owners can revoke access. | Closest product match: independent guest chats, clear payer, conflict-aware integration. |
| Lovable | Project/workspace invitations, roles, real-time updates and owner-workspace credits. | Project scope should be explicit; an invite must not silently imply whole-host access. |
| VS Live Share | Host/guest collaboration, guest admission/removal and end-to-end encrypted relay transport. | Reuse Noyce's host/guest topology; separate discovery from content and execution authority. |
| GitHub Codespaces | Preview ports have separate private/organization/public visibility controls. | Sharing a chat must not automatically expose every application port. |
| Cursor | Its December 2025 changelog documents read-only shared agent transcripts and forks. The old documentation URL now redirects to a broader product page. | Treat this as historical evidence, not a verified current executable-sharing feature. |

Sources:

- [Codex thread snapshots](https://learn.chatgpt.com/docs/get-started-with-chatgpt)
- [Codex Cloud environments](https://learn.chatgpt.com/docs/cloud)
- [Claude Code session sharing](https://code.claude.com/docs/en/share-sessions)
- [Claude Code Remote Control](https://code.claude.com/docs/en/remote-control)
- [Antigravity Remote Control](https://antigravity.google/docs/remote-control/)
- [Antigravity Knowledge Work sharing](https://antigravity.google/docs/learn/knowledge-work/)
- [Antigravity permissions](https://antigravity.google/docs/permissions/)
- [Replit invitations](https://docs.replit.com/build/invite-teammates)
- [Lovable collaboration](https://docs.lovable.dev/features/collaboration)
- [Live Share security](https://learn.microsoft.com/en-us/visualstudio/liveshare/reference/security)
- [Codespaces port visibility](https://docs.github.com/en/codespaces/developing-in-a-codespace/forwarding-ports-in-your-codespace)
- [Cursor historical announcement](https://cursor.com/changelog/enterprise-dec-2025)

## Existing architecture and exact integration points

| Existing implementation | Reuse | Required change |
| --- | --- | --- |
| `crates/daemon/src/remote.rs`: `CommandOrigin`, `dispatch_with_origin`, `dispatch_request`, connection handler special cases | Shared command execution and streaming | Origin currently distinguishes only Local/Remote. Add explicit authenticated actor context and authorize before receipts, direct handlers and dispatch. |
| `crates/daemon/src/remote_scope.rs` | Existing resource resolution, real-path checks and owner Remote visibility | Guest grants must be independent. Never inherit headless all-chat exposure or account-device powers. |
| `crates/daemon/src/account_devices.rs` | Multiple per-device `RemoteManager` rooms, cancellation and remembered trust lifecycle | Separate guest-room manager and trust namespace. Do not add guests as owner account devices. |
| `crates/daemon/src/remote_trust.rs`, `crates/core/src/remote_crypto.rs` | Existing established encrypted transport | Bind authenticated guest session to a grant using the existing transport/library mechanisms; version the application handshake. No new cryptographic construction. |
| Both `workers/remote-relay/src/index.mjs` and `workers/remote-relay/fly/server.mjs` | Opaque two-peer rooms, frame limits; Fly also bounds peer buffering | One room per guest device. No multi-guest ciphertext broadcast or relaxed room membership. Test both deployments. |
| `crates/daemon/src/remote_lane.rs` | Independent request tasks, per-chat ordering, priority replies, bulk cap 16 and waiting cap 256 per link | Add guest and host-wide admission limits, bounded bytes, fair execution scheduling and revocation cancellation. Per-link caps alone multiply with guests. |
| `crates/daemon/src/receipts.rs`, `crates/store/src/receipt.rs` | Durable deduplication, uncertain outcomes and request hashes | Scope guest receipts by principal and grant as well as resource/action. Authorize before returning cached results. Retain existing owner keys for compatibility. |
| `crates/daemon/src/spend_watch.rs` | Existing log-derived per-chat cost warning/stop behavior | Add grant-level admission accounting without treating retrospective log estimates as prepaid credit or an exact hard cutoff. |
| `crates/daemon/src/changes.rs`, `remote_terminal.rs`, writing streams | Live updates and terminal output | Filter events by current actor/resource permission before serialization and enqueue. Generic reload notices must not include unrelated IDs. |
| `crates/daemon/src/project_trust.rs`, `crates/pty/src/lib.rs` | Agent-specific launch settings | Compute effective permissions as the intersection of host, grant, runner and provider capabilities. Guest cannot change global project trust or request SkipAll. |
| `crates/daemon/src/approvals.rs`, `crates/pty/src/acp_approvals.rs` and provider protocol hosts | Existing approval/question bridge | Replace guest attribution as generic Phone with principal/grant/run attribution. Resolve approval ownership server-side. Limit pilot guest approvals to owner or explicit one-shot permission. |
| `crates/daemon/src/mcp_server.rs`, `crates/pty/src/agent_tools.rs` | Session-bound tools and per-launch settings | Propagate run authority to every tool. Guest agent tools must never call owner dispatch with owner authority. Disable unsupported tools by default. |
| `web/app-ui/data/source.ts`, `local.ts`, `account.ts`, `remote.ts` | Shared console and Source interface | Add GuestSource and guest link enrollment. Do not subclass AccountSource's owner discovery, snapshot fallback, offline history or outbox behavior. Extract only proven common transport pieces. |
| `supabase/migrations/20261101160844_account_wide_remote_access.sql` | Existing account authentication and RLS conventions | Current device tables are owner-only. Add separate guest enrollment/directory tables with host/recipient-specific policies. Never broaden owner-table policies. |

## System layout

```mermaid
flowchart LR
    Owner[Owner console] --> Daemon[Rust host daemon]
    Guest[Guest browser / GuestSource] --> Directory[Account identity and guest rendezvous]
    Daemon --> Directory
    Guest <-->|Encrypted guest connection| Relay[Existing opaque relay: one two-party room per device]
    Relay <-->|Encrypted guest connection| Daemon
    Daemon --> Policy[Actor and resource authorization]
    Policy --> Queue[Bounded per-chat and host-wide scheduler]
    Queue --> Trusted[Existing agent host: trusted collaboration]
    Queue --> Isolated[Dedicated isolated host/runner]
    Trusted --> Tools[Scoped Noyce tool gateway]
    Isolated --> Tools
```

The directory carries identity, admission requests, opaque routing and expiry metadata only. Chat content, attachments and tool output use Remote and remain off account sync. Relay transport metadata is observable; encryption does not hide connection timing or endpoint identity.

## Identity, enrollment and lifecycle

Initial release requires the host and guest to sign in to different Noyce accounts. Local use remains account-free. An identity-service token identifies a person; it does not grant host authority by itself.

1. Owner creates a local grant and an invitation through authenticated loopback. Show scope, historical content, execution mode, provider identity and limits before producing the link.
2. Generate the invitation with the existing secure random facility. Keep only its verifier locally. Put the bearer enrollment secret in the URL fragment, never query/path parameters, analytics or logs. The public path contains an opaque invitation ID. The enrollment page strips the fragment from browser history immediately, sets no-referrer/no-store, and loads no third-party content.
3. Guest signs in, registers a device identity, and submits a bounded join request through the directory. Directory state alone cannot activate a grant. Do not trust caller-supplied names or roles.
4. Host validates service-authenticated identity, the invitation verifier, intended recipient if specified, expiry and unused state. The guest proves possession over the encrypted enrollment channel using existing supported authentication facilities. Owner confirms the displayed guest identity for the initial pilot.
5. Consume the invitation and persist membership atomically. Concurrent redemptions cannot create multiple grants. A network retry from the same enrollment gets its previous result.
6. Host opens a dedicated guest-device room and returns only that guest's effective capabilities. Persistent device trust is separately namespaced and bound to the local membership. No owner device key is shared.
7. Reconnect authenticates the device and checks the live local membership, expiry and grant revision. Failed/unknown state denies guest access. Host restart reloads authoritative grants before opening rooms.

States: invitation `pending -> redeemed | expired | revoked`; membership `active -> suspended | expired | revoked`; run `queued -> admitted -> running -> stopping -> stopped | completed | uncertain`. Revoked membership cannot become active via reconnect or cached account data.

Pilot defaults: invitation expires in 15 minutes; grant expires in 24 hours; one enrolled device per invitation; at most eight active guest devices per host. These are initial engineering defaults, not measured capacity promises. Owner may issue another invitation without granting guests invitation management.

Guest sign-out closes its room and clears browser state. Owner sign-out suspends guest rooms because directory enrollment depends on owner identity. Explicit local revocation remains effective when the directory is unavailable. A temporarily unavailable directory does not expand privileges; already authenticated live rooms may continue until local expiry/revocation. New enrollment requires fresh identity validation.

## Authorization contract

Introduce `RequestContext { actor, transport, request_id }`. Actor variants identify local owner, paired owner device, guest membership/device, or agent run. Transport is independent from authority. Context is created at the authenticated boundary, never deserialized from a request body.

`authorize(context, action, resolved_resource, current_policy) -> Allowed | Denied` lives as pure policy evaluation in `core`; daemon code resolves database/process resources and performs enforcement. Do not rewrite all existing command payloads into a new protocol. Add a finite command-to-action/resource classification for exposed guest commands and a default deny for every other command.

Resource resolution uses canonical conversation/project/run IDs. Native session aliases, subprocesses, terminal IDs, approval IDs, attachments, image events, worktrees and preview IDs resolve to their owning resource on the host. A second request field cannot override the resolved owner. Batch calls must authorize every member before mutation. Filter list queries before pagination/counting/cursor generation.

| Capability | Pilot behavior |
| --- | --- |
| `chat.read` | Full selected history after owner preview, or a fresh chat. No pretend partial-history confidentiality in an old agent context. |
| `chat.send` | Prompt selected managed chat; no shell-prompt mode or raw agent terminal input. |
| `chat.create` | New chat only under an explicit project execution grant; creator gains membership transactionally. |
| `attachment.upload/read` | Bounded upload; read only attachments owned by authorized chats. Uploaded content is untrusted. |
| `workspace.read` | Optional separate grant for file/diff browsing. Canonical path and symlink checks still apply. |
| `run.start/cancel` | Only grant-bound runs; owner can cancel any. Pilot guest cancellation is limited to its own active run. |
| `approval.answer` | Owner by default. Optional one-shot guest decision only for the exact grant-bound pending action; no provider-session grant or broader trust changes. |
| `question.answer` | Allowed for the guest's grant-bound run; separate from tool approval. |
| `preview.open` | Explicit named preview only, through a confined proxy on a separate origin. No arbitrary localhost forwarding. |
| All other powers | Denied: owner devices, Jake, credentials, profile edits, MCP/plugin installation, automation/bots, SSH/cloud provisioning, global search/usage, git push/merge/publish, machine terminal, computer/device control and invite management. |

`chat.send` can induce file reads and writes through an agent. Therefore a trusted execution grant cannot claim that denial of `workspace.read` hides those files from the guest. Restrictions on indirect agent actions require an isolated runner, provider-enforced limits, and scoped tools together.

Every execution entry point must preserve context: special Remote handlers before dispatch, standard dispatch, receipts, queued jobs, retries, auto-resume, agent children, MCP tools and nested commands. Reject actorless guest work. Preserve existing owner behavior in compatibility tests.

For shared existing chats, the grant's executable authority is the existing run's actual authority. Never claim that sending a lower-trust prompt lowers a process's launch permissions. Owner must approve trusted participation or restart a fresh run with a supported isolated setup. Provider session-wide approvals granted earlier are not erased by a UI permission change.

## Data model and transaction boundaries

Use the existing SQLite migration system; no second local database. Proposed tables:

| Table | Essential fields |
| --- | --- |
| `guest_grant` | id, owner identity, recipient identity, execution mode, expires_at, status, revision, created_at |
| `guest_grant_resource` | grant_id, resource_kind, canonical resource_id, action set, explicit future-chat creation rule |
| `guest_invite` | id, grant_id, secret verifier, intended recipient, expires_at, redeemed_at, redeemed_device_id |
| `guest_device` | id, grant_id, authenticated subject, private trust reference, status, last_seen_at |
| `guest_run` | run_id, grant_id, actor_id, conversation_id, runner_id, effective policy revision, credential profile reference, state |
| `guest_usage` | grant_id, period, reserved/started/completed counts, runtime, reported usage and its trust level |
| `guest_audit` | monotonic id, time, actor/grant/resource, action, decision, outcome code; no message bodies, tokens or raw tool output |

Index active memberships/devices and resource membership by canonical ID. Cap retained audit data using the project's existing retention conventions; propose 30 days for the pilot, documented and owner-clearable. Never retain unrelated file content.

Transactions: invitation consumption plus membership; resource creation plus guest membership; admission plus quota reservation; grant revision plus persisted revocation; final run accounting plus reservation release. Reconcile reservations against actual host/run state after restart; do not reset counters on reconnect.

Extend receipt scope for guests to `(grant, actor, action, canonical resource, client operation id)`. Keep request hashing and uncertain-result behavior. Do not promise exactly-once external side effects after a crash; uncertain work requires reconciliation rather than blind replay. Reauthorize cached results under current access before returning them.

Directory additions: invitation routing records, recipient join requests and guest-device rendezvous records, all expiring and minimal. Owner can manage only its host records; recipient can see only its own pending/accepted route. Service-verified recipient identity is immutable. Activation still requires local host acceptance. Add RLS tests for anonymous, unrelated account, invited account and owner. Use a bounded server endpoint/RPC where cross-account admission cannot be safely expressed by direct table writes. Do not expose service-role keys to the browser.

## Agent and execution security

Each run has immutable initiating principal/grant plus its current permitted authority. An owner responding to an approval is recorded as the approver; it does not silently turn the whole run into owner-origin work.

Agent tool gateway credentials identify the run and expire with it. They authorize only grant-scoped tool calls, not the daemon's owner API. Never pass the owner bearer token, unrestricted daemon port access or a broad MCP credential into isolated guest processes. The gateway rejects forged `session_id`, cross-chat delegation, new connections to owner services and tools absent from the run allowlist. Existing tools that call local dispatch need an explicit audit and context propagation before enabling them for guests.

Children and handoffs inherit an equal or narrower policy. Workers, scheduling, cross-machine launches, user browser profiles and external connectors stay disabled until separately covered. Repo-defined hooks, MCP config, skills, git hooks and install scripts can execute code: approve their use inside the same execution boundary, never on the owner host as a setup shortcut.

Isolated pilot runner: dedicated machine or VM with its own daemon home, provider sign-in, repository copy, OS account and network rules. Owner selects only that host's resources. No owner's home, host sockets, keychain, browser profile, SSH agent, shared git metadata, host mounts or device access. Deny private/loopback/link-local/metadata network destinations unless explicitly configured. A simple domain allowlist is insufficient if arbitrary shell networking bypasses it; enforce egress outside the guest process.

If adding a container runner later, run non-root, drop capabilities, prohibit privileged mode and Docker socket mounts, bound CPU/memory/PIDs/disk, and enforce egress at the runner network boundary. A container shares a kernel; higher-risk guests require a VM. Do not treat worktrees or provider prompt instructions as security boundaries.

Provider support is capability-based and version-tested, not inferred from agent name:

| Adapter | Existing integration | Guest release gate |
| --- | --- | --- |
| Codex | Protocol host, approvals and workspace/read-only launch settings | Assert effective sandbox/approval policy, grant attribution, no escalation on resume, scoped tool calls and cancellation. |
| Claude Code | Per-launch settings and fail-open permission hook | Keep native approval behavior; hook timeout must not grant guest authority. Verify dedicated credentials/config and real runner boundary. |
| Antigravity | ACP permission bridge and sandboxed launch options | Verify version/platform support; refuse isolated capability if native sandbox is unavailable. Never fall back silently to unrestricted commands. |
| Generic CLI / imported sessions | Terminal or history-only integration | Readable when granted, but no guest execution until adapter behavior is verifiable. |

Provider credentials require an explicit owner-approved profile. Prefer dedicated runner/provider identities or guest-supplied access using supported provider flows. Do not copy OAuth files or claim subscription sharing is permitted. Provider multi-user entitlement/terms and supported credential delegation are unresolved release checks per provider. Initial trusted pilots may consume an owner-selected profile only after that check. Network credential brokering is a separate provider-specific feature, not a generic proxy assumed here.

## Chat consistency, scheduling and limits

Multiple users may view and submit to the same chat; the host assigns sequence numbers and uses one conversation mutation lane shared across all guest and owner connections. Current per-link ordering is insufficient for cross-link serialization. FIFO admission preserves message order; a running turn receives a queued prompt, not an implicit interrupt. Explicit interrupt/steer is owner-only in the pilot. Show who submitted each prompt and whether it is queued, accepted, running or uncertain. Presence is optional and must not block delivery.

Parallel execution uses separate chats/workspaces. By default, at most one mutating run per checkout; independent checkouts on an isolated runner can execute concurrently. Integration, merge and push remain owner actions. No automatic Git worktree creation on the owner's canonical checkout without explicit owner authorization.

Initial limits: one active run per guest grant, at most two guest runs per host, 16 queued prompts per grant, eight guest-device connections per host. Reserve owner control/cancel capacity. Maximum attachment/frame/request sizes reuse existing stricter limits. Bound both item count and total bytes in every queue. Limits are tunable local configuration, not product pricing or entitlements.

Enforce exact limits for accepted launches, concurrent runs, elapsed runtime and bytes. Spend readings retain `exact | estimated | api | unknown`; subscription quota cannot become an invented dollar balance. When spending data is stale, over threshold or unknown under a required budget, deny new admissions. An already executing provider request may exceed an estimate before cancellation. Offer provider-side hard limits where available, never promise an exact monetary stop from delayed logs.

Revocation transaction persists status/revision, invalidates the policy cache, marks connections unavailable, cancels queued actions and signals cancellation to active runs and tool gateways. Recheck authority when dequeuing and immediately before dispatching a side effect. Revocation cannot roll back effects already committed, erase downloaded copies or guarantee immediate death of an external process. Show stopping until process termination is observed; uncertain termination remains explicit.

## Efficient transport and storage

Maintain a bounded in-memory policy snapshot keyed by grant/device and revision, with indexed resource membership. Load once at startup/admission; update synchronously on policy mutation. No cloud/SQLite lookup per token or streamed chunk. Resource ownership resolution may use existing pooled read connections; avoid holding the shared SQLite writer over network or process I/O.

Authorize a subscription, then check its live revision/cancellation gate before enqueue and send. Serialize common redacted events once when the representation is identical; never reuse cached lists/results across different authorization scopes. Cache keys include host, principal/grant, resource and policy revision. Slow guest queues disconnect and recover using bounded sequence cursors; they never hold up the owner or other guests.

Use the existing relay initially. One host socket and one guest socket per guest device preserve existing room semantics. Keep connection fan-out bounded. Do not add peer-to-peer/WebRTC discovery before measurements demonstrate that relay latency or cost warrants the additional security and network complexity.

No guest account snapshots, durable offline transcript cache or offline-send outbox in the pilot. In-memory drafts survive transient connection changes within the active tab; no automatic delayed submission after expiry/revocation. Existing owner offline history stays unchanged. Browser HTTP responses are private/no-store; shared service workers must not cache guest content or enrollment pages.

Render transcript content as untrusted text/Markdown under existing sanitization. Artifact HTML and previews require a separate sandboxed origin without Noyce credentials. Apply CSP, file-type validation, upload quotas and explicit download authorization. Link previews must not fetch arbitrary host/internal addresses.

## Protocol and API changes

Owner-only loopback endpoints:

- `POST /api/v1/guest-grants`: create scope, limits and invitation.
- `GET /api/v1/guest-grants`: local management list and live state.
- `PATCH /api/v1/guest-grants/{id}`: narrow/extend policy with a required current revision.
- `DELETE /api/v1/guest-grants/{id}`: revoke, idempotently.
- `POST /api/v1/guest-grants/{id}/invitations`: replace expired/revoked enrollment link.
- `POST /api/v1/guest-joins/{id}/accept`: owner-confirm initial identity.

Proposed application handshake adds guest audience and supported capability version. Keep legacy owner Remote protocol working; unsupported clients/hosts get an update-required result, never an owner fallback. Return an effective `AccessDescriptor` with grant revision, visible resource references, actions, expiry, limits and execution mode. The UI uses it for affordances; Rust remains authoritative.

Normal guest operations reuse existing command names and result shapes where safe. New stream types: `access_changed`, `access_revoked`, and actor-attributed run/queue updates. Stable error codes: `guest_forbidden`, `guest_expired`, `guest_revoked`, `guest_limit_reached`, `guest_runner_unavailable`, `guest_policy_changed`, and existing `uncertain`. Unknown/forbidden resource references should not reveal whether another person's chat exists.

Initial command review inventory: permit scoped `chat`, `chat_find`, `chat_image`, `message_being_written` and safe `agent_activity` reads; expose a filtered conversation list and allowlisted model catalog rather than global discovery. `prompt` requires send/run admission; `launch` requires project creation authority. `approval` requires server-resolved pending-action ownership and must distinguish question answers from tool decisions. Gate `repo_files`, `repo_file` and `changes` by workspace-read authority. Review upload/chunk assembly, terminal subscription preparation, `devices`, `push_key`, `jake_peer`, `jake_devices` and `jake` at the connection handler because they can bypass normal dispatch; the latter owner-account operations are guest-denied. `chat_copies`, `export_chat`, `chat_handoff`, `switch_target`, `go_back`, `go_back_undo`, `agent_graph`, `workspace_terminal`, `terminal_input`, provider-session approvals and every unclassified command remain guest-denied in the pilot. PR 1 must enumerate the actual complete dispatcher and special-handler command set in a test, so additions fail closed without depending on this document staying exhaustive.

Guest route: `/join/{opaque_invitation_id}` for enrollment; `/guest/{opaque_host_reference}` for accepted sessions. Keep guest/owner source selection explicit so switching browser accounts or opening both in tabs cannot mix caches. Display host name, guest identity, execution mode, scope and expiry. Owner sees active guests, running work and Revoke. Existing shared console components render chats; guest navigation contains only accessible areas. Accessibility and phone acceptance are required.

## Delivery plan

| PR | Concrete work | Completion gate |
| --- | --- | --- |
| 0: proposal | This design, proposed private ADR/spec addendum, route inventory and threat model | Owner can review exact scope; record open provider/isolation decisions. No runtime changes. |
| 1: authority | Pure policy types/evaluator; actor context through dispatch, direct handlers, receipts and nested calls; default-deny guest command registry | Table-driven policy tests; every command classified or guest-denied; owner compatibility tests. |
| 2: durable grants | SQLite migrations, management API, revisions, membership, quotas, audit and receipt namespace | Empty/upgrade migration tests; atomic redemption/admission/revocation; restart and duplicate-request tests. |
| 3: enrollment | Minimal Supabase directory/RLS, authenticated join flow, guest device lifecycle and dedicated rooms | Owner, invited user, unrelated user and anonymous tests; concurrent redemption; no owner-device access. |
| 4: live data | GuestSource, guest link, capability descriptor, scoped reads/events/attachments and no-store behavior | Two guests with disjoint access; cross-tab/account/reconnect/revocation leakage tests. |
| 5: active use | Cross-link conversation lane, actor-tagged prompts/runs, guest quotas, cancellation, scoped MCP and approval routing | Guest sends a real prompt and completes tool work; owner remains responsive under guest load; all indirect tools retain guest authority. |
| 6: execution modes | Trusted-collaborator consent and dedicated isolated-host setup; provider/version matrix | Actual Codex/Claude/agy acceptance per supported platform/profile; no sandbox downgrade or credential leakage. |
| 7: release gates | UI polish, documentation, doctor network inventory, load tests, independent security review | Cross-platform CI, browser/phone acceptance, measured performance report and addressed security findings. |

PRs 1-6 remain feature-disabled until the complete active-use path passes. A read-only milestone is useful for tests, but does not satisfy the requested feature. No production deployment, account migration or release is authorized by this planning document.

## Verification and performance acceptance

Security suite: guest A/B resource guessing; native-session aliases; nested/batched IDs; chat images and attachment ownership; symlink/junction traversal; hidden search results/counts/cursors; special Remote commands; owner device and Jake exclusion; MCP confused-deputy requests; provider approvals from other runs; grant changes while queued; revocation during stream/upload/tool wait; expired identity, concurrent invite consumption, replay and account switching; unsafe HTML and preview origins; protocol downgrade and old-client handling.

Reliability suite: network interruption before/after accepted prompt, request receipt replay, uncertain crash outcome, daemon/runner restart, stale quotas, interrupted enrollment, cancellation races, adapter failure, guest disconnect while agent continues, host sleep/wake, directory unavailable and relay slow/dead. Existing owner Remote, local console, offline history and outbox regression suites must pass unchanged.

Isolation acceptance uses benign fixtures: outside-workspace files, simulated credentials, sockets, owner APIs, private-network endpoints, repo hooks, inherited environment and process limits. Verify denial by the actual OS/network boundary, not by the model declining a prompt. No exploits or cryptanalytic work is needed.

Proposed performance budgets, to validate against an owner-only baseline on the same host/build:

- Pure in-memory authorization p95 under 1 ms for a bounded grant, excluding resource I/O.
- Warm guest prompt acknowledgment p95 under 250 ms with a controlled 50 ms RTT relay fixture, excluding provider response time.
- Two active guest runs must add no more than 10% to owner control-request p95 latency, and the absolute p95 should stay below 250 ms in that fixture.
- No unbounded memory growth with eight connected guests, slow consumers and repeated denied requests during a 30-minute soak; record both daemon and runner memory separately.
- Stream latency and CPU measured at one, four and eight guests; raw outputs, hardware, payload and process versions included. Do not advertise these as attained until measured.

Use deterministic fake providers for CI and actual supported providers for opt-in acceptance. Run Rust fmt/clippy/tests for affected crates, store migration tests, relay Node tests for Worker/Fly, console lint/typecheck/unit tests, and targeted Playwright with separate owner and guest browser contexts. Rebuild/check embedded `app-ui.js` after frontend changes. Run cross-platform review before merging platform work. Independent security review is a gate for unrestricted public availability of executable guest access, not a claim of perfect security.

## Decisions and unresolved release checks

Recommended now: signed-in guests; owner-confirmed one-use enrollment; chat and explicit project grants; no guest delegation; per-device two-party rooms; explicit trusted execution; dedicated isolated host as the first enforceable boundary; no arbitrary terminals, global tools, provider-session approvals, publishing or offline data for guests.

Before executable release: confirm each provider's supported multi-user credential/entitlement arrangement; verify OS/runner isolation on supported platforms; select final grant/audit defaults from acceptance; independently review authorization/enrollment/indirect tools. These checks must be resolved with evidence. They do not block implementing the provider-neutral authority, storage and transport layers.

Security references: [OWASP authorization](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html) and [OWASP WebSocket security](https://cheatsheetseries.owasp.org/cheatsheets/WebSocket_Security_Cheat_Sheet.html). Deny unknown guest operations, validate each request and action, and invalidate live sessions when access ends.
