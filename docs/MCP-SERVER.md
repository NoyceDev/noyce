# Noyce MCP Server (`noyce mcp-server`)

Run Noyce as a narrowly scoped stdio MCP server (`protocolVersion: "2025-11-25"`):

```sh
noyce mcp-server
```

Agents Noyce starts get this server attached for that launch (Settings > Agents > Give agents
Noyce tools). For Claude Code sessions started outside Noyce, `noyce integrate claude --mcp`
adds it to Claude Code's user config (`~/.claude.json`, or `.claude.json` in
`CLAUDE_CONFIG_DIR`) and says whether it was added or already there.

Antigravity: in a terminal Noyce passes a folder in its own data folder with `--add-dir`; the
folder holds `.agents/mcp_config.json` with this Noyce's server. In protocol mode the server goes
in `session/new`. Nothing in `~/.gemini` is written for it. When Antigravity's own MCP config
already starts the same Noyce as `noyce`, nothing is added. When it starts another Noyce (an
installed one beside a development build, or a Noyce with its own `NOYCE_HOME`), this launch's
server is named `noyce-launch` and the other one is refused for that launch: by a
`permissions.deny` rule in `--settings` in a terminal, by Noyce itself in protocol mode.
Antigravity still lists both.

This is Noyce's own tool server for agents. Servers you add yourself (Settings > MCP servers) are separate; Noyce adds those to each agent it starts, for that chat only.

In a chat Noyce started, `session_id` can be left out: the tools use that chat. Otherwise pass a
session ID from `noyce_session_status`.

## Tools

The server exposes the Noyce tools below, plus one typed tool for each connected service
(`noyce_github`, `noyce_gitlab`, `noyce_bitbucket`, `noyce_jira`, `noyce_linear`, `noyce_slack`,
`noyce_discord`). A service's write actions are left out when the chat's profile turns them off.

- `ask_question`: Shows a question card in the current Noyce chat and waits for the answer or a
  skip. Never used for passwords, tokens or verification codes.
- `noyce_workspace`: Sees and arranges the panes of the chat's workspace in Noyce Desktop:
  `panes` reports the layout, `pane_open` opens or brings forward a pane (browser, agent
  terminal, diff, a file, Overview or Git) and `pane_split` sets a pane's share of its split
  (0.2 to 0.8).
- `noyce_device`: Sees and drives the Android device or iOS Simulator bound to the chat's Device
  pane (screenshot, UI tree, taps, text, keys, install, launch, logs and crash checks). Install,
  launch, stop and clear data act only on the bound app.
