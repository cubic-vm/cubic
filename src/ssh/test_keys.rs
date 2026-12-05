use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{PrivateKey, PublicKey};

/// Builds keys from a fixed seed, so tests stay repeatable without the
/// random generator of the host.
pub struct TestKeys;

impl TestKeys {
    pub fn build_private_key(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    pub fn build_public_key(seed: u8) -> PublicKey {
        Self::build_private_key(seed).public_key().clone()
    }
}
