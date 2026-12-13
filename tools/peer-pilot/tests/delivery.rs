//! Synthetic, one-way streams. No network, persistent keys or application data.
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::ops::Range;

use ring::aead::Aad;
use ring::aead::CHACHA20_POLY1305;
use ring::aead::LessSafeKey;
use ring::aead::Nonce;
use ring::aead::UnboundKey;
use ring::digest::SHA256;
use ring::digest::digest;
use ring::rand::SecureRandom;
use ring::rand::SystemRandom;
use ring::signature::ED25519;
use ring::signature::Ed25519KeyPair;
use ring::signature::KeyPair;
use ring::signature::Signature;
use ring::signature::UnparsedPublicKey;

const MAX_BATCH: usize = 1024 * 1024;
const MAX_CHANGES: u16 = 128;
const WINDOW: u64 = 32;
type Author = [u8; 32];

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum App {
    Dashtext = 1,
    Omatags = 2,
}

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
struct Collection(App, [u8; 16]);

const DRAFTS: Collection = Collection(App::Dashtext, [1; 16]);
const TAGS: Collection = Collection(App::Omatags, [1; 16]);
const SECOND_LIBRARY: Collection = Collection(App::Dashtext, [2; 16]);

#[derive(Clone, Copy)]
struct Header {
    collection: Collection,
    document: [u8; 16],
    changes: u16,
    epoch: u32,
    author: Author,
    sequence: u64,
}

impl Header {
    fn bytes(self) -> Vec<u8> {
        let Collection(app, library) = self.collection;
        let mut bytes = b"peer-pilot-v1".to_vec();
        bytes.push(app as u8);
        bytes.extend(library);
        bytes.extend(self.document);
        bytes.extend(self.changes.to_be_bytes());
        bytes.extend(self.epoch.to_be_bytes());
        bytes.extend(self.author);
        bytes.extend(self.sequence.to_be_bytes());
        bytes
    }

    // Each stream starts with a fresh one-way key. Only the single sender
    // increments this counter. Retries resend the original sealed batch.
    fn nonce(self) -> Nonce {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&self.sequence.to_be_bytes());
        Nonce::assume_unique_for_key(nonce)
    }
}

#[derive(Clone)]
struct Batch {
    header: Header,
    ciphertext: Vec<u8>,
    signature: Signature,
}

struct Sender {
    header: Header,
    signer: Ed25519KeyPair,
    key: LessSafeKey,
}

#[derive(Debug, PartialEq)]
enum Error {
    Size,
    NoConsent,
    Epoch,
    UnknownPeer,
    Signature,
    Decryption,
    Window,
    Conflict,
}

impl Sender {
    fn seal(&mut self, body: &[u8]) -> Result<Batch, Error> {
        self.batch([0; 16], 1, body)
    }

    fn batch(&mut self, document: [u8; 16], changes: u16, body: &[u8]) -> Result<Batch, Error> {
        if body.is_empty() || body.len() > MAX_BATCH || !(1..=MAX_CHANGES).contains(&changes) {
            return Err(Error::Size);
        }
        self.header.sequence = self.header.sequence.checked_add(1).unwrap();
        let header = Header {
            document,
            changes,
            ..self.header
        };
        let mut signed = header.bytes();
        let mut ciphertext = body.to_vec();
        self.key
            .seal_in_place_append_tag(header.nonce(), Aad::from(&signed), &mut ciphertext)
            .unwrap();
        signed.extend(digest(&SHA256, &ciphertext).as_ref());
        Ok(Batch {
            header,
            ciphertext,
            signature: self.signer.sign(&signed),
        })
    }
}

