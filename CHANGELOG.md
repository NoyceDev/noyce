# Changelog

## 2.8.0 - 2027-01-02

### New

- Computer use: an agent can use another app on this computer, such as a settings window, an installer or a desktop app it is building. Turn it on in Settings > Computer use; it is off until you do. The agent asks for each app (once, for 10 minutes or always) and again for every step that cannot be taken back. It can open an installed app after you say yes. It reads an app's controls as text and acts on them by name, which is faster and cheaper than pictures, and takes a picture only when it has to; in apps that draw their own interface it clicks, drags and scrolls with the mouse. Files are handled in the file manager as you would; deleting past the Recycle Bin asks first. While it works, the screen edges glow green, the window is outlined, a pointer shows where it acts and a bar at the top says what it does; your mouse and keyboard are held back for those seconds. Esc or Stop ends it at once, and Ctrl+Alt+Esc (Control+Option+Esc on a Mac) from anywhere. The agent's question also shows on top of the screen, so you can answer without going back to Noyce. Settings has two switches to be asked less, both off: one for every app, and one, after a warning, for steps that cannot be undone. The agent graph shows each use of the computer. Password managers, banking apps and terminals can only be looked at, passwords are never read or typed, and Noyce itself and administrator windows are refused. Steps that worked can be saved as a routine and replayed. On Windows, macOS and Linux (X11); on Wayland it reads and acts by name only. The macOS part has not been run on a Mac yet.
- `noyce evals desktop` measures how well agents do small tasks in desktop apps, by method (pictures only, one step per call, lists of steps, replay). Antigravity is started through its protocol there, so it uses the tools of the Noyce that runs the benchmark.

### Improvements

- Antigravity gets Noyce's tools from the Noyce that started it, with the launch, as Claude Code and Codex do. Nothing in Antigravity's own settings is changed. In a project you trust, it uses them without asking each time. Needs agy 1.6.7 or later.
- Computer use on a Mac: turning it on in Settings now brings up macOS's own questions for the Accessibility and Screen Recording permissions, each only if it is still missing. Before, the switch could not be used until Accessibility had been given by hand in System Settings. Until you allow them, Settings > Computer use names the permission that is missing and where to give it.

### Fixes

- The desktop app no longer says "Noyce could not start" when Noyce was already running in the background.
- Windows Settings no longer stops responding when an agent opens System > Advanced.
- When the lock screen or a security prompt of the system takes the screen in the middle of a run of computer use, the run stops there and says so, instead of going on unseen or reporting a refusal of the system.
- On a Linux desktop whose accessibility setting is off, an agent is told why a Chromium, Electron or Qt app shows no controls and how the person can turn the setting on. Noyce does not change it.
- On Linux, an agent can use Qt apps whose window is a plain Qt widget (they showed no controls), opens the menus of a Qt menu bar by name, and sees a Qt drop-down list under its label with the chosen item as its value. Text in a picture of a window is read at twice its size, where Tesseract no longer loses spaces and capital letters. An app that stops answering while its window is read no longer holds up computer use for every other app for most of a minute. Computer use on Linux no longer stops answering for good when a window says a lot about itself just as Noyce starts listening to it.
- A Codex turn that could not run (a model the account may not use, for example) now says why in the chat.
- Codex now sees the pictures Noyce's tools take (of an app, a device or a page). It was given only the text that came with them.
- In a diff pane of middling width, Close no longer drops to a second row of the header: the file name shortens instead. In the header of any pane whose buttons wrap, such as a file's in a narrow pane or on a phone, Close stays at the end of the first row.
- Computer use on a Mac: while a password field has the keyboard, or Secure Keyboard Entry is on in Terminal, macOS shows key presses to no other app, so Esc could not stop an agent although your keyboard and mouse were said to be held back. Noyce now holds nothing back then and the bar at the top no longer offers Esc: click Stop. Settings > Computer use says so.
- Computer use on a Mac: a shortcut with a letter or a digit, such as Control+A or Command+S, was refused when macOS did not let Noyce read the keyboard layout. It now presses the key a US keyboard has for it when the layout that is on has its letters there, and also on a layout without Latin letters. With any other layout it is still refused rather than guessed.
- In a narrow terminal or Workers pane, the buttons of the header no longer push its name away and then Close past the pane's edge: End shell, Pause all, Resume all and New plan wrap under the name, and Close stays at the end of the first row.
- The same in a narrow chat pane and agent graph: the chat pane's buttons and the graph's summary wrap under the name instead of taking its room and pushing Close past the pane's edge. In a narrow browser pane, a long profile name shortens and no longer takes the room of "Browser".
- A signed-in computer with Remote on sent the times its limits are expected to reset to noyce.dev every 5 seconds, also when nothing had changed. It now sends them when they change, and again every 6 hours.
- A GitHub, GitLab, Linear, Jira or Bitbucket sign-in whose renewal the sign-in service refused was asked for again every minute, for as long as it was refused. Noyce now waits longer after each refusal, from a minute up to an hour, and says so when the sign-in is used meanwhile.
- `noyce evals desktop`: the first run starts in seconds instead of waiting up to five minutes for the agents' whole history to be read. What an agent asks in the middle of a run (to run a command, say) is refused, so the run goes on; a question only its own terminal shows ends the run at once, and the report says why. Model calls and tokens are read once the agent's log has been read to its end.
- On a phone or in a browser over Remote, a chat's subagents are no longer listed as chats of their own on the home screen and in the list of chats. As on the computer, they are inside their chat. It happened to the subagents of every chat started in Noyce, and to those of a chat turned off for the phone when all chats are shown. When only picked chats are shown, a chat started in Noyce now has its subagents on the phone too.
- On a Mac, `NOYCE_AUTO_UPDATE=0` still counts after an update has restarted Noyce. Before, the checks it turns off came back until you opened Noyce yourself.
- On Linux, an app that has just opened and is slow to answer is asked a second time, so an agent is no longer told that its window does not respond.

## 2.7.1 - 2027-01-01

### Improvements

- `noyce update` has a Noyce that is running start again as the new version by itself, and agents that work go on. Update now does the same for npm and Homebrew. The update from 2.7.0 is still done the old way, so restart Noyce yourself once after it.
- Every switch in Settings shows what you pressed at once.
- Close the lines above Pull requests that say what is not shown. They stay closed, and something new still shows.

### Fixes

- After an update on a Linux or macOS computer without the desktop app, a Noyce that kept running could start no agent, and Jake said "No such file or directory (os error 2)".
- On a Linux server where Noyce runs as a service, Antigravity signed in over SSH was missing from the models and asked for a sign-in again. Noyce now starts it so that it finds that sign-in. When Antigravity is signed out, the model menu says so.
- A switch in Jake's settings no longer jumps back and forth when Jake runs on another of your computers.
- Two switches pressed quickly one after the other both stay. The second used to put the first one back.
- A chat with the blue dot stays in Active chats at the top until its dot goes out. It used to drop to its project as soon as the agent finished.
- The Agent menu opened from the keyboard right after the start puts the focus on the chosen agent once the agents are read, not on the last row.
- On Windows, Noyce no longer leaves an empty folder in the temp folder now and then when it reads the Antigravity limits.
- Jake's face no longer covers the heading of his empty page.
- A chat shown to a guest has the whole page. The menu of the website covered its title.

## 2.7.0 - 2026-12-31

### New

- Show a chat to somebody. Share chat makes a link for one person, who opens it in a browser without an account and whom you let in after comparing a code. They read the chat as it goes on, or also suggest messages that wait for your yes. End their access at any time. The link opens on noyce.dev.
- Read what a background task prints while it runs, in a pane beside the chat or from the Running page. This works for Claude Code, Codex and Antigravity tasks on this computer.
- A scheduled task can work in a folder that is no Git project, such as the Desktop. It works in the folder itself, and the form says so.
- Tasks shows the description of an issue formatted, whole up to 10,000 characters, and says where a longer one was cut.
- Choose whether Jake writes to you each time checks fail. Off, he tells you in his good morning, and still answers when you ask.
- Choose what is in Jake's good morning: finished work, failing checks, automations, merge conflicts, reviews and questions, mail, tickets and your day.
- Jake's good morning says how your scheduled tasks and bots went, which did not start or wait for you, and which run today. Ask him about any run and he reads its whole result.

### Improvements

- Coming back to a page shows what it showed last at once, and reads it again behind that. This holds for Insights, Running, Automations, Pull requests, Tasks, the Git, pull request and Workers panes, and every page of Settings. Tasks asks GitHub, Linear and Jira again only after five minutes, when you select Refresh or when a setting changed.
- The browser keeps your pages open while you are in another chat or on another page of Noyce. They used to load again each time.
- Pull requests reads many repositories side by side. With 25 repositories on GitHub that took about two seconds instead of more than five.
- Edit, remove, refresh, copy and close are the same icons everywhere, each with a tooltip.
- Every page can be used on a phone. Tasks and Automations show the list first, and what you choose in it on a page of its own.
- The accent you choose reaches everything that has the accent color.
- An idle Noyce reads its database far less.

### Fixes

- Tasks lists everyone's Jira issues again. With Assigned to me off, Jira refused with "Unbounded JQL queries are not allowed here".
- The last buttons of a scheduled task are no longer cut off beside its details, and Refresh keeps its place beside the title of each page.
- The Browser page has round corners like every other page.
- Paused tasks, draft pull requests and Approve and start can be read well in the light theme.
- A link to a page of Settings opens that page, and the list beside it shows where you are.
- Jira, when it is not connected, says so calmly instead of showing an error.
- A chat shows the thinking effort you chose for a Claude model, also after it was resumed.
- Clearing the chat with Jake clears it on every computer he spoke on.
- Files attached to a message you have not sent stay with it when you visit another page.
- An agent's terminal scrolls back over what was printed before you opened it.
- Running time counts up one second at a time, from the start of the task.
- A scheduled task can use PowerShell where the project lets it run commands, and says when it needs you.
- The chat of a scheduled task or a bot shows what that run may do, not the level of the project.
- A command that Antigravity may only run with your permission says that it waits for you, and a Codex command shows its end at once.
- Removing a worktree no longer makes Git forget the worktrees of WSL or Windows in the same project, and stopping a clone ends everything it had started.

### Installers

The Windows installers are not Authenticode-signed and may show a Microsoft Defender SmartScreen warning.

## 2.6.2 - 2026-12-30

### Improvements

- Redesigned the interiors of Automations, Pull requests, Running, Tasks, Workers, Compare, Insights and Settings with cleaner toolbars, aligned summary strips, framed detail inspectors and calmer empty and error states.
- Active chats stay visible at the top of the sidebar, and the Agent graph adds filters and change history.
- Switching between models from the same provider works smoothly in place.

### Fixes

- Noyce now waits briefly for the turn baseline picture before sending a prompt, so an early agent tool call does not leave a turn without its before-and-after diff.
- Detail reads for GitHub, GitLab, Bitbucket, Jira and Linear preserve full issue descriptions, pull request bodies and comment text instead of clipping them at 4,000 characters.
- Sign-in sync rejects wiped Claude credentials and warns in Settings instead of overwriting a working sign-in.
- Fixed queued message delivery edge cases and Jake's briefs.

### Installers

The Windows installers are not Authenticode-signed and may show a Microsoft Defender SmartScreen warning.

## 2.6.1 - 2026-12-28

### New

- Insights adds up all computers that share your Jake: tokens, cost, activity, streak and projects. One that is off counts with what it used until it was last seen, and the page says so. You can still choose a single computer. The numbers go from computer to computer, encrypted, and are not kept in your account. The Activity and Today widgets on Android show the same.
- Tell any chat to let Jake know something, or to have him remind you, and its agent leaves him a note. He shows which chat it came from, and does nothing else for it until you say so. It also works when he is on another of your computers.

### Improvements

- The phone opens on Home: the chats that wait for you, the ones at work, your last chats and your projects on one page, with New chat always at the bottom, under your thumb. Every screen has a way back to it. Hosts is on Home now, so there are four tabs instead of five.
- Jake works with the chats on all your computers, not only on the one he is on. He finds one by its name, its project or what was said in it, reads it, writes there, opens and stops chats, and brings the answer back. Name a computer and he does the rest of Noyce there too. A computer that does not answer he names, instead of saying that a chat does not exist. Both computers need Remote on and this version.
- Agents reach for Noyce's tools by themselves more often. They are now told when each one fits, such as the browser for checking a page or your limits before long work, so you do not have to name them.

### Fixes

