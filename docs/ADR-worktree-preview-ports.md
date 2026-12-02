# ADR: Worktree preview ports

Managed worktrees reserve an inclusive range of 20 TCP ports from 20000–29999 in local SQLite. A checkout and its subfolders share a range across agents, terminals and resumes. Successful removal releases the reservation. Archived worktrees keep theirs.

Hosted processes receive `PORT` and `GNOMCODE_PORT_BASE` at the first port, `GNOMCODE_PORT_END` at the last port and `GNOMCODE_PORT_RANGE` as `start-end`. Dev tools must honor `PORT` or explicitly select a port in the range. Reservations coordinate Gnomcode lanes. If a port is busy, stop the service using it or choose another free port in your lane's range.

The daemon associates listening TCP sockets with a lane's live PTY child process trees. Assigned ports held by an unrelated or unidentified process are shown as busy. A server outside its lane's range is shown with a warning. Preview URLs assume HTTP and use the observed bind address, substituting loopback for wildcard binds. Detached processes may lose their association. WSL gets the environment variables. Windows cannot match WSL listener ownership to Windows PTY process IDs, so the workspace shows the range and explains how to inspect listeners inside WSL.

Preview links reuse the desktop browser pane and external browser integration. A paired phone receives metadata over the existing encrypted command channel and can view and copy desktop-local URLs. No proxy, port forwarding or LAN exposure is added.