#[derive(Debug, PartialEq)]
struct Payload {
    document: [u8; 16],
    changes: u16,
    body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
enum Delivery {
    Duplicate,
    Waiting(Range<u64>),
    Ready(Vec<Payload>),
}

struct Stream {
    key: LessSafeKey,
    contiguous: u64,
    receipts: BTreeMap<u64, Signature>,
    pending: BTreeMap<u64, Payload>,
}

impl Stream {
    fn receive(&mut self, batch: &Batch) -> Result<Delivery, Error> {
        let h = batch.header;
        let n = h.sequence;
        if n == 0 || n > self.contiguous.saturating_add(WINDOW) {
            return Err(Error::Window);
        }
        let mut signed = h.bytes();
        let header_len = signed.len();
        signed.extend(digest(&SHA256, &batch.ciphertext).as_ref());
        UnparsedPublicKey::new(&ED25519, h.author)
            .verify(&signed, batch.signature.as_ref())
            .map_err(|_| Error::Signature)?;
        if let Some(receipt) = self.receipts.get(&n) {
            return if receipt.as_ref() == batch.signature.as_ref() {
                Ok(Delivery::Duplicate)
            } else {
                Err(Error::Conflict)
            };
        }
        let mut bytes = batch.ciphertext.clone();
        let body = self
            .key
            .open_in_place(h.nonce(), Aad::from(&signed[..header_len]), &mut bytes)
            .map_err(|_| Error::Decryption)?;

        self.receipts.insert(n, batch.signature);
        self.pending.insert(
            n,
            Payload {
                document: h.document,
                changes: h.changes,
                body: body.to_vec(),
            },
        );
        let mut ready = Vec::new();
        while let Some((&first, _)) = self.pending.first_key_value() {
            if first != self.contiguous + 1 {
                if ready.is_empty() {
                    return Ok(Delivery::Waiting(self.contiguous + 1..first));
                }
                break;
            }
            self.contiguous = first;
            ready.push(self.pending.remove(&first).unwrap());
        }
        Ok(Delivery::Ready(ready))
    }
}

#[derive(Default)]
struct Receiver(HashMap<Collection, (u32, HashMap<Author, Stream>)>);

impl Receiver {
    // The test owner approves the exact set of pins out of band. Replacing
    // this set revokes omitted authors and rotates every remaining key.
    fn enroll(
        &mut self,
        collection: Collection,
        epoch: u32,
        pins: &[u8],
    ) -> Result<Vec<Sender>, Error> {
        if self
            .0
            .get(&collection)
            .is_some_and(|(old, _)| epoch <= *old)
        {
            return Err(Error::Epoch);
        }
        let mut senders = Vec::new();
        let mut streams = HashMap::new();
        for pin in pins {
            let signer = Ed25519KeyPair::from_seed_unchecked(&[*pin; 32]).unwrap();
            let author = signer.public_key().as_ref().try_into().unwrap();
            let mut secret = [0; 32];
            SystemRandom::new().fill(&mut secret).unwrap();
            let key = || LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &secret).unwrap());
            let stream = Stream {
                key: key(),
                contiguous: 0,
                receipts: BTreeMap::new(),
                pending: BTreeMap::new(),
            };
            assert!(streams.insert(author, stream).is_none());
            senders.push(Sender {
                signer,
                key: key(),
                header: Header {
                    collection,
                    epoch,
                    author,
                    sequence: 0,
                    document: [0; 16],
                    changes: 0,
                },
            });
        }
        self.0.insert(collection, (epoch, streams));
        Ok(senders)
    }

    fn receive(&mut self, batch: &Batch) -> Result<Delivery, Error> {
        let size = batch
            .ciphertext
            .len()
            .checked_sub(CHACHA20_POLY1305.tag_len())
            .ok_or(Error::Size)?;
        if !(1..=MAX_BATCH).contains(&size) || !(1..=MAX_CHANGES).contains(&batch.header.changes) {
            return Err(Error::Size);
        }
        let header = batch.header;
        let (epoch, streams) = self.0.get_mut(&header.collection).ok_or(Error::NoConsent)?;
        if header.epoch != *epoch {
            return Err(Error::Epoch);
        }
        streams
            .get_mut(&header.author)
            .ok_or(Error::UnknownPeer)?
            .receive(batch)
    }
}

fn payload(text: &str) -> Payload {
    Payload {
        document: [0; 16],
        changes: 1,
        body: text.into(),
    }
}

#[test]
fn consent_and_keys_are_specific_to_app_and_library() {
    let mut phone = Receiver::default();
    let mut laptop = phone.enroll(DRAFTS, 1, &[1]).unwrap().pop().unwrap();
    let draft = laptop.seal(b"words").unwrap();
    for collection in [TAGS, SECOND_LIBRARY] {
        let mut redirected = draft.clone();
        redirected.header.collection = collection;
        assert_eq!(phone.receive(&redirected), Err(Error::NoConsent));
        let mut other = phone.enroll(collection, 1, &[1]).unwrap().pop().unwrap();
        assert_eq!(phone.receive(&redirected), Err(Error::Signature));
        let authorized = other.batch([16; 16], 2, b"names").unwrap();
        assert_eq!(
            phone.receive(&authorized),
            Ok(Delivery::Ready(vec![Payload {
                document: [16; 16],
                changes: 2,
                body: b"names".to_vec()
            }]))
        );
    }
    assert_eq!(
        phone.receive(&draft),
        Ok(Delivery::Ready(vec![payload("words")]))
    );
}