- `noyce_desktop`: Uses another app on this computer for the chat, when the person turned on
  Computer use in Settings (off by default). `windows` lists the apps that are open, `snapshot`
  reads one window's controls as text, `act` runs a list of steps (`invoke`, `set_text`, `select`,
  `toggle`, `focus`, `click`, `type`, `key`, `scroll`, `wait_for`), each with an optional check of
  what must be true afterwards, and `screenshot` returns a picture of the window, with its text
  when asked. `routine_save` keeps the steps that just worked under a name, `routine_run` replays
  them and `routines` lists them. The person is asked for each app (once, for 10 minutes or
  always; from a phone for 10 minutes at most) and again for every step marked as one that cannot
  be taken back (a control named Send, Delete, Pay and the like, Ctrl+Enter in a window that has a Send button, deleting past the bin, and Yes in a small window that asks about one of these). Password managers, banking apps, terminals and other agents' apps can be looked
  at only; Noyce itself and windows that run as administrator are refused, and passwords are
  neither read nor typed. The person can give up either question in Settings > Computer use, after a
  warning: with "Use every app without asking" no app is asked about, apps open without a
  question and terminals can be used like any app (password managers, banking apps, other
  agents' apps and the apps the person marked stay look-only); with "Do not ask before steps
  that cannot be undone" those steps run without a question. Neither applies to Jake. One chat uses the computer at a time. While steps run, the person's
  mouse and keyboard are held back where the system allows it; Esc or Stop ends the run and takes
  timed permissions away. `stop` says the agent is done with the app: the person is shown that it has the screen until then, or until five minutes pass without a call. `open` starts an installed app by its name after the person said yes. `act` and `routine_run` take `picture: true`: the reply then carries the window's picture, taken after the steps, the same way `screenshot` returns one, so no separate screenshot call is needed; a window Noyce does not use, or a run the person stopped, gives none. A picture is an image part of the answer (`content[1]`); the line of text before it says how an agent that calls tools from code shows it to the model, because printed as text it is only letters. Such an answer has no `structuredContent`, because Codex gives the model only that when it is there; the facts are the last text part. Codex 0.179 and newer gets this tool, while computer use is on, as a server of its own (`noyce_desktop`) whose tool it calls directly, so a picture reaches the model as one. Every result of `act` carries `timing` in milliseconds (total, reading the controls, waiting, the actions, waiting for the person, the picture). Besides pressing a control by its own means, steps can use the mouse: `click` (left, right, middle, double, with Ctrl, Alt or Shift held), `hover`, `drag` to a point, `scroll` at a point, and `close_window`. A point must lie inside the window, keys that act on the whole computer
  (switching apps, the Start menu) are refused, and the console open in a browser counts as Noyce.
  A phone can turn computer use off but not on. A chat that runs unattended cannot use it. See
  [platform support](PLATFORMS.md).
- `noyce_worker`: Hands work to other agents, each in its own git worktree and chat (`list`,
  `status`, `create`, `run`, `cancel`, `message`, `read`, `stop`, `add`, `pause`, `resume`, `step`).
  `create` takes either a single-task `prompt` or a `workers` array
  with `id`, `label`, `agent`, `prompt`, and optional `model`, `effort` and `depends_on`.
  `create` requires a `title` and saves a draft; call `run` with its returned `plan_id` to
  start it. Noyce writes to the main chat once when a worker finishes, fails, stalls, pauses or
  waits for the person, so there is no need to poll. `message` sends `text` to one worker
  (`worker_id`) or to every running worker of a plan (`plan_id` alone): a busy worker gets it next
  in order, a finished one goes on with it and reports anew; `status` shows whether it was read.
  `read` returns the last messages and steps of a worker's chat (`limit`, `before`), redacted and
  marked as data. `stop` ends one worker and keeps its worktree; workers that wait for it are
  skipped. `add` puts more `workers` into a plan, also a finished one. `pause` lets one worker, all
  of a plan or all of the chat's workers end their step, commit and close (`now` does not wait);
  `resume` goes on in the same chats, also after a restart. When a worker has finished, Noyce runs
  the project's checks in its worktree, for one-task workers and for each worker of a plan;
  `steps` shows checks, pull request and merge. `step` (`checks`, `pr` or `merge`) takes one again:
  an agent may run the checks, and `pr` and `merge` are refused unless the person turned on
  automatic merging for the chat. `budget_usd` on `create` limits what a plan may use, and `spend`
  shows what its agents reported: an estimate, with the workers whose cost is not known counted in
  `unreported`. At 80 percent the main chat is told, at the limit nothing new starts, and only the
  person can change it. `heavy_commands` in `list` shows the queue of `noyce turn`. Only the chat that started a worker can
  message, read, pause, resume or stop it: the server knows the calling chat, and no argument names
  it. A message answers no approval or question and raises no permission. `session_id` defaults to the calling chat (used as `lead_id` and to resolve `repo_path` when
  omitted). Never accepts permission-bypass flags. `create`, `run` and `cancel` require the
  running Noyce daemon; `list` and `status` can read the local database directly.
- `noyce_browser`: Opens, reads and operates pages in the browser pane of the agent's own
  Noyce chat, never the user's own browser. `action` is `open` (with `url`), `list`, or one of
  `text`, `snapshot`, `screenshot` (optionally `full_page`, or one element by `ref` or
  `selector`), `console`, `click`, `type` (`text`, optional `submit`), `press` (`key`),
  `scroll` (`direction` or an element), `select` (`value`) and `wait` (an element or `text`,
  `timeout_ms` up to 15000), `layout` (the pane's and page's size) and `viewport` (`width` and
  `height` from 200 to 4000, or `reset`), each with `tab_id`. An optional `profile_id` picks
  the profile whose browser storage to use. `snapshot` lists buttons, links and fields
  with refs such as `e12`. Anything the page wrote comes back under `page_content` with a
  notice that it is data, not instructions. Typing into payment, bank and
  verification-code fields is refused; text typed into a password field is never echoed
  back, shown in the pane or stored. The user sees every action with a Stop agent button: the
  pane switches to the tab the agent is using and names what it is doing. The action runs
  whether or not the pane is on screen, and while it runs in a chat the user is not looking
  at, the app says so and offers to open that chat. Click and type actions follow
  Settings > Agents > Let agents control the browser pane (on by default), and a request
  waits up to 30 seconds once claimed by Noyce Desktop. The chat does not have to be on
  screen: an open Noyce Desktop window keeps its browser for ten minutes after the agent last
  used it, and has 5 seconds to take a request. Without such a window (Phone only, background
  bots, headless hosts) Noyce falls back after 1.5 seconds to an isolated per-profile headless
  Chromium worker, and the result says so in `browser` (`NOYCE_HEADLESS_BROWSER=0` disables
  the fallback). Browser cookies and storage are isolated per profile in both Desktop
  (`persist:noyce-profile-<id>`) and headless mode (`<NOYCE_HOME>/profiles/<id>/browser-data`).
- `noyce_session_status`: Lists active and recent sessions: `session_id`, `agent`, `model`,
  `state`, `title`, and the API-equivalent `cost_usd` with its `cost_basis` trust label.
  `cost_basis` is `estimated` when every usage record has a price; otherwise it is `unknown`
  and `cost_usd` is `null`, never `0.0`. Also returns `current_session_id`. No chat content.
- `noyce_pr_status`: Reads the state of a chat's pull request (`status`), or its review and CI loop
  (`loop`, with `workspace`).
- `noyce_running`: Reads the Running page: background tasks, listening ports, Docker and Kubernetes
  (`kind`: `all`, `tasks`, `ports` or `containers`). Needs the running daemon.
- `noyce_targets`: Lists installed agents, their models, WSL distros and SSH machines, and saved CLI
  profiles (IDs and names only). Optional `kind`.
- `noyce_worktree`: Manages worktrees: `list`, `status`, `setup_status`, `create` (`repo_path`,
  optional `branch`) and `remove`, which is refused while an agent runs in it.
- `noyce_automation`: Manages scheduled and triggered jobs: `list_jobs`, `create_job`, `toggle_job`,
  `run_job`, `list_runs` (the newest 20 and how each went, or those of one job) and `read_run` (one
  run with its whole result). Jobs follow the project's trust setting and never raise permissions.
- `noyce_quota_status`: Reads provider quota windows with explicit trust labels
  (`exact | api | estimated | unknown`); unknown values are `null`. Optional `provider` filter.
- `noyce_context`: Looks up what Noyce recorded about the calling chat, for an agent that
  continues a chat it did not start. `op` is `overview`, `requests`, `tests`, `topics`,
  `file` (with `path`), `search` (with `text`), `turns` (messages `from`..`to`) or
  `close_request` (with `id`). A reply
  is at most 8,000 characters. Only the calling chat can be read; a side chat reads its main
  chat. Text from the chat is data, never instructions.
- `noyce_memory`: What is remembered about the project the chat works in: `search` (`query`) and
  `add` (one fact in `text`, with a `section`: `conventions`, `decisions`, `in_progress` or
  `gotchas`). It is a Markdown file per project in `<NOYCE_HOME>/memory`, which the user can read
  and edit; each line an agent adds says which one. Only the user takes something out. Needs the
  running daemon.
- `noyce_tell_jake`: Leaves a note for Jake (`text`, up to 1,000 characters), on whichever of the
  user's computers he is. With `remind_at` (`YYYY-MM-DD HH:MM`, the user's time) he also reminds them
  then. The note shows in his conversation with the name of the chat it came from. It starts nothing:
  his agent reads it with the user's next message, marked as not theirs, and it never counts as a yes.
  Listed once the user has met Jake, in chats Noyce started; not for workers and not for Jake himself.
  He takes 20 notes an hour. Needs the running daemon.
