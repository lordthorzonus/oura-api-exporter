//! OAuth tokens on disk, one encrypted file per person.
//!
//! A file is a version byte, a random 96-bit nonce, and the token's JSON sealed with
//! AES-256-GCM. The person's id is authenticated with it, so one person's file does not
//! open as another's. Without the key, a copy of `state_dir` holds no usable tokens.

use std::fmt;
use std::path::PathBuf;

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::{PersonId, TokenEncryptionKey};
use crate::state_file::{StateDir, StateFileError};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredToken {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: DateTime<Utc>,
}

impl fmt::Debug for StoredToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredToken")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Error)]
pub enum TokenStoreError {
    #[error(transparent)]
    File(#[from] StateFileError),

    #[error(
        "cannot decrypt the token file of {0}: the token_encryption_key changed or the file is damaged; connect the account again"
    )]
    Decrypt(PersonId),

    #[error("cannot encrypt the token of {0}")]
    Encrypt(PersonId),
}

/// The first byte of every token file, so a later format can be told apart.
const FORMAT_VERSION: u8 = 1;

/// One encrypted token file per person.
pub struct TokenStore {
    dir: StateDir,
    key: RandomizedNonceKey,
}

impl fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenStore")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl TokenStore {
    #[expect(
        clippy::expect_used,
        reason = "AES-256-GCM takes any 32-byte key, and TokenEncryptionKey is always 32 bytes"
    )]
    pub fn new(dir: PathBuf, key: &TokenEncryptionKey) -> TokenStore {
        TokenStore {
            dir: StateDir::new(dir),
            key: RandomizedNonceKey::new(&AES_256_GCM, key.bytes())
                .expect("a 32-byte key is valid for AES-256-GCM"),
        }
    }

    fn name(person: &PersonId) -> String {
        format!("{person}.token")
    }

    fn aad(person: &PersonId) -> Aad<Vec<u8>> {
        Aad::from(format!("oura-exporter token {person}").into_bytes())
    }

    pub async fn load(&self, person: &PersonId) -> Result<Option<StoredToken>, TokenStoreError> {
        let Some(bytes) = self.dir.load_bytes(&TokenStore::name(person)).await? else {
            return Ok(None);
        };
        self.open(person, bytes).map(Some)
    }

    /// Losing the file means the person has to log in again, because Oura refresh tokens
    /// work only once; [`StateDir::save_bytes`] makes sure a crash never does that.
    pub async fn save(
        &self,
        person: &PersonId,
        token: &StoredToken,
    ) -> Result<(), TokenStoreError> {
        let sealed = self.seal(person, token)?;
        self.dir
            .save_bytes(&TokenStore::name(person), &sealed)
            .await?;
        Ok(())
    }

    fn seal(&self, person: &PersonId, token: &StoredToken) -> Result<Vec<u8>, TokenStoreError> {
        let encrypt = || TokenStoreError::Encrypt(person.clone());
        let mut ciphertext = serde_json::to_vec(token).map_err(|_| encrypt())?;
        let nonce = self
            .key
            .seal_in_place_append_tag(TokenStore::aad(person), &mut ciphertext)
            .map_err(|_| encrypt())?;

        let mut file = Vec::with_capacity(1 + NONCE_LEN + ciphertext.len());
        file.push(FORMAT_VERSION);
        file.extend_from_slice(nonce.as_ref());
        file.extend_from_slice(&ciphertext);
        Ok(file)
    }

    fn open(&self, person: &PersonId, mut file: Vec<u8>) -> Result<StoredToken, TokenStoreError> {
        let decrypt = || TokenStoreError::Decrypt(person.clone());
        let (version, rest) = file.split_first_mut().ok_or_else(decrypt)?;
        if *version != FORMAT_VERSION {
            return Err(decrypt());
        }
        let (nonce, ciphertext) = rest.split_at_mut_checked(NONCE_LEN).ok_or_else(decrypt)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| decrypt())?;
        let plaintext = self
            .key
            .open_in_place(nonce, TokenStore::aad(person), ciphertext)
            .map_err(|_| decrypt())?;
        serde_json::from_slice(plaintext).map_err(|_| decrypt())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use proptest::prelude::*;

    use super::*;
    use crate::strategies::timestamp;

    fn temporary_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oura-exporter-test-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        dir
    }

    fn store(dir: &Path, key_byte: u8) -> TokenStore {
        TokenStore::new(dir.to_owned(), &TokenEncryptionKey::new([key_byte; 32]))
    }

    fn token() -> StoredToken {
        StoredToken {
            access_token: "access-secret".to_owned(),
            refresh_token: "refresh-secret".to_owned(),
            expires_at: DateTime::parse_from_rfc3339("2030-01-01T00:00:00Z")
                .unwrap()
                .to_utc(),
        }
    }

    fn person(id: &str) -> PersonId {
        PersonId::parse(id).unwrap()
    }

    #[tokio::test]
    async fn saves_and_loads_an_encrypted_token() {
        let dir = temporary_dir("token-store");
        let store = store(&dir, 1);
        let alice = person("alice");

        assert_eq!(store.load(&alice).await.unwrap(), None);
        store.save(&alice, &token()).await.unwrap();
        assert_eq!(store.load(&alice).await.unwrap(), Some(token()));

        let file = std::fs::read(dir.join("alice.token")).unwrap();
        let text = String::from_utf8_lossy(&file);
        assert!(
            !text.contains("refresh-secret"),
            "the file holds the token in plain text"
        );
        assert_eq!(file.first(), Some(&FORMAT_VERSION));
    }

    #[tokio::test]
    async fn each_save_uses_a_new_nonce() {
        let dir = temporary_dir("token-store-nonce");
        let store = store(&dir, 1);
        let alice = person("alice");

        store.save(&alice, &token()).await.unwrap();
        let first = std::fs::read(dir.join("alice.token")).unwrap();
        store.save(&alice, &token()).await.unwrap();
        let second = std::fs::read(dir.join("alice.token")).unwrap();

        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn a_file_does_not_open_with_another_key_or_as_another_person() {
        let dir = temporary_dir("token-store-wrong");
        let alice = person("alice");
        store(&dir, 1).save(&alice, &token()).await.unwrap();

        assert!(matches!(
            store(&dir, 2).load(&alice).await,
            Err(TokenStoreError::Decrypt(_))
        ));

        std::fs::copy(dir.join("alice.token"), dir.join("bob.token")).unwrap();
        assert!(matches!(
            store(&dir, 1).load(&person("bob")).await,
            Err(TokenStoreError::Decrypt(_))
        ));
    }

    #[tokio::test]
    async fn a_damaged_file_is_an_error() {
        let dir = temporary_dir("token-store-damaged");
        let alice = person("alice");
        store(&dir, 1).save(&alice, &token()).await.unwrap();
        let path = dir.join("alice.token");
        let mut file = std::fs::read(&path).unwrap();
        if let Some(last) = file.last_mut() {
            *last ^= 1;
        }
        std::fs::write(&path, &file).unwrap();

        assert!(matches!(
            store(&dir, 1).load(&alice).await,
            Err(TokenStoreError::Decrypt(_))
        ));
    }

    /// `seal` and `open` do no I/O, so the directory is never created.
    fn memory_store() -> TokenStore {
        store(Path::new("/nonexistent/oura-exporter-token-store"), 1)
    }

    fn is_decrypt_error(opened: Result<StoredToken, TokenStoreError>) -> bool {
        matches!(opened, Err(TokenStoreError::Decrypt(_)))
    }

    proptest! {
        #[test]
        fn any_token_opens_as_it_was_sealed(
            access_token in any::<String>(),
            refresh_token in any::<String>(),
            expires_at in timestamp(),
        ) {
            let store = memory_store();
            let alice = person("alice");
            let token = StoredToken { access_token, refresh_token, expires_at };

            let opened = store.open(&alice, store.seal(&alice, &token).unwrap());

            prop_assert!(opened.is_ok_and(|opened| opened == token));
        }

        #[test]
        fn any_other_file_fails_to_open(
            file in prop_oneof![
                proptest::collection::vec(any::<u8>(), 0..100),
                proptest::collection::vec(any::<u8>(), 0..100).prop_map(|rest| [vec![FORMAT_VERSION], rest].concat()),
            ],
        ) {
            prop_assert!(is_decrypt_error(memory_store().open(&person("alice"), file)));
        }

        #[test]
        fn a_sealed_file_with_any_byte_changed_fails_to_open(
            position in any::<proptest::sample::Index>(),
            flip in 1..=u8::MAX,
        ) {
            let store = memory_store();
            let alice = person("alice");
            let mut file = store.seal(&alice, &token()).unwrap();
            let position = position.index(file.len());
            file[position] ^= flip;

            prop_assert!(is_decrypt_error(store.open(&alice, file)));
        }
    }
}