#[test]
fn rejected_batches_never_advance_receipts() {
    let mut peer = Receiver::default();
    let mut sender = peer.enroll(DRAFTS, 1, &[1]).unwrap().pop().unwrap();
    let original = sender.seal(b"draft").unwrap();
    let mut corrupted = original.clone();
    corrupted.ciphertext[0] ^= 1;
    let mut wrong_sequence = original.clone();
    wrong_sequence.header.sequence = 2;
    let mut wrong_document = original.clone();
    wrong_document.header.document[0] ^= 1;
    let mut wrong_count = original.clone();
    wrong_count.header.changes = 2;
    for batch in [corrupted, wrong_sequence, wrong_document, wrong_count] {
        assert_eq!(peer.receive(&batch), Err(Error::Signature));
    }
    let mut independent = Receiver::default();
    let mut wrong_key = independent.enroll(DRAFTS, 1, &[1]).unwrap().pop().unwrap();
    let fork = wrong_key.seal(b"other").unwrap();
    assert_eq!(peer.receive(&fork), Err(Error::Decryption));
    assert_eq!(
        peer.receive(&original),
        Ok(Delivery::Ready(vec![payload("draft")]))
    );
    assert_eq!(peer.receive(&fork), Err(Error::Conflict));
    assert_eq!(peer.receive(&original), Ok(Delivery::Duplicate));
}

#[test]
fn missing_sequence_can_arrive_late_without_reapplying_duplicates() {
    let mut peer = Receiver::default();
    let mut sender = peer.enroll(DRAFTS, 1, &[1]).unwrap().pop().unwrap();
    let first = sender.seal(b"one").unwrap();
    let second = sender.seal(b"two").unwrap();
    let third = sender.seal(b"three").unwrap();
    assert_eq!(peer.receive(&third), Ok(Delivery::Waiting(1..3)));
    assert_eq!(peer.receive(&third), Ok(Delivery::Duplicate));
    assert_eq!(
        peer.receive(&first),
        Ok(Delivery::Ready(vec![payload("one")]))
    );
    assert_eq!(
        peer.receive(&second),
        Ok(Delivery::Ready(vec![payload("two"), payload("three")]))
    );
    for batch in [second, first, third] {
        assert_eq!(peer.receive(&batch), Ok(Delivery::Duplicate));
    }
}

#[test]
fn rotation_rejects_revoked_authors_and_discards_old_gaps() {
    let mut peer = Receiver::default();
    let mut writers = peer.enroll(DRAFTS, 1, &[1, 2]).unwrap();
    let mut revoked = writers.pop().unwrap();
    let mut retained = writers.pop().unwrap();
    let first = retained.seal(b"old").unwrap();
    let pending = retained.seal(b"late").unwrap();
    assert_eq!(peer.receive(&pending), Ok(Delivery::Waiting(1..2)));
    let mut renewed = peer.enroll(DRAFTS, 2, &[1]).unwrap().pop().unwrap();
    assert!(matches!(peer.enroll(DRAFTS, 1, &[1, 2]), Err(Error::Epoch)));
    assert_eq!(peer.receive(&first), Err(Error::Epoch));
    revoked.header.epoch = 2;
    assert_eq!(
        peer.receive(&revoked.seal(b"forged").unwrap()),
        Err(Error::UnknownPeer)
    );
    retained.header.epoch = 2;
    assert_eq!(
        peer.receive(&retained.seal(b"wrong key").unwrap()),
        Err(Error::Decryption)
    );
    assert_eq!(
        peer.receive(&renewed.seal(b"current").unwrap()),
        Ok(Delivery::Ready(vec![payload("current")]))
    );
}

#[test]
fn cap_batch_size_and_reordering_window() {
    let mut peer = Receiver::default();
    let mut sender = peer.enroll(TAGS, 1, &[1]).unwrap().pop().unwrap();
    assert!(matches!(sender.batch([0; 16], 129, b"x"), Err(Error::Size)));
    assert!(matches!(
        sender.seal(&vec![0; MAX_BATCH + 1]),
        Err(Error::Size)
    ));
    let mut batch = sender
        .batch([0; 16], MAX_CHANGES, &vec![1; MAX_BATCH])
        .unwrap();
    assert!(matches!(peer.receive(&batch), Ok(Delivery::Ready(_))));
    batch.ciphertext.push(0);
    assert_eq!(peer.receive(&batch), Err(Error::Size));
    batch.ciphertext.clear();
    assert_eq!(peer.receive(&batch), Err(Error::Size));
    sender.header.sequence = WINDOW + 1;
    assert_eq!(
        peer.receive(&sender.seal(b"gap").unwrap()),
        Err(Error::Window)
    );
}