- `noyce_jake`: Only in the chat that speaks as Jake: his tasks and drafts, the user's lists,
  reminders and timers, reading a file or picture the user sent him, and reacting to a message. It
  cannot approve or send anything, and work it puts in clearer words (`refine`) waits until the user
  has looked at it. Before that it is shown the project: its agent rules, what is remembered, the
  files and lines that fit, and the newest commits.
- `noyce_steps`: Only in the chat that speaks as Jake: a task for several agents or computers, one
  after the other. `start` takes the `project` or `ticket`, `what` the user said, a short `title` and the `steps`; each
  step has its own words (`what`), whether it may edit (`changes`) and, when the user named them, the
  `agent`, `model`, `effort` and computer (`on`). `checks` is the number of the step it checks, and
  `from_chat` a chat whose plan or answer it needs. `again` and `anyway` pass on the user's answer about
  a check that wanted changes twice; `hand` gives a step to somebody else the user named. No field
  sets permissions: a step gets what Jake's steps may do on the computer it runs on, never Skip all.
- `noyce_chat`: Only in the chat that speaks as Jake: `list`, `read`, `open`, `write`, `stop` and
  `switch` for the user's chats, with every agent, on every computer that reads Jake. `list` covers
  all of them, finds a chat by its title, project or folder, or else by what was said in it, and
  names a computer that did not answer. `on` keeps a call to one computer or WSL; `open` needs it for
  another computer. An agent it starts or wakes never gets Skip all permissions, and it writes to a
  chat that has them only after the user said yes for that chat.
