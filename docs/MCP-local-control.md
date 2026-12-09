# Local Serylane MCP control (unreleased candidate)

This document describes the source candidate based on v0.7.54. It does not
describe a downloadable release or assert native OS takeover acceptance.

## Start a local client

1. Build the independent client executable with
   `cargo build --manifest-path src-tauri/Cargo.toml --bin serylane-mcp`.
2. Start the corresponding Serylane desktop application yourself. The bridge
   cannot launch it, open its storage, change its startup preference, or start
   a core by itself.
3. In Serylane Settings, open the **MCP control** panel and enable the broker.
   This permission is off by default and is not carried across app restarts.
4. Configure a trusted local MCP host to launch the binary by its absolute
   path using stdio. For example, in hosts that use an `mcpServers` object:

   ```json
   {
     "mcpServers": {
       "serylane": {
         "command": "/absolute/path/to/serylane-mcp",
         "args": []
       }
     }
   }
   ```

   On Windows choose the corresponding `serylane-mcp.exe`. No core secret,
   subscription URL, bearer token, administrator argument, or environment
   credential belongs in this configuration.
5. Call `serylane_status`. When the owner is absent, the result is
   `UNAVAILABLE`. With the broker enabled but unpaired it returns
   `AUTH_REQUIRED` with a pairing ID. Refresh the Settings panel and approve
   only the matching local client. Select its tools and profiles. App-wide operations
   require the all-profiles grant. Pairing expires after 30 minutes or revocation/exit.

The bridge uses newline-delimited MCP JSON-RPC 2.0 over stdio. The local broker
uses a same-user Unix socket (private directory, mode 0700, socket mode 0600,
peer UID) or a Windows named pipe (current SID DACL, desktop session, remote
clients rejected). The bridge process has no controller credentials, storage
handle, Mihomo runtime, Helper lease, or raw API.

## Approving a probe or write

Select each permitted probe tool during pairing. Each session can start up to
16 probes with distinct request IDs. Each write requires visible approval.
Subscription refresh shows W1 for an inactive profile and W2 for an active
profile. The owner checks the applicable approval again at commit.

Every probe or write requires a fresh UUID `requestId`. For writes, the first explicit
approval request uses `approvalRef: "request"` with all intended arguments.
It only queues the approval preview and returns `AUTH_REQUIRED`; it cannot
execute a mutation. Review the exact request and its impact in Serylane's visible
MCP Settings panel. Approve once, or reject. A subsequent call with the same
arguments and the sentinel obtains the reference only after approval. Submit
the same arguments with that issued reference. It is bound to the local
connection, argument digest, request ID, expiry (two minutes), and applicable
preconditions, and is consumed before dispatch.

An accepted operation is pending, not applied. Use the returned operation ID
in `serylane_operation_status` and then request the appropriate current state,
selection or rule snapshot. No automatic retry of an ambiguous write occurs
after a disconnect or timeout. A matching request ID returns the existing
receipt; changed arguments with that ID are refused. The owner durably registers
minimal receipts before dispatch and treats in-flight receipts as unknown after
restart. The persisted ledger contains no raw request/result/URL or approval
reference; its bounded capacity is 2,048 receipts. Exhaustion or a corrupt
ledger fails closed.

## Tool inventory and intentional restrictions

`tools/list` advertises 32 allowlisted tools and their schemas. These cover
status and operations, subscriptions and profiles, node lists and selection,
fixed latency and health checks, network mode save and proxy start/stop/switch,
TUN status, routing/proxy mode, domain-route draft/apply, user-rule list/
validation/save/rollback, diagnostics, and aggregate traffic. The owner
performs the actual action through existing services and their transaction
guards. Program proxy, old Codex attachment, enhanced stability, raw API,
arbitrary requests/URLs/paths, helper installation, and arbitrary YAML are not
MCP capabilities.

- TUN must already be supported and authorized. No automatic installation,
  repair, elevation or OS approval dialog is initiated by MCP. The app's normal
  trusted permissions UI remains the place for permission changes.
- A stopped core uses `serylane_network_mode_save` followed by a separately
  approved `serylane_proxy_start`; `serylane_proxy_switch` requires a running
  core and never implicitly starts a stopped one.
- A completed `serylane_proxy_switch` includes `result.restored`. It is
  `true` when the owned system-proxy settings match the expected restoration,
  `false` when the live settings differ (including a preserved newer owner),
  and `null` when no lease needed restoration or readback was unavailable.
  A cold switch carries the release performed by its stop step. The stop tool
  retains its `systemProxyRestored` field.
- A failed rules save or rollback reports each attempted recovery in
  `rollback.filesRestored` and `rollback.coreRestored`. A stopped core has no
  core recovery field. `outcome: "rolled_back"` and `rollback.restored: true`
  require every attempted recovery to succeed. A failed component yields
  `partial` and `false`. The operation-status receipt keeps these booleans.
- On macOS both ownership checks capture each service's PAC enablement and
  automatic proxy discovery. A change at the final check leaves the live
  settings in place and skips the transaction's write and compensating write.
- Import (and URL replacement) requires a one-use subscription reference
  registered in the visible app panel for a paired client. The URL is never
  supplied to the host/model. Restricted subscription downloads use HTTPS
  port 443, public DNS addresses, no redirects, and no environment proxy.
  `follow_core` with a running core is explicitly unavailable because a
  remotely resolving proxy cannot establish the same public-address guarantee;
  no silent change to direct download occurs.
- Deleting an active profile remains a trusted app UI action. Non-active
  deletion uses revision guards. Subscription refresh may trigger previously
  enabled AI maintenance, which is included in the approval warning.
- For profiles using external dynamic providers, the owner masks free-text
  labels when it cannot inventory their credentials. Node tools use owner-issued
  opaque names for dynamic groups and nodes. Pass those names back unchanged. Core output streams
  retain bounded event categories.
- Node/group probes are fixed product health targets and scoped to current
  owner state. The tool cannot accept arbitrary probe URLs or request bodies.
- Unavailable live core/traffic observations return errors or explicit unknown
  fields, not synthetic empty success or zero delay.

## Verification boundary

Run `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`,
`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`,
and `cargo test --manifest-path src-tauri/Cargo.toml --lib --test mcp_stdio --test mcp_owner_native`.
The MCP tests use generated IDs, fake credentials, an isolated loopback fake
core and a fake transport adapter. On macOS the native owner test pairs a scoped client through the native approval commands and reads back a real metadata edit in a disposable profile. They do not prove a signed native Helper,
an elevated Windows owner, actual system proxy/TUN traffic, or an installed
cross-platform MCP host. Those remain distinct real-device acceptance items.
