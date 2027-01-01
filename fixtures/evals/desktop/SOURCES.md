# Desktop benchmark cases: sources

## Where the cases come from

- `waa40/`: modelled on the task list of WindowsAgentArena (https://github.com/microsoft/WindowsAgentArena, MIT), folder `src/win-arena-container/client/evaluation_examples_windows/examples`.
- `osworld/`: modelled on the OS tasks of OSWorld (https://github.com/xlang-ai/OSWorld, Apache-2.0), folder `evaluation_examples/examples/os`.
- `macos/`: written for Noyce. No upstream suite is used.

A case with an `upstream_id` is an adaptation of the upstream task with that id, read from the upstream repository on 2027-01-01. It is not the upstream task verbatim: paths were moved into `{work}`, setup and checks are Noyce's own, and some wording changed. Results are therefore not comparable with published WindowsAgentArena or OSWorld scores. A case with an empty `upstream_id` is written for Noyce in the style of that suite.

| Case | Upstream id |
| --- | --- |
| waa-notepad-01 | none, written for Noyce |
| waa-notepad-02 | 366de66e-cbae-4d72-b042-26390db2b145-WOS |
| waa-notepad-03 | none, written for Noyce |
| waa-notepad-04 | a7d4b6c5-569b-452e-9e1d-ffdb3d431d15-WOS |
| waa-notepad-05 | none, written for Noyce |
| waa-notepad-06 | none, written for Noyce |
| waa-notepad-07 | none, written for Noyce |
| waa-notepad-08 | none, written for Noyce |
| waa-notepad-09 | none, written for Noyce |
| waa-notepad-10 | none, written for Noyce |
| waa-notepad-11 | none, written for Noyce |
| waa-notepad-12 | none, written for Noyce |
| waa-notepad-13 | none, written for Noyce |
| waa-notepad-14 | none, written for Noyce |
| waa-notepad-15 | none, written for Noyce |
| waa-explorer-01 | 0c9dda13-428c-492b-900b-f48562111f93-WOS |
| waa-explorer-02 | none, written for Noyce |
| waa-explorer-03 | 1876fe7f-6fdc-5dd6-c9e0-237d4c8411f0-WOS |
| waa-explorer-04 | b8ab0ae1-d2b4-4e6f-b609-df7d76b456d7-WOS |
| waa-explorer-05 | 016c9a9d-f2b9-4428-8fdb-f74f4439ece6-WOS |
| waa-explorer-06 | b12b2d3a-7da1-4aeb-97cc-6026d3975210-WOS |
| waa-explorer-07 | ac46b5cb-616a-46e0-b287-9628fd0dab06-WOS |
| waa-explorer-08 | 5548314e-d807-4e9e-97e9-b3a4f9fd634f-WOS |
| waa-explorer-09 | 7AB09EF1-331B-4A21-90C9-996ADE3B6E1A-WOS |
| waa-explorer-10 | none, written for Noyce |
| waa-explorer-11 | none, written for Noyce |
| waa-explorer-12 | none, written for Noyce |
| waa-explorer-13 | none, written for Noyce |
| waa-settings-01 | none, written for Noyce |
| waa-settings-02 | none, written for Noyce |
| waa-settings-03 | none, written for Noyce |
| waa-settings-04 | 5316686e-5688-4115-be24-052037df599f-WOS |
| waa-calculator-01 | none, written for Noyce |
| waa-calculator-02 | 28b91a24-5d97-4c2a-891c-dccbd3820c62-WOS-2 |
| waa-calculator-03 | 28b91a24-5d97-4c2a-891c-dccbd3820c62-WOS-3 |
| waa-calculator-04 | none, written for Noyce |
| waa-calculator-05 | none, written for Noyce |
| waa-paint-01 | 3544ac9a-6aee-4a0b-a203-bc7b59b272b6-WOS |
| waa-paint-02 | 44dbac63-32bf-4cd2-81b4-ad6803ec812d-WOS |
| waa-clock-01 | none, written for Noyce |
| osw-files-01 | 23393935-50c7-4a86-aeea-2b78fd089c5c |
| osw-files-02 | e0df059f-28a6-4169-924f-b9623e7184cc |
| osw-files-03 | 6f56bf42-85b8-4fbb-8e06-6c44960184ba |
| osw-files-04 | 5c1075ca-bb34-46a3-a7a0-029bd7463e79 |
| osw-files-05 | 4783cc41-c03c-4e1b-89b4-50658f642bd5 |
| osw-editor-01 | none, written for Noyce |
| mac-textedit-01 | none, written for Noyce |
| mac-finder-01 | none, written for Noyce |
| mac-finder-02 | none, written for Noyce |
| mac-calculator-01 | none, written for Noyce |

## Rules for the runner

- `{work}` is a fresh folder per run. `write_file` creates missing parent folders. `delete_file` removes only the file, so a write followed by a delete leaves an empty folder.
- Registry values are REG_DWORD, written as decimal text. The runner restores the old value (or removes a value that was absent) afterwards.
- `file_equals` ignores a byte order mark, carriage returns before line feeds and trailing line breaks.
- `file_exists` applies to files and folders.
- Windows 11 Notepad keeps tabs from earlier sessions. Cases touch only their own files under `{work}`; the runner must close only what it opened.
- Calculator and Clock checks verify the answer the agent wrote down, not what the app showed. Paint and zip checks verify only that the file exists, not its content.

## Human steps

One step is one click, one key or key chord, or one typed string, starting with the window already open. Cases not listed have no number (`null`).

| Case | Steps | Count |
| --- | --- | --- |
| waa-notepad-03 | 3 | Ctrl+Shift+S, type the path, Enter |
| waa-notepad-05 | 4 | Ctrl+End, Enter, type the line, Ctrl+S |
| waa-notepad-06 | 6 | Ctrl+H, type the old word, click the replace box, type the new word, click Replace all, Ctrl+S |
| waa-notepad-07 | 4 | Ctrl+Home, type the line, Enter, Ctrl+S |
| waa-notepad-09 | 2 | type the text, Ctrl+S |
| waa-notepad-13 | 3 | Ctrl+A, type the capitals, Ctrl+S |
| waa-explorer-02 | 4 | click the file, F2, type the name, Enter |
| waa-explorer-10 | 3 | Ctrl+Shift+N, type the name, Enter |
| waa-explorer-11 | 2 | click the file, Delete |
| waa-explorer-12 | 4 | click the file, Ctrl+X, double-click the folder, Ctrl+V |
| waa-calculator-01 | 5 | type the sum, Enter, click Notepad, type the result, Ctrl+S |