- Startup recovery counts only the person's chats. Jake's private chats and background automation runs stay out of the restart list, and private chats stay out of the sidebar after sign-out too.
- Computers reporting the same provider quota window share a notification delivery ID, so phones do not receive the same alert twice.
- Reset alerts can be scheduled while a computer is online and delivered to phones while it is offline. They say the limit is expected to reset until a fresh provider reading confirms it. This requires the updated notification service.
- Ctrl+A and Command+A select inside the active pane or file. Inputs, editors and terminals keep their own selection behavior.
- Browsing folders in Overview keeps the current list visible until the next folder arrives, without flashing loading rows. Large folders start at the top.

- Messages to a Claude Code chat that was left alone for a while arrive again. Claude shortens such a chat by itself, and Noyce took that for work, so every message stayed "Queued" until something was typed in the agent terminal.
- Antigravity no longer counts as signed out because it says so for a moment while it starts. Jake and scheduled tasks stopped and asked for a sign-in although nothing was wrong. The same goes for Codex while it tries a refused request again, and for these words in an answer or a command. A real sign-out is still noticed, and a message no longer lands in Antigravity's sign-in menu.
- When an agent makes a worktree and goes on there, the turn shows what changed in it. Noyce said "its changes were not kept" below the answer, as if the work were gone.
- "My laptop" no longer means the server Jake happens to be on.
- "Open its chat" under Jake's message opens a chat on another computer, on the desktop and on the phone.
- An agent keeps your browser, with your tabs and sign-ins, while you look at another chat or minimize Noyce. Before, it was given a hidden, empty browser without a word. When it does work in the hidden one, because no Noyce window is open, it is told so.
- A page that reloads itself on the first visit, as Reddit does, no longer counts as "did not load" when an agent opens it.
- A GitHub command line tool that hangs no longer keeps every bot at "Starting" for two minutes.
- A computer that is closed in the second after another one was added now hands Jake over at once.
- On a Mac, two worker plans could get the same number, and their workers were then mixed up. Every plan and every profile now gets a number of its own.
- The open chat in the sidebar has one rounded highlight that includes its menu, and chats no longer stick together.
- Jake's widget on Android shows the date of a reminder, not only the weekday, from the next calendar week on.
- On the computer itself, a chat you switch to opens at once. It waited behind slow lookups such as Git changes, pull requests and worker plans.
- A message that waited no longer stands in the chat twice, once as "Queued", after the agent has it.
- On a phone, every button of the picture viewer is in reach, "Select area" too.
- A computer on which Jake is off, such as a server that only runs agents, no longer puts its unused Jake in your account before the one you talk to.
- The database step for accounts also works when it is pasted on Windows.
- Jake names a computer whose name looks like a key, instead of hiding it.
- Web addresses in every terminal open with a click or a tap, also long ones that go over several rows. Ctrl or Cmd and click opens your own browser, and right-click offers the choice and copies the address.
- Sign-in pages open in your own browser, where you are already signed in.
- The time next to a background task counts on while you look at it.
- The terminal of a machine in Settings no longer shows up as a chat named after its folder.
- Reading Antigravity's limits keeps one log file instead of leaving a new one every minute.

### Installers

The Windows installers are not Authenticode-signed and may show a Microsoft Defender SmartScreen warning.

## 2.6.0 - 2026-12-26

Jake lives in your account and goes on when a computer goes off. Go back in a chat, watch replies while they are written, and let workers finish their work.

### New

**Jake**

- Jake is no longer tied to one computer. Signed in, he is kept in your Noyce account, sealed with a key that only your own devices have. Only your devices can read him. Without an account he stays on one computer, as before.
- When the computer he is on goes off, another one of yours goes on with him: the same conversation, memory, reminders and tasks. You choose which computer comes first in Settings > Jake.
- A new computer or phone is let in once, with a code, on a device that already has him. A recovery code brings him back when every device is gone.
- Your GitHub, GitLab, Bitbucket, Linear, Jira, calendar and mail sign-ins go with him, so you connect them once.
- Your recent projects are kept ready on the computer that is next in line. Settings shows how much room they take and can remove them.
- Ask for one thing on your laptop and another on your server in the same message, and he starts both at once.
- He can write in a chat whose agent does everything without asking, once you said yes for that chat. His message is on your side there, with his mark. You can take it back in Settings > Jake.
- He knows your computers and what is on them. Ask for work on a project that is only on another one, and he copies it to his own first. When that cannot be, he says why.
- With every computer off, your phone still shows the conversation. What you write waits until one is back.
- Remove a lost device everywhere: its sign-in, Remote and Jake's key end in one place, and Noyce lists what you still have to end yourself.
- Take a computer off Jake, and it loses his sign-ins at once. His words stay on it until you delete them there, so a stolen phone cannot erase him.
- A guide says what he can do, what he cannot do and where his limits are. It is linked in Settings > Jake and on his page.

**Chats**

- Replies grow on screen while the agent writes them, with Claude Code, Codex and Antigravity, on the phone too.
- Go back: choose Edit from here on one of your messages and the chat goes on from before it, alone or with the files as they were then. Earlier versions of the chat stay and can be opened.
- Every turn shows which files it changed, and what. Settings has a switch for it; turning it off removes what was kept.
- Find in chat looks through the whole chat, not only the part that is loaded.
- Claude Code's suggestion for your next message is shown in the message box. Tab takes it.
- The Up arrow brings back your earlier messages. A very large paste becomes an attachment, and can be put back in the text.
- A button takes you back to the newest message when you have scrolled up.
- Diagrams (Mermaid) and formulas are drawn in replies and Markdown files. You can select from them like from any other file.
- Pin a chat, or snooze it until a time. It also comes back when it needs you.
- Clean up old worktrees in Settings, merged or not. Noyce shows what each one still holds and asks before it deletes. Finished chats can be archived by themselves if you turn that on.
- Chats that were running when the computer or Noyce restarted are offered to be opened again.

**Workers**

- Workers of a plan run the checks, open the pull request and, if you turned that on for the chat, merge it.
- You can pause a worker and let it go on. The main chat can write to its workers, and a worker's chat shows all of its messages.
- A plan can have a spending limit. Noyce says so at 80 percent and at the limit, and starts nothing new after that.
- Heavy commands such as builds and tests take turns on your computer. `noyce turn <command>` does the same in a terminal.
- Agents started in Noyce use Noyce's workers before their own, so you can see and steer them.

**Agents, projects and settings**

- GitHub Copilot, Kiro, Kimi Code, Qwen Code, Auggie and Grok Build are full chats now, with messages, steps and approvals, and so is any other agent that speaks the Agent Client Protocol.
- Install, update and reinstall agents from Noyce. It shows the exact command first and runs it in a terminal you can see.
- One page lists the open pull requests of all your projects on GitHub, GitLab and Bitbucket.
- Every keyboard shortcut is in one list under Settings > Keyboard, and you can change it.

**Phone and Remote**

- Messages you write while your computer is off wait on the phone, encrypted, and go out when it is back.
- A notification opens its chat at once with the new message already in it, and switches to the computer it came from.
- When the selected computer does not answer and another one is on, Noyce asks whether to switch. When Remote is off there, it says so.
- The app opens from the phone itself, so it no longer waits for the network.

**Updates**

- Before an update changes how your chats are stored, Noyce keeps a copy of them. If an update fails or your computer stops in the middle, your chats are as they were.
- Settings > About shows the copies and how much room they take. You can go back to one, also together with the version before, or delete it. The newest two stay for 30 days. `noyce copies` does the same in a terminal.

### Fixes

**Chats**

- Your own chats could disappear from the list when they looked like a worker's. They are back.
- Sending a message moved the chat to the end while you were reading further up.
- A queued message stayed listed as queued after the agent had answered it, until the app was opened again.
- Two chats started at the same moment became one.
- An unsent message is kept when the app is closed by force.
- The mouse pointer blinked with every key you pressed. Typing no longer redraws anything but the text.
- Opened steps closed again when earlier messages loaded, and swapping two panes lost your place.
- Search shows a message once when the agent copied it into another log.
- `noyce stop` did not reach a chat whose agent had been started again.
- Terminal lines were cut off when a terminal got narrower. They wrap now.
- A command that ends in a quotation mark lost it, and a quoted Windows path was read wrong.
- A chat listed the worker plans of your other chats as if they were its own.

**Workers**

- A quiet worker could be put to sleep and then counted as failed.
- Going back in a worker's chat counted the worker as failed, or let it go on to merge. It waits for your next message now.
- Some worker chats showed neither the task nor the replies.
- Starting a plan seemed to hang. It answers at once and shows its workers starting.

**Notifications**

- Each chat has one notification. The newest takes the place of the one before.
- Workers no longer notify you, only the chat that started them. A worker that needs your answer still does.
- No notification for a message of yours that was delivered, and none for the chat you have open in front of you.
- A tapped notification could end in "chat not found" when it came from another computer.

**Jake**

- He said a chat runs on your phone when it was only shown there. He says which computer it runs on now, WSL and SSH machines too.
- He took a question without a question mark for a statement.
- He called a chat idle while its agent waited for jobs in the background.
- The first chat ever started on a computer, when it had full access, did not count as one, so he could write in it without asking.
- What is stopped, sent or failed was still listed under Working on.
- Merge conflicts and failed checks stayed in the brief after they were solved.
- Newsletters and automatic mail were shown as people waiting for an answer.
- The good morning says what happened, one line for each thing.
- After you cleared the chat the screen was black.
- Reminders, good morning, quiet hours and the calendar went by the clock of the computer he runs on, wrong on a server set to another time zone. They go by yours now.
- He never answered when Codex asked about new or changed hooks as it started. He goes on without those hooks.

**Everything else**

- On the phone the About page was empty. An error in one place no longer blanks the whole app.
- Short messages such as "Queued" go away by themselves.
- Every empty page says what will be there and what to do next.
- Approvals, or a small window, could squeeze the chat list to nothing. Jake, Tasks and Settings were on the phone twice.
- "Reopen your chats" came up while Noyce was still connecting. A failed check was shown in red at once although it repeats by itself.
- A user name or token in a project's Git address was kept in Noyce's database and could be shown. It is no longer kept, and old ones are taken out.
- A slow disk held up approvals and everything else.
- After an update Windows kept showing the old icon.
- The window opens at once and says that Noyce is starting. Noyce finds its service again within 5 seconds after a restart.
- The arrow of the Pull request row in the Overview is in line with the others, and the menu of a chat is no longer cut off.

### Faster

- News from one chat no longer redraws the others, and a new message no longer reads the approvals again.
- The chat list stays quick with thousands of chats.
- Starting a Claude Code chat no longer waits for a look at its version, up to a third of a second in WSL.
- Noyce no longer reads your whole Git history again for every commit.

## 2.5.2 - 2026-12-25

A new logo and a new look: lime on black, with moss as the second colour.

### New

- The N is redrawn, and every icon with it: Windows, macOS, Linux, Android, the tray, notifications and the browser tab. Jake keeps his copper.
- Lime marks the main action, moss what is selected or switched on, and amber what needs you, in the dark and the light theme.
- Dragging a pane shows the exact place it will take, for every kind of pane. Drop it on most of another pane, or on its header, and both become tabs; drop it near an edge to split. Swapping two panes is in the Move workspace pane menu.
- Pictures that a reply or a Markdown file names are shown in place.
- A home-screen widget for Jake on Android: what he is doing, dressed for it.
- Noyce updates itself on every platform now, not only on Windows: macOS, Linux (zip and deb), Android, and the `noyce` command with `noyce update`. Each download is checked before it is used, a version that does not start is replaced by the one before it, and Settings > About has a button to go back. If your system needs something from you, such as a password, Noyce says so first.
- Attach any file, and every agent gets what is in it, also when it cannot open the format itself: PDF, scans, Word, PowerPoint, Excel and their older versions, OpenDocument, books, notebooks, CSV, SQLite, Parquet, emails, archives, Photoshop, Sketch and more. The same files open in Noyce, where you can select from them. All of it is read on your computer. The full list is at noyce.dev/docs/file-formats.
- Video and sound for agents: pictures of the frames with their times, what changes on the picture, and what is said. It needs ffmpeg, and whisper.cpp for speech without subtitles; Noyce shows how to install them.
- Choose once whether your phone shows all your chats or only the ones you pick. Settings > Devices and phone changes it.
- Jake can do what you can do in Noyce: show a chat on your phone, answer what an agent asks, use a terminal, change what agents may do in a project, look after schedules and machines. What counts waits for your yes.

### Fixes

