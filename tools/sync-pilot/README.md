# Dashtext sync pilot

Run `just test-sync` from the repository root. These tests use synthetic data and require no tailnet. For keyboard conflict review, run `cargo run --locked --example review` here. Press R to restore, T to keep in Trash or C to cancel, then Enter. Both decisions retain the edited text.

## Shared dependency

`../tailnet-sync` is an exact source snapshot of the independent `tailnet-sync` repository at `c7574af918e0a1d6b22580ab1a395da4b47d06eb`. Change transport code upstream. Refresh the snapshot from a reviewed commit and run `just test-sync` and the two-machine check before updating the pin. Dashtext and Omatags keep separate namespaces, policy files, journals and merge rules.

## Two-machine check

The separate command below uses the local Tailscale daemon, GNU timeout and TCP 49372 on the Tailscale IPv4 address. Each side checks the current network map, exact local DNS suffix, sharing flags and socket identity. The local tailnet ID is pinned on first use. No app pairing or extra keys are needed.

In this directory on each machine, run

```sh
cargo build --locked
export DASHTEXT_PILOT_DIR="$(mktemp -d)"
pilot=target/debug/dashtext-sync-pilot
"$pilot" status
```

Run `"$pilot" listen` on one machine and `"$pilot" sync NAME` on the other. Use the listener's short name from status. The listener exits after one connection. Repeat with the same directories and roles to test duplicate delivery. Use `interrupt NAME` in place of sync to disconnect before the first change. The listener should report an incomplete frame. Restart it before retrying.

Sync defaults on. Use `off`, `on`, `exclude ID` or `allow ID` with the stable ID from status. These settings affect only this pilot directory. A direct exclusion cannot recall copies or prevent transfer through another device. Each session checks policy before sending and before and after receiving frames. An idle listener waits for a connection until stopped. No background service runs.

On December 13, 2026, Strix detected the XPS disconnect. Both machines then merged independent edits and agreed on three changes and identical heads across two runs. Off and exclusion blocked outbound sync on the XPS. This test sends only a fixed synthetic change, verifies it before decoding and persists the merged Automerge document in SQLite. It does not transfer a real library.

The standalone lockfile includes the local `dashtext-core` version. When bumping the release, run `cargo test --offline` here once to refresh it, then repeat the locked checks.

## Design

Use one Automerge 0.12 document per shared draft. Both peers start from the same creation change. The body is collaborative text. Native tag names are keys in a map. This test covers additions only. System tags remain in Omatags.

Each edit records its view of the draft's location in a fresh map. This gives even two consecutive Inbox edits distinct causal markers. If a Trash marker and a live edit are concurrent, both peers show **review** and block ordinary edits. The user can explicitly keep the draft in Trash or restore it. Both choices preserve the edited text. No purge runs here.

Each peer opens a temporary SQLite database per operation. An immediate transaction journals changes by hash and updates a body and folder projection. A committed journal entry acknowledges storage, even if an earlier dependency is missing. Replaying the journal on reopen recovers pending changes. The projection reflects only integrated changes. This deliberately simple replay model makes no performance claims.

## Full-schema round trip

The library test creates a temporary Dashtext database through `dashtext-core::Store`, including an Inbox draft with history, an unrelated archived draft and a workspace. It verifies a backup and restores it into two private directories. The test assigns both copies the same synthetic collection UUID. A missing or mismatched collection blocks projection even when the draft UUID matches. The peers use distinct test writer IDs.

Each peer edits its own copy offline. The pilot reads back the normalized tags, body and flag, exchanges Automerge changes, then writes the journal and merged result in one SQLite transaction using test-only SQL. Projection rejects a mismatched draft or a stale local version. Duplicate delivery of an already applied state skips writes, preserving revision history. Creation time and identity survive while edit timestamps and revision histories remain local.

Omatags bindings remain local. A future opt-in reference between independently enrolled collections should contain the Dashtext collection UUID and draft UUID only. It needs no title, text or path.

## Evidence

All eight reconnect tests passed on December 13, 2026.

| Scenario | Observed result |
| --- | --- |
| Offline Unicode edits, native tags and a later change received first | Reopening preserved the dependency gap. Both peers converged to “☕ Café tomorrow” with three tags and identical history heads. Replay left four distinct changes. |
| Both peers replaced the same text | Both converged. Each original version remained readable using its saved history heads. The merged string alone cannot establish user intent. |
| Trash versus offline editing | Both peers required review. Both resolution choices survived duplicate delivery of the old Trash change. |
| Verified library backup, two offline copies and duplicate retry | Both copies reopened with the same UUID, “☕ Café tomorrow”, three tags and the flag. Each retained its local edit and earlier revisions. The archive draft was unchanged. Source and backup files remained byte-identical. |
| SQLite rejected a projection update | Neither the journal entry nor the projection changed. Retrying the same delivery succeeded. |

The Omatags durable reconnect experiments informed the transaction boundary and replay scenarios. Those experiments covered tag assignments and references. These tests exercise draft text and do not simulate power loss, torn writes or hostile peers.

A writer exiting before commit left no partial journal, history or draft after reopening. Failure on the last tag rolled back local and remote changes. A delayed dependency survived restart, and an external edit blocked stale projection.

## Production boundary

The desktop app has no sync listener. The shared transport, full-schema transaction and terminal review are separate experiments. Production still needs automatic scheduling, library reconciliation on first contact, bounded history, peer progress, integration with the core writer and desktop conflict review. Test actors and document IDs are synthetic. The existing library schema is unchanged.
