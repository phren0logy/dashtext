# Offline draft sync pilot

This standalone test workspace simulates one synthetic draft on two peers. It has no desktop dependency, network access, user library path or command that accepts real data. Run from this directory.

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

## Design

Use one Automerge 0.12 document per shared draft. Both peers start from the same creation change. The body is collaborative text. Native tag names are keys in a map. This test covers additions only. System tags remain in Omatags.

Each edit records its view of the draft's location in a fresh map. This gives even two consecutive Inbox edits distinct causal markers. If a Trash marker and a live edit are concurrent, both peers show **review** and block ordinary edits. The user can explicitly keep the draft in Trash or restore it. Both choices preserve the edited text. No purge runs here.

Each peer opens a temporary SQLite database per operation. An immediate transaction journals changes by hash and updates a body and folder projection. A committed journal entry acknowledges storage, even if an earlier dependency is missing. Replaying the journal on reopen recovers pending changes. The projection reflects only integrated changes. This deliberately simple replay model makes no performance claims.

## Evidence

All four tests passed on December 13, 2026.

| Scenario | Observed result |
| --- | --- |
| Offline Unicode edits, native tags and a later change received first | Reopening preserved the dependency gap. Both peers converged to “☕ Café tomorrow” with three tags and identical history heads. Replay left four distinct changes. |
| Both peers replaced the same text | Both converged. Each original version remained readable using its saved history heads. The merged string alone cannot establish user intent. |
| Trash versus offline editing | Both peers required review. Both resolution choices survived duplicate delivery of the old Trash change. |
| SQLite rejected a projection update | Neither the journal entry nor the projection changed. Retrying the same delivery succeeded. |

The Omatags durable reconnect experiments informed the transaction boundary and replay scenarios. Those experiments covered tag assignments and references. These tests exercise draft text and do not simulate power loss, torn writes or hostile peers.

## Production boundary

A real integration needs explicit enrollment, encryption, authenticated changes, revocation, bounded decoding and durable peer progress. The test actors are fixed synthetic IDs. The harness retains original version heads in memory and uses an unbounded local journal. Checkpointing must preserve unresolved alternatives and unintegrated changes. The live library and its history, search, undo, and backup behavior remain unchanged.