- A message the agent still held was shown twice.
- The Android home-screen widgets said "Sign in" although you were signed in. They are filled from your computer now, also when no usage is published to your account.
- Jake wrote to a new agent instead of the one already on it, said a chat was on the phone when it was not, and started a task over again and again after an error.
- Jake says which check failed and in which repository. A renamed repository was counted several times, and cancelled checks as failed.
- While a question of Jake's waited, he did not answer anything else you wrote.
- Jake said an agent was stopped when nothing ran, and offered a pull request for a project that is on no server.
- Jake could not start work in a project whose last folder was deleted, or with an own copy of a WSL project.
- Every message in the chat with Jake keeps its time.
- Jake with Antigravity did not answer until its folder question was answered in a terminal. A question an agent asks in its terminal can be answered through him.
- A Noyce that was started from inside a chat with Skip all passed that on to the Codex and Antigravity chats it opened.
- Codex and Antigravity asked for your OK before they could ask you a question. The question comes straight away now.
- The map of a long chat left out its first turns and numbered the rest from one. It says "at least" for changed files when the agent also ran shell commands, which can change files it does not name.
- The note about a handoff was lost in a chat with more than 1,000 entries.
- Removing an account, a rule, a sign-in or a device asks first, and what can be brought back offers Undo.
- The screen lock and saved chats on the phone say in plain words what they do. The lock screen no longer looks unfinished.
- Notifications on this device showed as on after you had turned them off.
- A phone that waits for your computer to accept it says so, instead of "not connected".
- An agent in WSL can name its own folders when it makes a worktree, a worker plan or a scheduled task.
- "Restart to update" did nothing in the first half minute after the download.
- Quitting Noyce could leave its background service running, and quitting twice in a row could leave Noyce itself open without a window.
- Errors in bots, workers and chat tools say what to do next.
- Signing in or out on the phone or the website could leave an empty page until you loaded it again.
- On a phone, a question taller than the screen hid its buttons, so a first chat in a project could not be started.
- Attached files show their own name, without the id Noyce saves them under.
- The hosted console on noyce.dev stayed empty when you were signed out.
- An Android phone with a very old browser engine showed an empty app. It says what to update now.
- In a narrow window the song in the footer covered the last agent's limit, and the chat's top row showed through the Overview.

## 2.5.1 - 2026-12-24

Jake works with every agent, and what 2.5.0 got wrong is fixed.

### New

- Settings > Notifications has a switch for each kind: long work done, an agent stopped, background tasks done or failed, limits low, running out or reset, and budgets.
- Clear your chat with Jake, or let him delete old messages after a time. Important messages, reminders, lists and what waits for you stay.
- Jake reads PDFs and large pictures you send him, with Claude Code, Codex and Antigravity.
- Jake can say which check failed, find tickets that are not assigned to you, and list the folders on your SSH machines.
- When an agent in a chat Jake opened asks you something, he passes the question on.
- A typed "yes" to Jake counts, as well as the button.
- Jake can look at the files, branches and commits of any project you opened, also without a chat in it.

### Fixes

- Jake with Antigravity: reminders, lists and tasks failed with "permission was denied".
- Pictures you attach reach Codex with your message.
- Files over 1.5 MB could not be attached in the desktop app.
- On the phone, one tap sends, the keyboard closes after it, and the page no longer jumps.
- A message that was delivered was still shown as waiting in the agent's queue.
- A Claude Code turn counted as done while it still worked, so a task could end early.
- Five folders of ended tasks stopped Jake from starting new work. He makes room by himself now, and unsaved work is kept on the branch.
- A task whose agent stopped can be tried again, and a task goes on when Noyce restarts while its agent starts.
- Jake says when his agent is signed out, and tells what came of a yes you gave later.
- Jake said an agent's limit was used up while some was left.
- Codex's update question and Claude Code's "Trust this repository?" no longer stop work nobody watches.
- A waiting Antigravity chat used a full processor core.
- An edit of the same length made right after a checkout could be missed when work was saved.
- The Insights page scrolled the whole window, and State could fill up with long commands.
- A phone linked to an older Noyce says that the computer needs an update.
- A deep command could end the background service.

## 2.5.0 - 2026-12-24

Jake, the sidekick you text: he puts your agents to work, on one computer or several, and asks before anything goes out. Switching agents hands over a brief built from what really happened in the chat. The Android app connects in about a second, and true black is the new look.

### New

