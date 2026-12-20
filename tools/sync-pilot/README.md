# Dashtext sync pilot

Run `just test-sync` from the repository root. These tests use synthetic data and require no tailnet. For keyboard conflict review, run `cargo run --locked --example review` here. Press R to restore, T to keep in Trash or C to cancel, then Enter. Both decisions retain the edited text.

## Shared dependency

`../tailnet-sync` is a source snapshot (excluding upstream scripts) of the independent [tailnet-sync repository](https://github.com/phren0logy/tailnet-sync) at v0.2.0, revision `0405b494170a0e77dbad9e48c12d6c87a2860530`. The local `.rustfmt.toml` in that snapshot keeps the upstream formatting defaults. Change transport code upstream. Refresh the snapshot from a reviewed commit and run `just test-sync` and the two-machine check before updating the pin. Dashtext and Heddly keep separate namespaces, policy files, journals and merge rules.

Keep `TAILSCALE_BE_CLI=1` scoped to Tailscale child processes when refreshing it. With the App Store version of Tailscale, verify discovery from Finder as well as a terminal. Without CLI mode the app can return a GUI message with exit status zero instead of JSON.

For rollback after a 0.2.0 build records a device name, use a build with tailnet-sync 0.1.7 or newer. Older releases reject the new `names` field in `sync.json`. Keep the existing policy file so the tailnet pin and exclusions survive.

## Who owns sync

- Tailscale authenticates devices and encrypts traffic. The app name separates protocols. It cannot authenticate a program on a trusted device.
- `tailnet-sync` owns discovery, same-owner eligibility, socket binding, peer verification, frame limits and policy storage. Use `discover`, `App`, `Listener`, `Incoming::authenticate` and `Session`. Keep Tailscale commands off the UI thread.
- Dashtext owns scheduling, retries, the draft protocol, SQLite commits, Automerge merges, recovery and status text. A discovered device is eligible. Only an acknowledged exchange counts as a sync. Bump the protocol name when the wire format changes.
- Heddly owns its own sync and tag data. Each app has a separate policy file. Keep `sync.json` limited to the shared `Policy` schema and use `Policy::update` for every write.

## When an exchange counts

Dashtext uses one session per round. The shared library checks identity and policy before each send and after each read, before returning the frame. The UI writer checks the current policy against the session’s tailnet and device IDs before each queued mutation. It never runs a daemon lookup per draft.

After committing locally, exchange `committed` or `partial` frames. Only two complete results advance `last_sync`. Check `allows` again inside the locked policy update. An exclusion, a missing acknowledgement or a 12-second frame timeout can leave saved drafts without a new receipt. Keep those commits and retry with a fresh session. A later round skips matching documents.

## Paired desktop test

On two eligible devices, set `DASHTEXT_TEST_SYNC_PEER` on each to the other device’s stable Tailscale node ID. Run this on both within two minutes.

```sh
cargo test --locked -p dashtext paired_desktop_sync -- --ignored --test-threads=1
```

The test runs the desktop worker and GPUI writer with temporary libraries, a single peer, TCP 49375 and the separate `dashtext-test/2` protocol. Each side starts with 513 drafts and checks all 1,026 drafts, both tags and a fresh receipt across multiple rounds. This needs a real Tailscale connection. It opens no desktop windows.

## Desktop integration

Native Linux and Mac builds use the regular library and store preferences in `sync.json` beside it. The desktop uses protocol `dashtext/2`. Both peers need Tailscale IPv4, the Tailscale CLI and access to TCP 49374 on their Tailscale interfaces. The application never changes the tailnet policy. Each Tailscale command has a four-second deadline and a 16 MiB reply limit. Only the test harness needs GNU `timeout`.

The lower stable node ID initiates. Discovery retries after five seconds, then roughly every 30 seconds. The listener stays open during refreshes. On connection both sides compare UUIDs and SHA-256 hashes. They exchange only changed or missing Automerge documents, including their history. This is a document-level transfer, not a per-keystroke delta. Up to 250,000 drafts can participate. A round carries up to 512 documents or 64 MiB each way in frames of at most 2 MiB. Larger batches continue in later rounds. A document over 32 MiB remains pending. A partial round never advances the last successful sync time.

The network worker reads snapshots and sends proposed edits to the UI writer. Each draft and its checkpoint commit together after checking the previous draft and checkpoint. Both sides acknowledge committed exchanges. Lost receipts are safe to retry. Source attribution, workspace settings and active Scratchpad contents are local.

Use only the Rust test above for paired checks. A temporary library and a filtered peer list still allow the packaged desktop app to exchange data with a live library on that peer. The Wayland harness rejects paired runs. Run `cargo test --locked -p dashtext interrupted_multi_round_relay` for offline edits, restart and deletion recovery without a network connection.

For a three-device check, start the following test on Linux, macOS and Windows within four minutes of each other. Set `DASHTEXT_TEST_SYNC_PEERS` to the other two stable device IDs separated by a comma without spaces. Leave `DASHTEXT_TEST_SYNC_PEER` unset. Each test uses a temporary library, a separate protocol name and TCP port 49376.

```sh
cargo test --locked -p dashtext --all-features three_device_sync -- --ignored --test-threads=1
```

### Desktop results, December 20, 2026

Three Linux machines running the `d5b95e4` test binary passed the three-device check over Tailscale. Each temporary library converged on the merged text, including a Unicode edit, and the same tag. The deleted draft stayed deleted and the concurrent edit survived as one recovery copy. Each device received commit receipts from both peers.

### Desktop results, December 13, 2026

The three-device check passed on Linux, macOS and Windows together. Each device reopened its library and found the merged text, including the Unicode edit, the same tag, a permanent deletion and exactly one recovered copy. Every pair exchanged commit receipts.

With v0.1.4, the MacBook Pro and Strix each received the other device’s test draft and recorded a sync receipt. The Mac listened on its Tailscale interface.

With tailnet-sync v0.1.2, v0.1.3 and v0.1.4, Strix and the XPS exchanged 1,026 synthetic drafts and both test tags over Tailscale. Each device started with 513 drafts. After restarting, independent edits merged and a draft purged while the other device edited it returned as one tagged Inbox copy under a new ID. Both libraries passed SQLite integrity checks. Discovery was restricted to those two machines.

Additional tests use separate SQLite libraries with the production worker. They cover offline edits, a failed commit, restart, repeated delivery, deletion relayed by a third peer and interruption between saving a recovery copy and updating the original. A three-peer test exercises 4,096 changes across a checkpoint and restart. In another three-peer test, one peer restarts after committing 256 drafts from a 512-draft batch. The retry skips those drafts. All three libraries agree on 128 offline edits, 513 additions, a relayed tag and one recovery copy. Replaying the exchange sends no documents. A separate test cuts a transfer at every frame boundary, retries it and checks that replay sends no documents. The wake test advances the wall clock while the monotonic clock stays fixed. These tests simulate delivery and suspend without network sockets or putting the host to sleep.

A separate optimized, in-memory test seeded 100,000 synthetic Automerge drafts in 5.28 s. Transferring 42 additions took 43 ms and replay took 29 ms with no documents resent. Each peer sends an 8 KiB summary to identify changed buckets before sending manifests. These timings exclude SQLite, Tailscale and the UI. The three-peer test also used in-memory transport.

A separate Strix check with the listener active and no visible peers recorded zero CPU ticks over seven idle seconds after startup. This short sample excludes discovery and transfer costs. GPUI keyboard tests covered opening review, cancellation and a failed local save. The regular profile passed the standalone Wayland suite and 96 theme and scale checks.

### XPS capture measurements, December 13, 2026

Use `DASHTEXT_BENCH_SYNC=1 just benchmark-desktop` with Tailscale running and TCP 49374 free. The harness filters out all peers. This includes local discovery and the Python filter, without measuring transfers.

An initial comparison on the XPS showed slower cold focus with discovery enabled (185.6 ms vs 118.3 ms pooled median). We then compared immediate discovery with a 400 ms delay using the same filter in both builds. In run order, cold focus medians were 190.0 ms immediate, 260.0 ms delayed, 134.3 ms delayed and 107.1 ms immediate. Each run included five cold and fifteen resident launches. All 80 first keys arrived. Proportional memory ranged from 131.5 to 132.5 MiB and idle CPU stayed below measurement resolution over five seconds. We kept immediate discovery because the delay showed no reliable advantage. Sway ran headless with Vulkan surface warnings, and other workloads varied.

The separate Strix CLI comparison alternated the candidate with the previous build (`5ac2a81`) at 10,000 and 100,000 synthetic drafts. At 100,000 drafts, median capture was 4.39 ms, Recent 4.30 ms, the counter 8.06 ms and listing all drafts 269.26 ms. No operation crossed both regression thresholds (30% and 5 ms). Concurrent writes, interrupted writes and recovery passed. The CLI measurements exclude desktop sync and other workloads were active.

## Standalone two-machine check

The separate command below uses the local Tailscale daemon and TCP 49372 on the Tailscale IPv4 address. Each side checks the current network map, exact local DNS suffix, sharing flags and socket identity. The local tailnet ID is pinned on first use. No app pairing or extra keys are needed.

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

Use one Automerge 0.12 document per shared draft. Both peers start from the same creation change. The body is collaborative text. Native tag names are keys in a map. This test covers additions only. System tags remain in Heddly.

Each edit records its view of the draft's location in a fresh map. This gives even two consecutive Inbox edits distinct causal markers. If a Trash marker and a live edit are concurrent, both peers show **review** and block ordinary edits. The user can explicitly keep the draft in Trash or restore it. Both choices preserve the edited text. No purge runs here.

Each peer opens a temporary SQLite database per operation. An immediate transaction journals changes by hash and updates a body and folder projection. A committed journal entry acknowledges storage, even if an earlier dependency is missing. Replaying the journal on reopen recovers pending changes. The projection reflects only integrated changes. This deliberately simple replay model makes no performance claims.

## Full-schema round trip

The library test creates a temporary Dashtext database through `dashtext-core::Store`, including an Inbox draft with history, an unrelated archived draft and a workspace. It verifies a backup and restores it into two private directories. The test assigns both copies the same synthetic collection UUID. A missing or mismatched collection blocks projection even when the draft UUID matches. The peers use distinct test writer IDs.

Each peer edits its own copy offline. The pilot reads back the normalized tags, body and flag, exchanges Automerge changes, then writes the journal and merged result in one SQLite transaction using test-only SQL. Projection rejects a mismatched draft or a stale local version. Duplicate delivery of an already applied state skips writes, preserving revision history. Creation time and identity survive while edit timestamps and revision histories remain local.

Heddly bindings remain local. A future opt-in reference between independently enrolled collections should contain the Dashtext collection UUID and draft UUID only. It needs no title, text or path.

## Evidence

All eight reconnect tests passed on December 13, 2026.

| Scenario | Observed result |
| --- | --- |
| Offline Unicode edits, native tags and a later change received first | Reopening preserved the dependency gap. Both peers converged to “☕ Café tomorrow” with three tags and identical history heads. Replay left four distinct changes. |
| Both peers replaced the same text | Both converged. Each original version remained readable using its saved history heads. The merged string alone cannot establish user intent. |
| Trash versus offline editing | Both peers required review. Both resolution choices survived duplicate delivery of the old Trash change. |
| Verified library backup, two offline copies and duplicate retry | Both copies reopened with the same UUID, “☕ Café tomorrow”, three tags and the flag. Each retained its local edit and earlier revisions. The archive draft was unchanged. Source and backup files remained byte-identical. |
| SQLite rejected a projection update | Neither the journal entry nor the projection changed. Retrying the same delivery succeeded. |

The Heddly durable reconnect experiments informed the transaction boundary and replay scenarios. Those experiments covered tag assignments and references. These tests exercise draft text and do not simulate power loss, torn writes or hostile peers.

A writer exiting before commit left no partial journal, history or draft after reopening. Failure on the last tag rolled back local and remote changes. A delayed dependency survived restart, and an external edit blocked stale projection.

## Recovery and retention

Before exchanging drafts, peers compare permanent deletions by UUID and fingerprint. The retired IDs stay in SQLite to prevent resurrection. A divergent offline edit gets a new Inbox identity. Replays preserve edits to that copy. Review unresolved Trash conflicts before permanent deletion.

A document with one head and no unresolved review can start a fresh checkpoint at 4,096 changes or 16 MiB. Each checkpoint remembers up to 512 ancestor hashes. If two histories cannot prove common ancestry, Dashtext preserves both versions under separate IDs. Local revision history remains separate.
