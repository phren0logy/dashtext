# Dashtext sync pilot

Run `just test-sync` from the repository root. These tests use synthetic data and require no tailnet. For keyboard conflict review, run `cargo run --locked --example review` here. Press R to restore, T to keep in Trash or C to cancel, then Enter. Both decisions retain the edited text.

## Shared dependency

`../tailnet-sync` is a source snapshot (excluding upstream CI) of the independent [tailnet-sync repository](https://github.com/phren0logy/tailnet-sync) at `c8f242b65af1d0bcd200540995bc095fa85f207c`. Change transport code upstream. Refresh the snapshot from a reviewed commit and run `just test-sync` and the two-machine check before updating the pin. Dashtext and Omatags keep separate namespaces, policy files, journals and merge rules.

## Desktop integration

Native Linux builds use the regular library and store preferences in `sync.json` beside it. The desktop uses protocol `dashtext/2`. Both peers need Tailscale IPv4, the Tailscale CLI, GNU timeout and access to TCP 49374 on their Tailscale interfaces. The application never changes the tailnet policy.

The lower stable node ID initiates. Discovery retries after five seconds, then roughly every 30 seconds. The listener stays open during refreshes. On connection both sides compare UUIDs and SHA-256 hashes. They exchange only changed or missing Automerge documents, including their history. This is a document-level transfer, not a per-keystroke delta. Up to 250,000 drafts can participate. A round carries up to 512 documents or 64 MiB each way in frames of at most 2 MiB. Larger batches continue in later rounds. A document over 32 MiB remains pending. A partial round never advances the last successful sync time.

The network worker reads snapshots and sends proposed edits to the UI writer. Each draft and its checkpoint commit together after checking the previous draft and checkpoint. Both sides acknowledge committed exchanges. Lost receipts are safe to retry. Source attribution, workspace settings and active Scratchpad contents are local.

To run a disposable two-machine desktop check, run the command below from the project root on each machine. Use `left` on one and `right` on the other. Replace the peer ID with the other device’s stable Tailscale ID. The script restricts discovery to that peer and uses a private headless Sway session.

```sh
DASHTEXT_TEST_SYNC_SIDE=left DASHTEXT_TEST_SYNC_PEER=PEER_ID \
  timeout 320 tools/test-wayland target/release-fast/dashtext
```

### Desktop results, December 13, 2026

Strix and the XPS each created a tagged draft in a private Sway session. The packaged desktop apps discovered each other and received both drafts. With the apps stopped, one machine prepended text and the other appended text to the same draft. Both reopened with the complete merged text, two drafts, a fresh receipt and a clean SQLite integrity check. In the regular-library run, one machine also purged the second draft while the other edited it offline. Both retained exactly one tagged recovery copy in the Inbox and retired the old ID. Both sides passed again with the same-owner checks in `c8f242b`. The test limited discovery to those two machines. It did not exercise a large tailnet.

A separate optimized, in-memory test seeded 100,000 synthetic Automerge drafts in 5.28 s. Transferring 42 additions took 43 ms and replay took 29 ms with no documents resent. Each peer sends an 8 KiB summary to identify changed buckets before sending manifests. These timings exclude SQLite, Tailscale and the UI. The three-peer test also used in-memory transport.

A separate Strix check with the listener active and no visible peers recorded zero CPU ticks over seven idle seconds after startup. This short sample excludes discovery and transfer costs. GPUI keyboard tests covered opening review, cancellation and a failed local save. The regular profile passed the standalone Wayland suite and 96 theme and scale checks.

## Standalone two-machine check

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

## Recovery and retention

Before exchanging drafts, peers compare permanent deletions by UUID and fingerprint. The retired IDs stay in SQLite to prevent resurrection. A divergent offline edit gets a new Inbox identity. Replays preserve edits to that copy. Review unresolved Trash conflicts before permanent deletion.

A document with one head and no unresolved review can start a fresh checkpoint at 4,096 changes or 16 MiB. Each checkpoint remembers up to 512 ancestor hashes. If two histories cannot prove common ancestry, Dashtext preserves both versions under separate IDs. Local revision history remains separate.