- True black is the default look. The dark theme is now black instead of green-black, in the app, the Android app, the icons and the installer, and the app opens in it until you choose otherwise. A saved Light or Dark choice stays; if you use System, choose it once more.
- Settings > Appearance is new: Light and Dark each have their own preset, background, foreground and accent, with a code preview and a reset, and there is a font size.
- The "This desktop is signed out" banner is gone. Being signed out only stops phone access, so the Remote button in the title bar says it, with Sign in one click away.
- On a phone or in a narrow window a new chat's message box has one three-dot button instead of two: Thinking effort and Dictate are in Options.
- Select text in any open file and quote it, or ask about it in a side chat. The message names the file and its lines or page. It works in code, text, Markdown, web pages, PDFs, CSV and JSON, in changes and the Git pane, while you edit, with every agent, and on the phone.
- Select an area: drag over part of a picture, a drawing, a PDF page or a phone screenshot and add it to your message. It is attached as a picture with the file's name and where it was. With the keyboard, Enter places it, the arrows move it and Shift with the arrows resizes it.
- A chat now keeps a record of the work: commands and whether they succeeded, changed files, test results, tasks, requests and decisions, for Claude Code, Codex, Antigravity and OpenCode. It stays on this computer, holds no file contents or full output, and is deleted with the chat.
- Switching agents sends a new brief built from that record. A chat of up to about 32,000 characters goes over whole; a longer one keeps what is open, decided, changed and failing, plus the latest conversation. Read or edit it first, say what to do next, or add a summary from the outgoing agent.
- Overview > State shows that record. Tick requests off, remove what is wrong, rename the topic, or mark any message as a decision, a request or a rule.
- A chat that was handed over says what was carried over and shows the brief it was given.
- New MCP tools: `noyce_context` looks things up in the calling chat's record, and `noyce_record_decision` adds a decision to it.
- Settings > General has a brief size, and long chats can switch right away without asking.
- Jake can take tickets off your hands. Tell him which Linear, GitHub, Jira or CI sources to watch; he has one agent do the work in its own worktree, and another check it when you ask for that, then shows you the pull request and the ticket comment before anything is sent. He is off until you turn him on (`noyce jake on`), and `noyce jake status` says what he is doing.
- Jake reads pull requests for you. When your review is asked for he offers to go first, or send him the address: one of your agents reads what it changes, without running any of it, and he drafts the comment. It goes out after your yes, or on its own if you trust him with comments on pull requests. GitHub, GitLab and Bitbucket.
- Jake can start by himself when the checks of a main branch fail: Settings > Jake > Starts without asking > Failed checks.
- You can talk to Jake: ask him things, have him keep lists, set reminders and timers, do something later or every week, and start or change work on a ticket. He uses one of your agents with Noyce's tools only, so nothing goes through apps your agent account is connected to.
- Jake has his own screen, on the computer and on your phone when you allow it. It is a conversation: reply to a message, react to it, star it, search, send pictures and files. What he finished waits there with its text, ready to send or throw away. He has no terminal; for work in a project he sets an agent going and reports back.
- Choose the model Jake thinks with, next to the agent (Settings > Jake > Thinks with).
- Tell Jake which project a team's tickets are for ("SHOP is the shop app"). The tickets that waited for it can be started then.
- Jake says who is on it when work starts, and a tap opens that chat, on your phone too: every work chat he starts can be opened there.
- Name who does it and where: "do SHOP-42 with Claude Opus on high, in WSL". Without a name he takes an agent that has room.
- Jake can use your chats as you do: find, read, open, write in, stop or switch them, with any agent, and he tells you the answer when it is there. He never writes to an agent that skips all permissions.
- Ask Jake for what you would click in Noyce: make a folder, clone a repository by its address or by its name in your account, look at changes, commit, push, open or merge a pull request, tidy up chats. Pushing, merging and deleting always ask you first.
- Jake dresses for what he is doing: a hard hat while an agent of his changes code, glasses for a review, a magnifying glass while something is looked into, a headset for your calendar, mail and lists, a night cap in your quiet hours, and dark glasses when something waits for your yes.
- Your phone is back with your computer about a second after you unlock it, instead of up to eight. What you send while it connects goes out once it is there.
- Android: swiping back closes what is open, then goes from a chat to your chats. It only leaves the app when nothing is open, and the app stays as it was.
- Android: a notification from Noyce also brings the app up to date in the background, so what it is about is there when you open it.
- Android: Stay connected, in Settings > Notifications, keeps the link to your computer while agents work, or always. A small notification with Jake's face says who is working and who needs you, with progress when the agent keeps a task list. On Android 16 it is a live update next to the clock. It uses more battery and is off until you turn it on.
- A settings page you open on the phone before your computer has answered fills in by itself.
- Jake introduces himself. Drag through an example night and see it follow what you choose: what he watches, which agents do the work and what he may do without asking. Nothing is watched or started before you turn him on. Noyce's own setup has the same look and ends with him.
- The chats Jake starts are in the list like any other, with his icon, and what he asked the agent is marked as his.
- Settings > Jake: what he watches, which tickets go to which project, what he starts or sends without asking, and how much he may use.
- Jake watches GitLab and Bitbucket too, and the checks of all three code services: issues and reviews on GitLab, your own server included, and reviews on Bitbucket. Draft comments go to GitLab issues the same way.
- Jake can say good morning at a time you choose, with what waits for you and what the day has. He also brings up reviews that waited for a day, questions to you nobody answered, and what you wrote you would do and did not come back to. He says each once; both are in Settings > Jake.
- You can text Jake from Slack or Discord, in a direct message with your own bot. Link it with a code from Settings > Jake; nobody else who writes to the bot reaches him.
- Jake knows your calendar and mail once you connect them in Settings > Jake: a mail address with an app password (iCloud, Fastmail, Yahoo, GMX, mailbox.org, Gmail's mail and others, or your own server), or a calendar's private link, which also covers Google and Outlook calendars. Ask what is on, when you are free or who wrote; his good morning has both. He writes answers and events for you, and nothing is sent or changed before you say yes. He never marks mail as read and never deletes it. Passwords stay in this computer's secret store.
- The tray icon is Jake, whether he takes on tickets or not. He works while an agent works, looks up when something needs you and rests otherwise. It no longer shows a number. The menu has a part for him.
- Notifications say what happened: the name of the chat and the start of what the agent said, and Jake's messages in his own words with his picture. For your phone they are encrypted on this computer, so nobody in between can read them. A tap opens that chat.
- Settings > Notifications: choose what you hear about, with quiet hours.
- Tell Jake how you want it done and he passes it on: what to leave alone, who does it, and whether another agent checks it. He adds no steps of his own.
- Jake can use nearly every command of the app, change his own settings and your notifications when you tell him to, and repeat a reminder at any interval or on any days.
- One text can put several agents on several of your computers to work, in order: "Get Codex to check the plan, then have Antigravity build it on the Mac mini." Another computer with Noyce on Jake's list works, and so does an SSH machine without Noyce. The code goes along without being pushed or merged. One message shows who does what, where, and how it stands, and a tap opens that chat.
- A check Jake has made can send the work back to the agent who did it. After two rounds he asks you: one more, go on anyway, or stop.
- When a computer does not answer for ten minutes Jake tells you, and you can wait or name another one. If a computer, agent, project or plan is missing he says so and says what would work; he never swaps by himself.
- Tell Jake which tickets may start without asking ("start everything labelled bug in shop by yourself").
- Agents remember projects. What they learn about conventions, decisions and pitfalls is kept in a Markdown file per project that you can read and edit (`noyce_memory`).
- In a project you trust, Codex uses Noyce's own tools without asking first, as Claude Code does. Writes to connected services still ask.

### Changed

- Costs use a public list of dated model prices that Noyce downloads once a day. Each turn is priced at what the model cost on the day it ran, and your history is priced again once. Turn the download off in Settings > Advanced > Model prices, or with `NOYCE_AUTO_UPDATE=0`. An asterisk marks a cost with turns that have no known price.
- Sharing a chat with your phone is a switch in its Overview, Show on phone, instead of an item in the three-dot menu. If Remote is off on this computer, or it is signed out, it says so there and lets you fix it.
- Pictures opened from Sources, Files, Artifacts and Quick open show in the same popup as pictures in the chat, with Open in pane in it.
- Messages that wait for the agent are in the chat now, at its end, as lighter bubbles, instead of in the Overview. Point at one or tap it to send it now, edit or remove it. Once sent it takes its place in the conversation.
- Picking a thinking effort closes its menu; the Done button is gone.
- The button that marks a message shows for the message you tap or point at, not on every message. Marking, plan mode and Report a problem each have their own icon.
- The new chat box names the agent's model and no longer shows a limit; limits are in the menu it opens.

### Removed

- Proof is gone: the `noyce_proof_add` and `noyce_proof_list` tools, the `noyce proof` command, and the two habits that asked agents for it. Files attached before stay in the `proof` folder of the Noyce data folder; delete them there if you do not want them.

### Fixes

- New models no longer show without a price in Insights, or at the higher price of an older one.
- When an agent makes its own Git worktree and works there, the chat shows that worktree's branch, changes, files and pull request. It kept showing the ones of the folder the chat was opened in.
- Two chats or repository setups started at the same instant can no longer get the same ID.
- A file keeps its code colors while you edit it. The editor showed everything in one color.
- On a new computer, a chat you start shows its first answer at once. It waited until Noyce had read all of your old chats.
- PDFs open in Noyce. They showed as an empty box before.
- On a phone the end of an open file is no longer below the edge of the screen.
- Jake answers on a computer where Codex has MCP servers of its own; Codex did not start for him there.
- A task or automation with Antigravity no longer counts as finished right after its first message.
- Jake no longer says that he ended without an answer after he did answer.
- An open conversation with Jake no longer asks for itself over and over. With Jake on another computer this could hold up the rest of the window.
- When the agent Jake thinks with quits without an answer, another one takes over, and if there is none he says so. He was silent before.
- A source you just connected gives one message for each team, not one for each ticket.
- A used up limit counts for its own models only. On Antigravity, Jake goes on with Gemini when the limit of Claude and GPT is reached, and the other way round.
- "Tell me which one and I will do it" is no promise Jake reminds you of.
- A chat that goes on with another agent keeps its sources and subagents. Sources also lists files sent long ago, not only those in the messages on screen.
- The phone shows one small pill when the computer cannot be reached, instead of several banners, and only after a moment. A connection that drops or was in the background comes back quietly, one that still works is kept, and while the app starts it shows loading instead of an empty list or "offline".
- A chat in WSL says so also when its agent has stopped, with the limits and models of that distribution, and this computer has one name in the overview and the status bar.
- Chat history is read after every start. Before, a start while the database was busy could leave it unread until the next one.
- A yes given after a minute or more counts in every agent. OpenCode and Antigravity gave up on a waiting GitHub, Slack or other request before you answered. A request also goes away when the agent that made it has stopped.
- Buttons on the phone and on noyce.dev/console no longer have a thick outline.
- The menu that marks a message is no longer cut off at the edge of the chat or hidden behind the message box.
- An agent that never answers no longer shows as typing without end, in any chat and with any agent. It says what went wrong, such as an expired sign-in.
- State opens for a chat whose agent is running. It said it could not read the chat's record.
- Jake tells you about questions of the agents that work for him, and no longer about those in your own chats.
- A limit is named in full in notifications, for example "Antigravity's limit has reset".
- A page in the browser pane no longer covers pictures, dropdown lists, tooltips, menus and notices that open over it. A narrow browser pane shows its whole toolbar and stays in its place, and the Add pane menu is no longer cut off in a short chat.

### Installation note

The Windows installers are not Authenticode-signed and may show a Microsoft Defender SmartScreen warning.

## 2.4.3 - 2026-12-22

A much lighter daemon while idle or with a chat open, no more false "Limit reached." warnings, and project trust that holds for WSL projects.

### Fixes

- The daemon no longer uses about a core while nothing happens. New indexes cover the reads repeated while idle and with a chat open, whole-history totals are kept until the database changes, a chat's host is found without reading every chat, and unchanged limit readings are folded into one row and kept for two days, so the limit table stops growing by tens of thousands of rows (`#820`).
- "Limit reached." shows only for a real limit screen or error, not when the words appear in a reply, a file or a command's output, for every agent (`#820`).
- A WSL project set to Skip all no longer says "Trust: ask" or keeps prompting, Codex and Antigravity in WSL start in the right folder, and a WSL project no longer appears twice (`#817`).
- The pin control in a chat pane is an icon with its name in the tooltip, and the effort control names the agent's default level instead of "Select effort" (`#820`).
- New checks keep idle load, the cost of repeated reads, table growth and windowless launches on Windows from regressing (`#820`, `#806`, `#807`).

### Installation note

The Windows installers are not Authenticode-signed and may show a Microsoft Defender SmartScreen warning.

## 2.4.2 - 2026-12-21

All-agent automations, always-on SSH Remote setup, new MCP tools for agents, worker lifecycle and sidebar cleanup, phone/Remote recovery fixes, and web dependency updates.

### New

- Automations and scheduled tasks now run with OpenCode, generic CLI agents, and saved CLI profiles across local, WSL, and SSH machines (`#718`).
- One-button always-on headless Remote setup from SSH machine cards (`#765`).
- New MCP tools for agents: `noyce_worker` (`#768`), `noyce_targets` (`#769`), `noyce_worktree` (`#770`), `noyce_automation` (`#771`), `noyce_running` (`#772`), and `noyce_pr_status` (`#773`).
- Workers pane: collapsible plan groups, collapsed worker details by default, Markdown-rendered reports (`#775`), `Needs you` badges, notifications, and clickable attention toasts (`#779`).
- Agent graph groups orchestration plan workers into one collapsible plan node under their lead chat (`#776`).

### Fixes

- Hide worker chats from the top-level sidebar by default, prefer worker labels, and add safe worktree/plan cleanup (`#777`, `#792`) while keeping tray/taskbar badges focused on user chats and workers needing attention (`#778`).
- Settle killed or force-cancelled Antigravity subagents so they do not stay stuck as working (`#774`).
- Include `remote_exposed` in desktop `GET /api/v1/sessions` so shared chats can be removed from Remote (`#766`).
- Fix phantom initial pending message bubbles (`#780`), ignore superseded quota pools in auto-resume (`#786`), and show server-acknowledged durable auto-resume status (`#787`).
- Worker lifecycle reliability: distinguish quota/turn failures from completion, follow resumed worker sessions, and check quota only for providers used by a plan (`#789`).
- Handoff proposals accept a continuation briefing and auto-continue on approval (`#796`).
- Long-chat handoffs keep the latest 12 messages within the context budget, mark clipped messages, and preview recent turns alongside the editable summary (`#804`).
- Show handoff preparation and AI summary progress, offer retry after fallback, align Antigravity summary deadlines, and preserve edits when an older response arrives (`#803`).
- Give chat notices distinct keys to prevent duplicate Resume and CLI exit messages (`#805`), and update compact-composer interaction checks (`#802`).
- Remote chat catch-up: when opening or resuming a stale cached chat with more new events than the page limit, jump straight to the latest messages instead of replaying deltas chunk by chunk.
- Phone and Device pane: compact keyboard-open composer, used-quota Limits bars, attachment/reconnect recovery (`#785`, `#795`), clear stale screenshot-fallback note on live H.264 frames, and 4s timeout for live phone taps.
- Security and test reliability: resolve `dompurify` and `semver` advisories in `web/` (`#781`), strip inherited `CARGO_TARGET_DIR` on agent launch (`#784`), and harden CI test fixtures (`#783`, `#793`, `#794`).

## 2.4.1 - 2026-12-19

Agents can drive your Android phone from the Device pane, pairing over Wi-Fi with a QR code, a calmer and much faster Running page, exact limits per place, and many fixes for the phone, Remote, SSH chats and narrow panes.

### New

- Pair an Android phone over Wi-Fi with a QR code in Device setup, or with the pairing code, and disconnect it from the same place. A failed pairing says what to do before adb's own words.
- The Device pane and the `noyce_device` agent tools are on the landing page, the README and the docs, with a clip of an agent driving a phone.
- The Running page is grouped by place (this computer, each WSL distro, each SSH machine), one line per chat or Compose project, with details on demand. It reads only recent chats, so it fills in well under a second instead of several, and lists only what runs. Running has its own sidebar icon.
- Each agent's exact-limits switch and limits source are on its card in Settings, Agents. Exact limits are reported per place (this computer, each WSL distro), and Antigravity limits are read in every running WSL distro.
- Claude Code chats Noyce starts get Noyce's limits status line when you have none of your own. Noyce never writes it into Claude's settings.
- The landing tour keeps six major features; the rest are in a four-column Also in the box.

### Fixes

- Subagent chats show the task and every follow-up the lead chat sent them, for Claude Code, Codex and Antigravity, and are marked watch-only instead of showing a dead message box. A Claude Code subagent ends when it hands back its report.
- A chat whose turn ended while background subagents still run shows Idle with the subagent count, not Working. The footer under Claude Code's prompt is never read as the step.
- A long pasted message that quotes a `>` is sent, not left waiting for Enter.
- Noyce no longer rewrites Claude Code's settings when it starts. A moved Noyce is reported in the Home checklist and in Settings, and repaired only through Set up or `noyce integrate`. Hooks are never set up from a temporary Noyce folder.
- The chat pane works at any width: Send and Stop stay in the box, Compact, Dictate and Send later fold into a More menu, and the hint in an empty message box stays on one line.
- The browser address bar follows the page that is open, a page-started navigation leaves no stale error, and New tab sits right after the last tab.
- Device: live video works in the desktop app and says why it fell back to screenshots, logs come from one app, a WebView app's whole UI tree is read the first time, and Wi-Fi pair and connect failures are reported as failures.
- Phone and Remote: Insights and Limits load over the link instead of showing zero, the chat list loads faster and says when it did not load, one Remote switch, stale desktops can be removed, the phone tabs hide while you type, Android keyboards no longer type terminal text twice, and integrations are listed in phone Settings.
- The account directory shows a generic desktop name while phone access is off.
- SSH: agents start with long messages, older tmux and zsh, a detached chat reattaches from its terminal pane, a remote agent ends when its chat is deleted, and Noyce says when one never took its first message.
- The chat list is built in linear time, never under the shared database lock, and identical builds are shared.
- A dead sign-in's old limits are cleared even where the agent is unused, and a moved Claude status line is not counted as a limits source.
- Docker Desktop's own WSL distros are left out of WSL lists, and a stopped Kubernetes cluster is described in plain words.
- Menus close on Tab and give focus back, and several labels and dialogs read correctly to screen readers.

## 2.4.0 - 2026-12-19

A new mark, chats that pick up by themselves when a limit resets, honest costs everywhere, sign-in from a terminal, agent sign-ins you can copy to your other machines, and Docker and Kubernetes on the Running page.

### New

- The Lanes mark replaces the old N in the app, the tray, the installers, the Android app and its widgets, and the website.
- Auto-resume continues the work: when the limit of a Claude Code or Codex chat you queued resets, Noyce reopens it and sends one message, "The usage limit has reset. Continue the task from where you stopped." It never sends it while the agent is working or waiting for an approval. Noyce queues a chat only when it has a recent reading at the limit.
- `noyce account login` signs in from a terminal, including on a server with no desktop: open the link, then paste the code from noyce.dev/auth/cli. `--email` signs in with a password instead, and `noyce account logout` signs out.
- Sign-in sync: agent sign-ins are sealed end to end and copied only to machines you approve with a pairing code, SSH machines included.
- The Running page shows Docker containers (Docker Desktop, a plain engine, Podman and engines inside WSL) and Kubernetes pods, on this computer and on SSH machines your chats ran on. Containers a project started can be stopped.
- Scheduled automations can run on SSH machines, chosen with the Tasks picker.
- Agent tools can change an issue's state and create issues in Linear and Jira, behind each integration's Agent tools choice.
- The new chat screen opens on the message box. Folder, place and repository are one chip, the repository picker is a dialog, and compare, worktree and account options sit next to Send.
- Settings shows the Homebrew and AUR update command. Noyce installs with Scoop and Homebrew.
- Turning on Exact limits, in the app or with `noyce limits enable`, now says plainly what it can risk.

### Permissions

- Nothing Noyce starts on its own gets an agent's skip-permissions flag: auto-resume, an automatic switch at a limit, a restart after a crash, scheduled tasks and bot runs. In a project set to Skip all permissions they start at Trust fully, and a run's chat keeps the run's own access. Project trust lists such a chat, and Restart agent starts it again at the project's level.
- Antigravity uses its scoped options (accept edits, in its sandbox) at Trust fully and in unattended runs. Only Skip all permissions passes its skip flag.
- Edits outside the project, to files that can run code, from WSL or SSH chats, or that name no file always go to you, even at Trust edits or Trust fully.

### Fixes

- A cost with no known price is never shown as $0.00. When none of it has a price it says Cost not known; when part of it has none, the priced part says so too: with an asterisk in the app, and in words in the Android widgets and `noyce report`. Every estimated amount carries a ~, and the Android widgets no longer show EST badges.
- Custom prices count in project totals.
- WSL finds agents installed in `~/.local/bin`, nvm and other folders; SSH machines use the same lookup.
- The agent picker lists only installed agents, and a missing CLI is refused before launch with a clear message.
- A new chat runs where its folder lives: this computer, a WSL distro or an SSH machine.
- Drafts survive navigation and reload, a model switch in an idle chat shows at once, and panels no longer flicker while they refresh.
- Noyce answers the agent's "Trust this folder?" question in repositories it cloned, on SSH machines and VMs too.
- `noyce doctor` never starts an adb server, and nothing Noyce starts holds the folder it was started from.
- Notification launches leave nothing behind, and a problem report includes the daemon's and the desktop app's logs.
- Exact limits are read every minute, as the docs now say.
- Docs, the website and the README describe costs, limits and permissions the way the app shows them.

## 2.3.2 - 2026-12-16

The stable release of everything since 2.2.3: the Petrol & Copper look, agents on your own machines over SSH, chats that start from a repository, and one Tasks page for GitHub, Linear and Jira.

### New

- Windows on ARM: a native ARM64 desktop app with its own setup, `Noyce-Setup-arm64.exe`, built and install-tested on a Windows on ARM machine in CI. It updates itself like the x64 app.
- Start from a repository on an SSH machine: Noyce clones it into `~/noyce/repos` there (or updates the copy already there) and starts the chat in it. Your GitHub, GitLab or Bitbucket sign-in is used for that clone only and is never saved on the machine.
- Tasks has a Runs on choice, so a task's chat can start on an SSH machine with the agents found there.
- GitHub: after you sign in, Settings asks you to pick the repositories Noyce may use and notices when you are done. When the Noyce app is not installed but the GitHub CLI is signed in, Noyce uses that sign-in for the repository list and clones.
- The model menu shows Claude versions ("Opus 5.5") as your chats ran them, and a chat on a full model ID shows a readable name.
- Terminals copy and paste: Ctrl+C copies a selection and otherwise interrupts, Ctrl+Shift+C copies, Ctrl+V and Shift+Insert paste, and right-click copies or pastes.

### Fixes

- The start screen names the folder choice for where the chat runs, and no longer shows a limits note for SSH machines.
- The hover sidebar closes after you pick a chat or a page.
- The floating tablet Overview starts closed and closes when you click in the chat.
- The GitHub repository list shows a setup step with a button instead of a red error when the Noyce app is not installed yet.
- Docs, README, Privacy and Terms cover the sign-in service, the Noyce GitHub App, agent tools and SSH machines.

## 2.3.1 - 2026-12-16 (pre-release)

### New

- Tasks: GitHub issues, Linear and Jira in one page in the left pane, and in the phone's bottom bar in place of PRs & Linear. Filter to what is assigned to you, by Open, Closed or All, or by search, then start a chat or a worktree for an issue, or send it to a chat that is already working.
- A first-time SSH guide walks through making a key, copying it to the machine and trusting it, linked from Settings > Machines.

### Fixes

- The unpinned sidebar opens on hover the same way the toggle opens it, pushing the workspace and the browser view over in one smooth motion. The icons no longer move between the rail and the open sidebar.
- Linear search and Show cover every issue, not only the page in view, and Next no longer repeats the first page.
- Switching task source no longer leaves the previous source's issues on screen. A project that is not a GitHub repository gets a plain explanation.
- Linear, Jira and Bitbucket sign-in explain how the workspace or site is chosen.
- Overview sections no longer overflow a narrow pane.

## 2.3.0 - 2026-12-16 (pre-release)

A new look, agents on your own machines over SSH, and chats that start from a repository.

### New

- Petrol & Copper: a green-black dark theme and a warm paper light theme, with copper for calls to action. Badges and short status words became icons, with the words kept as tooltips and for screen readers. Integrations show their own marks.
- Agents on SSH machines: add a machine in Settings > Machines, see which agents are installed and signed in, open a full terminal there, and install or sign in with Run in terminal. Remote chats are named for their machine, such as "Codex on build-box", and keep their own project.
- Start from a repository: give a GitHub, GitLab or Bitbucket repository or a clone address, and Noyce clones it, makes the chat's worktree and asks the project trust question before the agent starts.
- The phone can use terminals it opened, and typed input echoes sooner.
- Integration tools: agents use typed GitHub, GitLab, Bitbucket, Linear and Jira tools that ask before each write unless you allow it under Agent tools.
- Agents can open, split and resize workspace panes. Each chat's Overview shows which MCP servers its agent got and why any were left out.

### Fixes

- Stop ends the background terminals Codex started, in terminal and protocol chats. Woken protocol chats stay in protocol mode.
- A chat on an SSH machine no longer moves to an unknown project.
- The floating tablet Overview closes when another pane opens and stays on screen at 768 px.
- The composer's account button is named apart from the profile switcher.

## 2.2.3 - 2026-12-14

### New

- Profiles keep work and personal agent accounts, integrations, bots, and browser data separate. Bots can run on a selected primary host.
- Headless Linux hosts can pair with Remote, import a profile, and report Docker and Kubernetes activity. Linux ARM64 builds are available.
- The phone app adds dedicated Chats, PRs & Linear, Hosts, and Settings tabs. Remote sync sends only new chat events, and the encrypted cache keeps recent chats readable offline.
- Android adds Activity, Limits, Today, and Waiting widgets. The Device pane has clearer controls for Android and iOS previews.
- The Browser adds persistent tabs, bookmark and history suggestions, local dev server shortcuts, and themed recovery pages. Browser commands can run in headless Chromium when no desktop pane is available.
- Settings > Linear saves and tests a personal API key for the current profile. Linear Tasks only needs read access.

### Fixes

- Codex, Claude Code, and Antigravity can switch using the provider default when the catalog is unavailable. Codex keeps using its last valid cached model list after 24 hours.
- Hosted Antigravity chats show a question card when the agent calls Noyce's `ask_question` tool.
- Image browsing starts within the reply, can expand to the whole chat, and supports Sources and Artifacts. Image previews are available through the phone's encrypted cache.
- The phone's Overview back button closes the active pane. The device screenshot, tap, crash-check, and idle tools handle common Android edge cases.
- Switching agents from a quota warning now offers the Noyce or AI summary choice. Handoffs carry up to 32,000 characters of history, summarize the newest dropped turns, and include the last assistant result.

## 2.2.0 - 2026-12-10

The phone app opens in half a second and keeps up while agents work, Spotify plays from inside Noyce, agents can see and drive an Android phone or iOS Simulator, and the whole interface has been reworked.

### New
- Spotify in Noyce on desktop: connect your own Spotify app once, then play, pause, skip, seek, shuffle, repeat and switch devices from a popover or a docked pane, or from the Command Palette.
- Agents can control devices. Turn on "Let agents control devices" and an agent can take screenshots, read the screen and tap or type on an Android phone (USB or Wi-Fi) or an iOS Simulator. The Device pane shows the live screen and a setup checklist. From the phone app, agents can only take screenshots, list devices and read their status.
- Android home-screen widgets show a real preview in the widget picker.
- Settings is a full page, and its search finds settings inside pages.
- One layout for every integration page (GitHub, GitLab, Jira, Linear, Slack, Discord). Jira shows a list with a preview, priority and last update.
- The PR pane shows the description as formatted text and a checks summary; Merge is the main button only when checks pass.
- A reworked light theme, a tablet layout from 768 to 1100 px, and a back button in phone chats.

### Faster
- The phone app opens from its local copy in about half a second, then catches up with only what changed.
- Sending from the phone answers in about the same time on any screen size, and a slow request no longer holds up the others.
- Terminal echo on the phone is about 100 ms.

### Fixes
- Typing a message that starts with ! to Claude Code, Codex or another terminal agent runs it through Noyce's shell mode, never the agent's own bang mode.
- Phone pairing works on older Android System WebView versions that lack WebCrypto X25519.
- Dropdowns no longer close themselves inside scrolling menus.
- The desktop window recovers by itself if its page stops responding or crashes.

## 2.1.1 - 2026-12-08

Chats are no longer stopped while they are working, panes stay where you put them, and agents can use the browser from any chat.

### Fixes
- Chats are no longer stopped half an hour after they start. Noyce measured how long a chat had been idle from the moment it launched whenever it could not read its activity, so a busy chat was hibernated exactly on its idle timeout and lost its tools and approval settings. A chat whose activity cannot be read is now left alone, and a terminal or other agent Noyce does not record is measured from what it actually wrote.
- A chat that was stopped this way no longer comes back as somebody else's, read-only, asking you to continue it in Noyce. Its own records were being deleted; they are kept now.
- Stop works on a chat whose host has gone. It stopped the bookkeeping but left the agent running in its terminal.
- Panes stay where you put them. Dragging could leave two panes drawn on top of each other, lose one on a narrow window, or move a pane you had not touched.
- Opening two files in one chat no longer shows one file's contents under the other's tab.
- Agents can use the Browser pane in any chat. An action used to wait for you to be looking at the pane, so an agent working in a chat you had left did nothing and gave up after thirty seconds. You still see the tab it opens, what it is doing and a Stop button, and Noyce tells you when it is happening in another chat and takes you there.
- When a browser action cannot run, Noyce says whether the chat was open or the page did not finish, instead of one message for both.
- Workers no longer report a cancelled or unfinished task as finished, and no longer open a pull request on work with no report behind it.
- Workers find Claude, Codex and Antigravity installed for a whole WSL distribution, not only inside a home folder, and Windows and each distribution are offered separately.
- Compact is offered only for agents whose own command list has it.
- Subagents that have just started are listed as starting, not finished.
- Codex MCP permission prompts are recognised by their own wording, so chat input is no longer held open on menus that need no answer.
- The process monitor is gone from Home, a long track title no longer pushes the media controls out of the footer, and Limits opens in its own window instead of a clipped menu.
- A chat keeps its folder when the agent running it reports none.
- Continuing a Claude Code chat works again when the agent had moved to another folder, including chats in WSL. Noyce recorded the folder the agent last changed into, so Claude started elsewhere and reported "No conversation found", and Resume was offered again and again. Chats are now resumed in the folder they started in, and chats saved by earlier versions are repaired.
- Chat text no longer shows `<REDACTED>` in place of session ids, commit hashes, settings such as `max_tokens=4096`, or code. Keys, tokens and passwords are still hidden. Text saved earlier stays as it was saved.
- Security: takes the patched serde_json for RUSTSEC-2026-0649 and RUSTSEC-2026-0650.

## 2.1.0 - 2026-12-07

Agents can ask you questions and drive the Browser pane, a Discord bot runs agents from your server, and a long list of fixes for chats, the phone and limits.

### Features
- Question and permission cards: when an agent asks a question or needs permission, a card appears above the composer and on your phone. A Plan mode toggle shows for agents that report one.
- Discord bot: mention the bot (or its role) or send it a DM to start a run in its own thread. `/noyce run`, `status` and `stop`, with Approve and Deny buttons limited to people you allow. "Default for all bots" sets the model and effort once.
- Agents can control the Browser pane: click, type, scroll, read the page and take screenshots, only in their own chat's pane, with a Stop button. Card, bank and one-time-code fields are refused.
- Long-chat handoff keeps pinned messages, the latest plan and decisions from the middle of the chat. Choose Ask, AI summary or Noyce summary, and edit it before it is sent.
- Agent graph: a big-picture view of sessions, subagents and results.
- Running view: background tasks, processes and ports each chat started.
- Media controls: play, pause and skip whatever is playing on your computer from the footer or your phone.
- Thinking effort for Claude, taken from the CLI's own list of levels, and Compact for agents that have it.
- Agent habits: ask agents to check limits before long work and more, with per-project overrides.
- Settings are grouped into six sections with search.
- Recent chats stay readable on your phone while the desktop is off, stored encrypted on the phone. Turn it off or clear it in Settings > Security.
- `/` in the composer lists every command the agent's own `/` menu has.
- Terminals get a shell menu per workspace and a per-project default.
- Browse images with the arrow keys and swipes.
- Each place an agent runs has its own sign-in: this computer and each WSL distro can hold their own long-lived Claude token. The limits strip shows the account closest to its limit, with a "+N" button when there are more.

### Fixes
- A sent message no longer shows twice, finished chats no longer stay "thinking", and the first message to a new chat is sent instead of queued.
- A message to a hibernated chat no longer sticks in the queue, and Open as main chat swaps the chats.
- Phone: replies arrive faster, the draft clears after sending, and the chat uses the full screen height.
- Claude stays signed in for bots and schedules. A run that can't sign in stops and tells you how to sign in for that place, instead of failing quietly.
- WSL Claude limits refresh, idle agents' limits stay current, and "Limit reset" is no longer repeated.
- Antigravity file links and links in backticks are clickable, and Antigravity finds the Noyce tools.
- Codex can use the Noyce tools: their approval requests now show as cards.
- The Files tab shows the project folder, chats are grouped by project, and chats link to their transcripts.
- WSL path variables are converted for every agent, and WSL terminals no longer run Windows PowerShell.
- The overview divider moves past 45 percent, the tab strip scrollbar no longer covers the active tab, and the `/` and `@` menus fit in the window.
- New logo.

## 2.0.1 - 2026-12-06

Fixes for the desktop app on macOS and Linux, and a way to uninstall cleanly.

### Features
- `noyce uninstall` removes Noyce's Claude Code hooks, status line and MCP entry and the `noyce` links on PATH, then says how to remove the app for your system. `--purge` also deletes your Noyce data. New guide: noyce.dev/docs/uninstall.
- The "This desktop is signed out" banner has a Close button, and stays closed on that device. Sign in later from Settings > Account.

### Fixes
- The desktop app now adds the `noyce` command for terminals on macOS (`/usr/local/bin/noyce`, asking for your password if that folder needs it) and from the Linux zip (`~/.local/bin/noyce`). It offers this once, the next time you open Noyce after setup, and Settings > General has an Add command button. The Debian package links `/usr/bin/noyce` itself.
- The macOS menu bar icon is menu bar size and follows the menu bar's light or dark look. The number of running sessions shows beside it.
- In macOS full screen, the title bar no longer leaves an empty gap where the hidden window buttons would be.
- The Include Noyce logs and Include device details checkboxes in Report a problem are checkboxes again, not full-width bars.
- The macOS and Linux npm packages keep the execute bit on the `noyce` binary, so `npx @noycedev/cli` starts instead of failing with a permission error.

## 2.0.0 - 2026-12-05

Noyce 2.0: a new name, a new look and a privacy pass. Installing it over a 1.x install carries everything over: your history, settings, projects, worktrees and agent hooks.

### Breaking changes
- The command is `noyce` and the npm package is `@noycedev/cli`. The previous command name and its environment variables keep working for two releases.
- The website, web app and Android app move to noyce.dev, and Remote uses relay.noyce.dev. Phones and browsers sign in and pair again once.
- 1.x installs do not update themselves to 2.0. Install 2.0 from noyce.dev.
- Signing in on the desktop no longer turns on Remote or account sync. Turn them on in Settings. Desktops that already had them on keep them.

### Features
- New look in the Lahore Heat colours, and a rebuilt website.
- Settings > Devices and phone on the web and Android app lists your desktops and paired devices, with Remove.
- Settings > Account on the web and Android app can export your account data and delete your account.
- `noyce doctor --network` lists every server Noyce can contact and whether it is on for this install.
- Windows setup is a step-by-step wizard: license, install folder (no administrator prompt), desktop shortcut, start at sign-in and the `noyce` command in PATH. It replaces an earlier install and keeps your data. macOS ships as a `.dmg`, and the Linux packages get a full desktop entry.
- Report a problem: a footer shortcut opens Settings > Report a problem. Describe a bug, problem or feedback, and choose whether to include Noyce logs and device details (off by default, with a preview of exactly what is sent and secrets removed). Replies come to the email you give.
- Settings can give Noyce's Claude runs a long-lived token made with `claude setup-token`, so the Claude CLI stops being logged out when several runs refresh at once. Off by default.
- Files Noyce can't show offer Open in external app and Show in folder. Web links, PDFs and HTML pages open in the Noyce browser pane; right-click a link to open it in your external browser instead.

### Privacy
- A paired phone or browser loses access after 90 days without connecting.
- Activity records are deleted after 30 days, and deleting a chat's history also deletes its attachments.
- Signing out on the web or Android app removes that device's push address.
- New privacy notice, terms and trademark policy.

### Fixes
- The console stays fast on a busy computer: lists and limits use their own database connections, a missing index is added, and history import no longer retries files it cannot open. Requests that took up to a minute now answer in under a second in our load test.
- The footer shows every account with limits, like Insights: old readings are dimmed and marked, and both pick the same limit.
- Timeouts say what happened and how to recover instead of "signal timed out".
- Codex's first-run sign-in screen shows as waiting for you instead of Working forever.
- Agent-written commit messages see the content of new files.
- Noyce explains a missing AppData folder instead of crashing at startup.
- MCP servers no longer report errors for folders inside a Git worktree's metadata.
- On a phone, the pull request tab and plugin panes fill the screen instead of rendering blank.
- Setup removes the old "Open with Noyce" Explorer menu from a 1.x install even when Windows recorded its folder by the short 8.3 name.
- The Activity pane loads again; it failed on every desktop.
- The phone message box stays on one row, and the Activity pane matches the other panes.
- The sign-in page uses the site header, with no duplicate theme switches.
- Badges are plain text instead of pills.

## 1.5.0 - 2026-12-03

Noyce becomes a full agent development environment. Everything since 1.4.0:

### Features
- Workspace: instance-based panes, dockable Overview, saved layout presets, embedded browser pane with persistent profile, history, bookmarks, downloads, find and zoom.
- Git: dockable Git pane with staging, stash, commit, push and pull request; branch picker; cross-worktree conflict prediction; per-worktree dev ports and preview links.
- PR loop: checks, review fixes, draft state, stacked PRs, CI watch, and review actions (approve, remove approval, mark ready, convert to draft) for GitHub, GitLab and Bitbucket.
- Forges and tools: GitLab merge requests and pipelines, Bitbucket Cloud, Jira issue-driven work, Slack notifications for agent events.
- Agents: lead chat runs outside agents as workers, generic CLI agent adapter, session hibernation, per-repo setup recipes with a consent gate, proof attachments with review state.
- Line comments on diffs sent to the agent, full-text search across chat messages, unified activity feed across worktrees.
- Persistent queued messages and terminal scrollback.

### Fixes
- Phone: Git pane, review and diff sheets above the tab bar, 44px targets, typing order and queueing.
- Clear what/why/recovery errors for integrations, sign-in, worker start and forge refusals.
- Claude workers fail fast with a sign-in message instead of hanging.
- Folder picker race, PR panel on new chats, subfolder change paths, proof screenshots under the console CSP.
- Console bundle builds identically on every platform.

## 1.3.7 - 2026-11-30

The phone becomes usable for real work: typing, the queue and the agent terminal.

- Typing on a phone stays in order. The message box is no longer rewritten on every key (React re-set it, and Android keyboards then put each letter in front of the last), and the 1.3.6 caret workaround is gone. Android: the app shrinks the page for the keyboard once, not twice, so it no longer collapses to a thin strip that hides the message box while you type.
- An unsent message survives a chat list refresh, and a chat no longer flashes back to a loading skeleton when the connection changes or a turn ends.
- The queue: a message sent from the phone while the agent works is queued, as on the desktop. Everything queued goes in together, in the order sent, when the agent is free, instead of one message per turn. Send now stops the current turn and sends that message next. Editing a scheduled message can change its time.
- The chat says when the agent waits for your permission in its own terminal (Claude Code and Codex), with Answer in terminal, instead of showing it as working. Queued messages wait until you have answered.
- The agent terminal works on a phone: two screens viewing it no longer resize the agent back and forth into garbled output, a screen takes the size the agent draws for and scrolls sideways when it is wider, touch screens get Esc, Tab, Shift Tab, arrow, Enter and Ctrl C keys, and the page stays above the keyboard.
- Remote: Reconnect recovers a link that only an app restart used to fix (a dead send no longer blocks later connections, and setup steps and handshakes time out and retry).
- Phone: the Files list shows in the overview, file previews read as one block of code, Send later opens as a titled sheet with a close button, and Insights counts tokens per project.
- The high-contrast focus ring no longer draws a second outline inside the message box.

## 1.3.6 - 2026-11-30

Phone reliability, a real git Changes list and code colors.

- Typing no longer comes out reversed. Keys typed into an agent's terminal are sent strictly in order (separate requests could arrive out of order and turn "hey" into "yeh"), and the message box keeps letters in order even when a phone keyboard drops the caret to the start.
- Android: opening the keyboard no longer squeezes the app into a thin strip (the keyboard was subtracted twice), so fields and the workspace terminal show what you type. The status and navigation bars take the colors at the top and bottom of the screen, and notifications and the status bar show the Noyce mark.
- Remote: a phone coming back from a lock or another app reconnects by itself instead of needing a restart (the relay replaces its dead link and asks the desktop to start a fresh session, and the desktop answers a returning phone with a new handshake). The relay never pings desktops, which made installed desktops drop the link every few seconds. Reconnects back off, and the phone says why it is offline and offers Reconnect.
- Changes lists files the way a git client does: a state letter (modified, added, untracked, deleted, renamed, conflicted), the folder, a staged mark, line counts, new files shown in full, the branch with commits to push or pull, refreshed while the agent works without flashing.
- Code in the file viewer has line numbers and syntax colors, and code blocks in replies use the same colors.
- A message you send shows at once with the working indicator, instead of vanishing until the agent's history catches up. A new chat fills in as soon as the agent starts writing.
- Chats that switched agents, and chats started from Noyce, show as one row in the desktop sidebar instead of two or three.
- Phone: menus (agent, limits, folder) close with a tap outside or a close button, the message box has no focus ring, Insights shows usage before limits with the period control kept in view, the notification prompt closes as soon as you allow it, and scrollbars follow the theme.
- The website has a new landing page with real screenshots, five new guides, structured data for search and answer engines, security headers, and one app address (old /remote, /app and /settings links redirect to /console).

## 1.3.5 - 2026-11-29

Chats show what the agent did, and the phone stays connected.

- Chats show what the agent was thinking, the tools it ran (grouped under one quiet line you can open) and the screenshots its tools returned, for Claude Code, Codex and Antigravity. Only a short redacted description of each step is kept, never tool output, and screenshots are read from the agent's own history when you open them. History from before this update gains them once, on first start, and chats you deleted stay deleted.
- Long chats open fast: the newest messages load first and earlier ones load as you scroll up.
- Search the sidebar for words inside your chats, not just titles. It runs locally on your desktop and shows the matching line.
- A waiting approval in any chat shows on every screen, with Allow once, Deny and Open, on the desktop and the phone. Nothing is ever approved automatically.
- Phone: asks to turn on notifications the first time it connects, shows why it is offline with a Reconnect button, reconnects at once after the phone was locked (the relay now replaces a dead connection and pings idle ones), keeps observe-only chats observe-only through network wobbles, and paints the status and navigation bars with your chosen theme from the first frame.
- Compare: on the new chat screen, pick another agent under the message box to give two agents the same request, each in its own worktree. A Compare screen shows each one's progress, latest reply and changed files, and Keep this one merges that result and discards the other.
- Settings, Account: Keep this computer awake for your phone (off by default) stops the computer sleeping while Noyce runs, so the phone can always reach it.
- Insights: a larger activity graph, six months by default with a Year option, and plan prices that stay monthly whatever period you pick.
- Chat project names show on the phone; chats running in another app are watch-only on the desktop too; links in replies open in your browser or the file pane and never replace the app; long prompts collapse with Show more; images zoom and pan, and files and images can be saved to the device; chats refresh the moment you return to them; the Changes list works when the whole diff was too big to send.
- The workspace terminal no longer shows a blank gap after you switch away and back.

## 1.3.4 - 2026-11-29

A rebuilt Noyce: one app on the desktop, in the browser, on the website and on Android.

- New chat, your projects and chats in one sidebar, Insights and Automations, with Settings in one window. The old consoles and Remote companion are retired.
- Chats gain an Overview with the agent terminal, a workspace terminal (a plain shell in the chat's folder, in tabs: start another, switch, close one to end it; it works from the phone too), changes, files, artifacts, subagents, queued messages you can edit, and actions to resume, continue in Noyce or merge, open a PR for or discard a worktree.
- Edit text files from a chat and open any file in your IDE (VS Code, Cursor, Antigravity, Windsurf, Zed or Sublime, or your default app). Markdown files render, with a Source toggle.
- While an agent works, the chat shows that it is working and its current step in plain words, read from the agent's terminal for all three agents, with plenty of working verbs, some silly.
- Images in chats: images pasted into Claude Code, Codex or Antigravity show in the chat, read from the agent's own history when you open it and never copied into Noyce. Files you attach in Noyce show as thumbnails and chips.
- Chats running in another app are clearly watch-only, with Continue in Noyce to reply from here. A chat started in Noyce shows once, and newly launched chats appear right away.
- The composer picks the agent and its model, the folder and where it runs (including WSL), sends later, attaches files, mentions files and folders with @ and runs quick actions with /. It keeps one line in narrow chats.
- Limits for every agent show in the agent menu (it opens on hover) and beside your usage in Insights, naming the quota pool when an agent has several. The session limit leads while all limits are healthy.
- Pick the model each agent switches to when a limit runs out (Settings, Fallback order). Suggestions, the Switch button and automatic switching all use it, and you can still change the model in any chat. Moving a chat to Claude Code now finds its model.
- Appearance: light, dark or system, a separate high contrast mode for both, and any accent color, which tints the whole app while text always stays readable.
- Search in the title bar (and Ctrl/Cmd+K) finds chats. The sidebar filters by agent and status, sorts and pages, and keeps archived, scratch and temp folders hidden unless you show them.
- A rail of your messages on the chat's right edge jumps around long chats, and messages show when they were sent (clock time, Yesterday, the weekday, then the date).
- Shaped loading placeholders and subtle motion throughout, panes that fade under their top edge when scrolled, a copy button under replies with an animated check, an eye icon to show or hide passwords and PINs, diff lines highlighted to their end, and a gear icon for Settings.
- Phones get full-screen sheets for chats, Overview, changes, the terminal and Settings, larger touch targets, a sign-in screen when signed out, and Settings that shows only what works on the phone and website.
- The website has a live demo of the real app. The Android app has the Noyce icon and splash screen, and it can be downloaded from the downloads page, which picks it automatically on Android.
- On Windows and Linux the window buttons no longer cover the top bar, and on macOS the top bar leaves room for the window controls.

## 1.2.3 - 2026-11-28

- Remote's relay moved off Cloudflare Workers to Fly.io after the account's Durable Objects free-tier duration limit started cutting off every browser connection (seen as an endless "Connecting / Reconnecting" loop in Workspace and the PWA).
- The Remote relay URL is no longer baked into the desktop build: it can now be republished through the existing update manifest and desktops adopt it automatically, so a future relay change no longer needs a new release.

## 1.2.2 - 2026-11-26

- Windows setup reinstalls into its usual folder even when an earlier uninstall left stale files behind in the desktop subfolder; unrelated files still block the folder.
- Update the website framework to Next.js 15.5.29 for three security fixes.
- The home page no longer scrolls sideways on phones, and the home and downloads search descriptions fit in search results.
- New answers on how to update and how to uninstall Noyce; agent support copy no longer names an old version.
- CI now checks every public page (metadata, links, structured data, layouts) and runs the web screen tests against a production build.

## 1.2.1 - 2026-11-26

- Restore padding, borders and fonts on web console and Remote buttons, selects and sheets: the website's base reset was overriding the console styles.
- One control system across the website, web console, Remote and desktop console: primary, secondary, quiet and destructive actions with consistent sizes, hover, pressed, focus, disabled and busy states, underline tabs, a compact theme control and selects with a visible caret.
- Recolor the Noyce mark to the blue accent everywhere: app and browser icons, macOS and Windows icons, the tray icon and its badges, the installer progress bar and the social preview image. Remove the last red hover states.
- Redesign the Remote desktop panel: Dashboard and Profile are navigation rows with a description and chevron; Try again and Forget this desktop are clear primary and destructive actions.
- Put the desktop picker and its status note at the top of Home and Usage, above the data they scope.
- The website download button names your operating system; Windows-only wording is gone from the home page, downloads, FAQ, docs and llms.txt.
- Add a changelog page and one-command install instructions for Windows, macOS, Linux and npm, with structured data for search and answer engines.
- Retire the old /app launcher page; it now opens the console.
- Stabilise three timing-sensitive tests on Windows and builds that embed the release key.
- Update clap, notify, sha2 and zeroize.

## 1.2.0 - 2026-11-25

- Replace the visual world across the local console, account web console, Remote and the website: graphite and paper grounds, one ink interactive colour (the activity heatmap included), Inter throughout, monospace kept for code and commands.
- Give every control a clear affordance: drawn icons instead of glyphs, a three-dot overflow menu, carets on pickers and menus, switches for binary settings, outlined destructive actions and a segmented System, Light and Dark theme control.
- Use one control scale (36px page actions, 32px dense panes, 44px touch targets) and one alignment rule across views.
- Fix the phone web app: the reconnecting view no longer covers the tab bar, the desktop heading no longer wraps one word per line, the tab bar sits on the bottom edge, device actions read as buttons and the Remote composer is a single frame.
- Accessibility: accessible names now contain their visible labels, the activity grid scrolls by keyboard, notices clear the phone tab bar, and an axe-core WCAG 2.2 AA audit covers every console view in both themes on desktop and phone.
- Update website copy to match the app: the three supported agents, trust labels on every number, and the Apache-2.0 licence.
- Fix Remote staying on "Reconnecting" after the desktop came back: it no longer gives up after 30 seconds, retries quietly every 15 seconds, and starts a fresh attempt when the page becomes visible or the network returns.
- Keep the desktop heartbeat independent of snapshot and usage publication, so database-bound work can no longer make a running desktop look offline; failed directory polls back off instead of retrying every 5 seconds.
- Command palette and Settings section links now move focus to the chosen section reliably, and automatic desktop opening works again after switching accounts.

## 1.1.0 - 2026-11-21

- Rebuild console navigation, session history, conversation layout, tools, composer, and responsive layouts across desktop and web.
- Align Home sessions and provider monitoring, simplify settings, and improve keyboard focus and permission banners.
- Keep large change reviews usable with per-file diffs and explicit truncation.
- Package matching desktop builds for Windows, macOS, and Linux.
- Add standalone Windows ARM64 and static Linux x64 musl CLI payloads, plus verified npm tarballs for all seven platforms.
- Update desktop/CLI download links, platform documentation, release checksums and npm publishing guidance.

## 1.0.7 - 2026-11-17

- Block pasted/scheduled prompts and `/model` switches while a hosted PTY is sitting on an active rate-limit screen, preventing raw bracketed-paste sequences from leaking into Claude's limit option menu.
- Refresh stale opted-in vendor limits before automatic failover and resolve Antigravity model pool names via `model_matches_pool_name` fallback.
- Move Remote Agent terminal out of the chat composer into the right-pane inspector sheet (`Overview -> Agent terminal` / `Limit reached -> Open agent terminal`) on both desktop and mobile.
- Polish desktop and mobile console layouts across all viewports (remove duplicate inspector Close buttons, fix mobile Remote header/composer/terminal-keys wrapping, wrap command snippets cleanly, make marketing tour tabs static).
- Canonicalize macOS file-watcher paths and re-enable path-filtered CI triggers.

## 1.0.6 - 2026-11-17

- Suppress repeated low-limit warnings through stale polls and restarts until recovery or reset.
- Fit the full desktop work pane, conversation column and navigation above the client-area bottom after title-bar layout.
- Align activity month labels to their actual week columns.
- Add independent notification types and Noyce-managed-only conversation scope.
- Keep mobile web Usage within the screen while its activity chart scrolls independently.
- Add encrypted Remote xterm terminal with retained history, live output and direct keyboard input, with clickable login links.
- Surface provider limit rejections in the conversation and stop the pending reply indicator.
- Clarify that an expired limits credential is not proof every Claude session is logged out.
- Hide internally injected handoff context even when an agent wraps it as pasted content.
- Keep Send blocked until attachments are saved; add encrypted Remote chunking up to 15 MiB and explicit upload timeouts.
- Show compact message time/copy footers, with user tools on desktop hover or mobile tap.
- Refocus marketing on workflows and keep the interactive tour within the viewport without tab or disclosure jumps.
- Refresh public guides for file previews, project trust and removing old desktops.

## 2.6.1 - 2026-12-27

- Relicense Noyce under the Apache License 2.0: free and open source with no paid tier, Remote included. Remove the closed-source string obfuscation, the Pro/Remote license gate and the EULA; add CONTRIBUTING (DCO), TRADEMARKS, CODE_OF_CONDUCT.
- Route the Remote relay and Supabase defaults through the single branding constant; swap the personal email contact for GitHub Issues.
- Let the quota-triggered context relay hand off to Antigravity, not just Claude Code and Codex.
- Scope 1.0 to Claude Code, Codex and Antigravity: remove the Gemini CLI adapter and every Gemini CLI launch, resume, limits and model-catalog path, and remove the Teams tier and its feature toggle. Existing rows from removed agents stay stored and show as unsupported. Antigravity keeps using Gemini models.

## 1.0.4 — 2026-11-16

- Stop the console window that flashed on every Claude Code hook and status-line refresh on Windows: a new GUI-subsystem `noyce-hook.exe` launches the engine with `CREATE_NO_WINDOW`, forwards the exit code and fails open. `noyce integrate claude` writes it when present and still removes cleanly.
- Lock the console shell to the viewport at every width. Below 768px the document itself scrolled behind the fixed tab bar, so a shrunk desktop window showed blank content, navigation floating mid-window and a second scrollbar.
- Keep a desktop-app or IDE session (Antigravity 2.0, Claude desktop app, Codex desktop app) read-only when Noyce does not host it: a stale launch row no longer makes it resumable, promptable or queueable, and the console hides the composer, queued messages and `Resume conversation`.
- Bound the left rail to the viewport so `Collapse navigation` is never clipped at short heights or 125/150% display scaling, restore the 1px dividers between the rail, `Conversations` and the work pane, keep `+ New` on one line, and hide the dead `Sign out` control in signed-out rails.
- Replace browser-default disclosure triangles and native dropdown chrome with one chevron and one `select` appearance across the console, in both themes.
- Usage: the activity grid follows the selected reporting period, the grid and its period note read as one card, and period totals replace the day-only tiles. Home still speaks for today. The duplicated limits block is gone from the conversation Overview.
- Onboarding no longer counts a stale quota row as an exact-limits reading, so the API limits source is still offered when readings have gone cold.
- Conversation list: subagent rows sit inline under their parent instead of as tall blocks, with tighter filter pills, rows and footer.
- Web console Workspace matches the desktop app: the same conversation sidebar (`+ New`, search, All/Active/Pinned, pinnable rows, pager), tools and automation in an Overview drawer, and the same rail widths, conversation column and pane dividers. Pairing and reconnect are unchanged.

## 1.0.3 — 2026-11-16

- Reject `Continue here` for non-CLI external sessions (e.g., Antigravity 2.0 IDE) in Rust (`continue_here::plan`) and expose `can_continue_here` so unresumable external sessions stay cleanly read-only with a `New conversation` action instead of silently failing.
- Fix workspace xterm.js terminal rendering (`WorkspaceView` was hiding inner `.xterm` divs via `querySelectorAll('div')`) and re-fit/focus on tab activation.
- Share `ActivityGrid` across Overview and Usage, render the Rust-computed UTC activity heatmap in the web console (`Home` and `Usage` via cloud snapshot `activity_heatmap`), keep empty pre-history grid squares, and enforce 1:1 square cells with aligned month labels.
- Open the Conversations sidebar beside the chat pane by default on desktop web Workspace (`RemoteCompanion`), matching the desktop layout.
- Style sandboxed HTML artifact previews for dark/light mode (`sandboxArtifactHtml`), stack inspector artifacts to one column with a taller preview frame, and truncate subagent sidebar rows cleanly.

## 1.0.2 — 2026-11-16

- Opt-in per-record usage history backup to Supabase (usage records and session metadata with account-scoped RLS): incremental watermark push, idempotent restore on fresh installs, and "Delete my cloud usage history" in Settings and Account. Never syncs chat content, prompts, or session titles.
- Observed sessions now expose their folder in `Files`, `Changes`, and `Terminal` (`resolve_session_workspace`, re-attaching detached xterm screens, and JSON error messages instead of empty black panes).
- Onboarding preserves progress across sign-in and returns to the exact step; tucks WSL distro selection behind an optional disclosure; replaces the obsolete phone QR-pairing step with account-wide Remote guidance.
- Left navigation rail scrolls cleanly instead of clipping on short windows; Conversations sidebar is decluttered (compact `+ New`, quiet subagent tree, no repeated `[Inferred]` pills in sidebar rows, clean scroll/overflow across viewports).
- Settings `Limit sources` reports Claude Code as `Status line` when the Noyce status line hook is installed rather than `Off`.

## 1.0.1 — 2026-11-15

Everything here was reproduced in the running app before it was fixed.

- Launching Codex or Antigravity no longer splits the session into a second sidebar row, and the agent terminal no longer opens empty.
- Both terminals open in the right-hand panel beside the conversation instead of under it.
- Stop now ends a running Codex or Antigravity turn; the console shows that such a session is working.
- Approvals can be widened to a whole session, per tool or for every tool. Grants live only in memory, last at most eight hours, end with the session, and never cover permission changes. Approval cards name the right agent.
- A launched agent waiting on "trust this folder" is shown in the console and phone, with a one-click Trust folder button.
- The conversation list loads on large histories (it could stay empty or show "Could not load conversations") and builds four times faster.
- Messages typed while an agent is working are kept in the transcript; chats are no longer titled `<spawnt_context>`; a launched Claude session is no longer labelled "Unsupported agent".
- Conversations can be deleted. Noyce's own copy is erased; the agent's history files are never touched.
- Scheduled messages are listed after saving and every one is delivered, not only the first.
- Usage "All Time" no longer starts in January 1970: Antigravity turns without a recorded time are dated properly, and existing records are repaired on upgrade.
- Changes and diffs work in a repository with no commits; refused launches explain why; switching by provider name works.
- A lapsed Claude sign-in is retried after 45 seconds instead of 15 minutes.
- Message time and Copy appear on hover or tap, hours and minutes only.
- Phone controls are at least 44 px.
- Noyce is free: the licence system, price tiers and paid-services terms are gone. Scheduled messages and the account snapshot are on by default and switchable in Settings.

## 0.9.4 — 2026-11-12

- Read every Claude Code, Codex and Antigravity surface: Codex archived and compressed (`.jsonl.zst`) sessions, the legacy Antigravity IDE history folder, and Claude subagents as linked child sessions. Fix Codex double-counted turns, forked-session identity and inverted Antigravity subagent links.
- Show limits for all three providers: Codex from its logs; Claude Code from its status line or, opt-in, Anthropic's usage endpoint with Claude Code's own sign-in; Antigravity pooled 5-hour and weekly limits (including Gemini Argon) from its running language server. Percent left, reset countdowns, exhausted and reset-passed states.
- Detect Claude Code bundled with the Claude desktop app; label desktop-app sessions; stop showing stale sessions as Running and make tray, summary and list counts agree.
- Cut a steady-state ingest pass from about 1.3 s to about 75 ms on large Antigravity histories; keep the Noyce icon on the taskbar and notification shortcut; stop the nav rail covering content.
- Remove the Cline/Roo, Cursor and Aider adapters.

## 0.9.3 — 2026-11-07

- Simplify application pages with system typography, consistent spacing, aligned responsive forms and compact checkboxes.
- Replace repeated trust badges and uncertainty warnings with plain labels and accessible source details; preserve estimated, unknown and stale reporting.
- Honor hidden UI regions, simplify empty states and disclose activity breakdowns, secondary histories and setup explanations on demand.

## 0.9.2 — 2026-11-07

- Preserve original second-instance activation arguments so Chromium switches cannot replace notification text or workspace paths.
- Retain Windows toasts after banner timeout and repair the installed app shortcut identity for Notification Center.


## 0.9.1 — 2026-11-06

- Ship the Electron Windows shell and use one app instance for tray, shortcuts and workspace activation. Attribute native notifications to Noyce.
- Fix false completion and model-change states; correct Claude new-turn and Gemini tool-completion states.
- Separate owned conversations from imported view-only history, hide subagents by default, filter legacy tool IDs and paginate after filtering.
- Retire context-fill rotations in favor of native provider compaction. Add usable guardrail setup and clearer reconnection guidance.
- Preserve drafts and confirmed model selection on errors, guard cold startup input and render interactive terminals with xterm.
- Add opt-in authenticated background device notifications with owner isolation and vendor destination validation. Publish metadata and Rust-computed ROI per desktop.
- Publish Windows binaries separately from private source; retain stable website download URLs and checksum verification.


All notable changes to Noyce are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [0.9.0 development refresh] — 2026-11-01

- Confirm account-wide access before native linking; signed-in devices then connect automatically to all linked native apps without phone pairing or per-desktop approval.
- Preserve account consent across updates and inactivity, keep account-side disable effective across restarts, and bound reconnect recovery while preserving drafts without replaying prompts.
- Publish the matching Windows x64 development installer and account UI under the owner's scoped rollout approval. Physical-phone/platform acceptance and independent Remote security review remain open.

## [1.5.3] — 2026-10-28

- Order Overview as activity, compact spend summary, then aligned provider-limit and ongoing-session columns. Group quota windows per provider and remove duplicate chart cost.
- Apply shared presence rules to all agents: two-minute idle grace, retained approvals/open execution, inactive stale observations and explicit-only ended status. Show ongoing sessions and last activity on Sessions.
- Repair session-window focus, restore minimized Windows windows, report actual outcomes and offer workspace copying when unavailable.
- Keep the tray mark full size while insetting the Windows app icon to 0.65x; simplify tray tooltip wording.
- Simplify console navigation and reporting controls, move Docs/Pricing into Settings, and remove correction prose from public copy.
- Preserve protected owner-only Windows credential ACLs without requesting audit privileges.
- Rebuild Windows x64 setup/archive and Linux x64/ARM64 archives. macOS remains deferred.

## [1.5.2] — 2026-10-28

- Restore the Windows running-count badge; use a red Windows mark on a black canvas and readable tray tooltips.
- Lead both console Overviews with ongoing-session identity beside provider limits. Keep history in Sessions.
- Show available cost estimates across summaries, intervals, providers, models, sessions and projects; explicitly label partial pricing coverage.
- Show Today as hourly usage since local midnight, add calendar month, and label the period next to token totals.
- Add project-card navigation and a native project filter before pagination; web session names remain scoped to their signed-in account.
- Reduce repeated trust tags and tidy Account, active-license and export controls.
- Rebuild the desktop Account screen with clear connection/publication states, a numbered pairing flow and duplicate-write protection without page reloads.
- Rebuild Windows x64 and Linux x64/ARM64 artifacts. macOS remains deferred.

## [1.5.1] — 2026-10-28

### Fixed
- Keep the landing Overview tour compact: three summary metrics, seven short chart bars and three agent rows. Detailed sessions remain in the Sessions tab.
- Preserve local-console authorization when switching views or following the brand link, so reloading does not lose access.
- Resolve failed report loading states and show actionable authorization recovery guidance for local reads.
- Initialize native response caches and clear them after failed reads so healthy responses and retries render correctly.
- Rebuild Windows x64 and Linux x64/ARM64 packages and synchronize website/install versions. macOS builds remain deferred.

## [1.5.0] — 2026-10-28

### Changed
- Applied Noyce branding, theme tokens, self-hosted fonts, canonical icons and balanced square controls across marketing, account, settings, both consoles and Windows setup/tray.
- Shared console summary, daily activity grid/chart, provider/model breakdown, quota panels and session details while retaining separate local/cloud authentication and data.
- Kept Settings in the console shell and replaced generic landing tour content with consistent illustrative samples using completed presenters.

### Fixed
- Active context follows compaction rather than cumulative lifetime usage; latest context regressions cover every provider.
- Quota provenance, desktop-generated snapshot freshness, past-reset messaging and cloud publication failures are explicit.
- Rust-produced daily/project/session totals count cached tokens once; local project identity stays local.
- Reload and settings writes report actual success/failure, prevent concurrent requests and preserve polling state/focus.
- Escaped local metadata/action arguments; moved report/project queries off async workers; integrated accessible clipboard/check controls.

### Release artifacts and limits
- Rebuilt Windows x64 setup/archive and Linux x64/ARM64 archives with canonical icons, font/dependency notices and SHA-256 checksums. Updater tests reject corruption and preserve data.
- macOS packaging source includes Intel/Apple Silicon browser-console app bundles, but native builds are blocked by GitHub account billing. No macOS binary, notarization or Unix native tray is claimed.
- Final browser visual parity checks and fresh cloud publication verification remain pending browser access and desktop re-pairing. The user authorized release after available verification, with macOS builds deferred and unavailable visual/live checks disclosed.
## [1.4.1] - 2026-10-27

- Withdraw hosted cloud-session tracking, provider runtime detection, automatic collectors, usage-file imports and the new browser pairing flow.
- Remove cloud-presence fetching, session merging, tray sections and the /pair screen. Preserve older desktop sign-in, manual desktop pairing and desktop summary sync.
- Preserve console loading/error fixes, pricing fixes, private credential handling, daemon locks and verified installers.
- Ignore legacy local cloud-presence rows without deleting local history. Include a repeatable SQL cleanup for retired backend endpoints and tables that preserves desktop sync and Auth.
- Publish replacement Windows x64 and Linux x86_64/ARM64 downloads.

## [1.4.0] - 2026-10-27

- Add explanatory browser pairing for cloud workspaces and desktop devices with an independent, encrypted, single-use account login.
- Fix embedded console JavaScript failing before any session or quota data could load; display authorization and connection errors.
- Show remote cloud sessions in native consoles and a separate connected-cloud section in the Windows tray.
- Keep cloud publishers from overwriting desktop summaries; serialize credential writes and enforce private atomic persistence.
- Enforce daemon file locking on Unix and preserve Windows lock behavior; recover unavailable tray connections visibly.
- Replace raw credential-copy pairing controls and unsafe callback redirects with the new approval flow.
- Update Windows x64 and Linux x86_64/ARM64 packages and checksum manifests. macOS packages still require a native build runner.

## [1.3.0] — 2026-10-27

### Added
- Automatic cloud session collection with existing account pairing and explicit identities for all supported agents.
- Metadata-only measured-usage imports, invocation deduplication and estimated API-equivalent costs.
- Account-isolated cloud session storage and dashboard visibility with honest unknown-usage states.
- Windows x64 and Linux x86_64/ARM64 release archives with third-party notices and SHA-256 manifests.

### Fixed
- Patched ctutils vulnerability RUSTSEC-2026-0385 and repaired cargo-deny configuration (Rust 1.87 minimum).
- Unix installer now verifies, extracts and installs its package instead of reporting success after only downloading it.
- Windows PowerShell updater verifies its archive and native installer version before launching an upgrade.
- Installer packaging validates the embedded engine and notices, preserves account data, and synchronizes release versions.

### Availability
- macOS packages and native macOS execution remain pending a working build runner. GitHub Actions is currently blocked by account billing/spending limits.
- npm publication and .deb/.rpm/AppImage packages are not part of this release; download labels reflect actual availability.

## [Unreleased]

### Added
- Initial Rust Cargo workspace (core, adapters, store, platform, ingest, daemon and the CLI crates).
- Single source of truth specification (`docs/SPEC.md`), and engineering rules (`AGENTS.md`).
- Workspace engineering skills (`.agents/skills/`): `ponytail`, `test-driven-development`, `systematic-debugging`, `verification-before-completion`, `rust-best-practices`, `tauri-v2`, `supabase-postgres-best-practices`, `rust-quality-gate`, `add-agent-adapter`, `cross-platform-review`, `cut-release`.
- Binary and UI anti-reverse-engineering hardening (`Cargo.toml` release profile, `.cargo/config.toml` path remapping).
- GitHub Actions CI pipeline across Linux, Windows, and macOS (`.github/workflows/ci.yml`).

## 1.0.0 release candidate - 2026-11-13

- Support exactly Claude Code, Codex and Antigravity, preserving removed-agent history as unsupported.
- Add the four-place console, provider limits and usage views, isolated session worktrees, Continue here and handoff quality reports.
- Add bounded workspace files, diffs, artifacts, attachments, quick prompts and state-gated interruption in the console and encrypted Remote.
- Add native Claude approvals and opt-in Codex/Antigravity protocol approval bridges, phone app lock, redacted notifications, desktop update staging and doctor diagnostics.
- Improve quota exhaustion handling, Antigravity ingestion/resume, Claude desktop/subagent visibility, idle watcher efficiency and process recovery.
- Synchronize CLI, desktop, installers, web and npm package versions to 1.0.0. Publication and packaged acceptance remain pending. See [full release notes](docs/release-notes/1.0.0.md).
