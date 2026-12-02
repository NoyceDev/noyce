# Gnomcode MCP Server (`gnomcode mcp-server`)

Run Gnomcode as a narrowly scoped stdio MCP server (`protocolVersion: "2025-11-25"`):

```sh
gnomcode mcp-server
```

## Tools

- `gnomcode_session_status`: Reads session state and cost trust level (`cost_usd` is `null` when `unknown`, never `0.0`; no chat content).
- `gnomcode_proof_add`: Attaches proof (screenshot, test output, log, trace) to a session from a file path or inline text. Stored under `~/.gnomcode/proof`, never in the repo.
- `gnomcode_proof_list`: Lists a session's proof attachments and review counts.
- `gnomcode_quota_status`: Reads provider quota windows with explicit trust labels (`exact | api | estimated | unknown`).
- `gnomcode_propose_handoff`: Creates a pending user-approved handoff proposal deduplicated by `idempotency_key`. Agent requests cannot grant permission.
