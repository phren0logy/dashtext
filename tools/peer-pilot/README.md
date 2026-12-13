# Peer delivery experiment

This experiment is retired. Dashtext now relies on Tailscale for device trust and transport encryption. See the [current pilot](../sync-pilot/README.md).

Run `cargo test --locked` here. This standalone Rust workspace tests synthetic batches in memory. It has no application dependency, user data, network or persistent keys.

## Boundary between clients and delivery

Dashtext and Omatags each enroll a collection independently. An enrollment names the app, library UUID, epoch and approved writers. A test fixture pins Ed25519 public keys directly and provisions fresh, random, one-way ChaCha20-Poly1305 keys for each writer and recipient. The fixture uses predictable signing seeds for reproducibility. It simulates prior owner consent and key exchange.

Each batch addresses one opaque 16-byte document. A client can encode a bucket number or a draft UUID. The header binds the version, app, library, document, declared change count, epoch, writer and sequence. The writer signs the header and SHA-256 digest of the ciphertext including its authentication tag. The encrypted payload uses the same header as associated data. The header is visible. Identifiers, sizes and timing can reveal activity.

A receiver checks bounds and membership before signature verification and decryption. It returns ordered opaque payloads. Each application must independently check document ownership, enforce the actual count and decoding limits, apply dependencies and track integrated heads. No Automerge decoder runs here.

The pilot caps declared batches at 128 changes and 1 MiB of plaintext, with a 32-sequence window per writer. An early batch reports the first missing range. Filling the gap releases buffered batches. A matching signed retry is a duplicate. Different signed content at the same sequence raises a conflict. All state is volatile. Receipt in this experiment never authorizes pruning durable history.

## What the tests establish

Five tests cover collection isolation, altered metadata and ciphertext, key mismatch, conflicting receipts, reordering and retries, revocation, key rotation and size limits. Epoch replacement drops old buffered batches. Existing copies on a removed device remain readable.

The model assumes a single sender per fresh key. It increments a sequence for each encryption and retransmits the original batch on retry. Reusing a key after resetting its sequence would repeat nonces. A real design needs crash-safe state, authenticated pairing and recovery, bounded receipt retention, a policy to recover unsent edits across rotation, and independent review. Transport selection and deployment remain outside this experiment.
