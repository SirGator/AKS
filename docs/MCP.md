# Local MCP stdio prototype

The `aks-mcp` binary calls the local Abstract Artifact API at `/v1/artifacts`. All tools operate on released projections, including with a token that has native data access elsewhere. Implements JSON-RPC initialize, ping, tools/list and tools/call, using MCP protocol version 2024-11-05. Client negotiation must be tested against your chosen MCP client.

Start `aks-server` first with a dedicated reader or cloud token. Build and configure the bridge:

```bash
cargo build -p aks-mcp
export AKS_MCP_TOKEN="$AKS_READER_TOKEN"
./target/debug/aks-mcp
```

Configure the MCP host to start the executable with environment variable `AKS_MCP_TOKEN` and optionally `AKS_MCP_PORT` (defaults to 8080). Stdout is reserved for JSON-RPC. A reader token grants read-only access. A cloud token also allows bounded moves of released projections.

Use the release IDs and revisions returned by `aks_search` and `aks_read` for tool arguments. A new approval replaces the previous release ID. The server applies the [configured token policy](SECURITY.md#konfigurierbare-berechtigungen) to each tool request.

Manual protocol smoke test (requires live server for tool calls):

```bash
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}' '{"jsonrpc":"2.0","method":"notifications/initialized"}' '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' | ./target/debug/aks-mcp
```