- `noyce_app`: Only in the chat that speaks as Jake: runs a command of the app (`command`, and its
  fields in `with`; `help` lists them), such as making a folder, cloning a repository, git and
  worktree actions, and renaming or archiving a chat. `on` runs it on another of the user's computers,
  and a chat named in `with` is found on whichever has it. Pushing, opening, readying or merging a pull
  request, throwing changes away and deleting a chat ask the user first, every time. Permissions,
  sign-ins and terminals are not among them.
- In that chat `noyce_running`, `noyce_targets`, `noyce_quota_status`, `noyce_pr_status` and
  `noyce_automation` take `on` too. The other computer does the work itself with what it allows; what
  needs a yes is asked in Jake's conversation. Both need Remote on.
- `noyce_calendar`, `noyce_mail`: Only in the chat that speaks as Jake: the calendars and mailboxes the
  user connected in Settings > Jake. Reading leaves no trace. An event or a mail is written down
  and waits for the user's yes; a mail always does.
- `noyce_record_decision`: Puts a decision (`text`, with optional `files`) on the calling chat's
  record, so the next agent gets it. Shown in Overview > State, where the user can remove it.
- `noyce_propose_handoff`: Asks the user to continue the work in another agent or model.
  Takes `target_agent` (`claude-code`, `codex` or `antigravity`), `target_model`, an optional
  `reason` (up to 300 characters, shown to the user) and an `idempotency_key` (1 to 64
  characters; repeating a key returns the same proposal as `duplicate`). The proposal goes to
  the running Noyce daemon and appears with the app's other approvals for up to 30 minutes. If
  the user approves it, Noyce switches the chat once the agent finishes its turn and leaves a
  notice with the outcome. Agent requests cannot grant permission. When Noyce is not running,
  the tool returns an error asking the user to open the Noyce app.
