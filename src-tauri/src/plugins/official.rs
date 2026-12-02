use super::archive::Package;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

const SIGNATURE_FILE: &str = "wtools-official.sig";
const SIGNING_DOMAIN: &[u8] = b"wtools-official-v1\0";
const PUBLIC_KEY: [u8; 32] = [
    43, 144, 83, 98, 42, 193, 155, 44, 149, 47, 10, 181, 70, 106, 77, 3,
    79, 167, 98, 69, 113, 69, 48, 6, 72, 141, 164, 170, 7, 51, 124, 128,
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Memo,
    Hosts,
    Todo,
    Processes,
    WebLauncher,
    Screenshot,
}

impl Tool {
    pub(super) const COUNT: usize = 6;

    pub(super) fn named(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "wtools-memo" => Some(Self::Memo),
            "wtools-hosts" => Some(Self::Hosts),
            "wtools-todo" => Some(Self::Todo),
            "wtools-process-killer" => Some(Self::Processes),
            "wtools-web-launcher" => Some(Self::WebLauncher),
            "wtools-screenshot" => Some(Self::Screenshot),
            _ => None,
        }
    }

    pub(super) fn verified(name: &str, package: &Package) -> Option<Self> {
        let tool = Self::named(name)?;
        let sig_bytes = package.get(SIGNATURE_FILE)?;
        verify_signature(&PUBLIC_KEY, package, sig_bytes).then_some(tool)
    }
}

fn package_digest(package: &Package) -> [u8; 32] {
    // Hash every sorted path and its contents, including lengths. ZIP
    // timestamps and compression settings do not affect this digest.
    let mut hash = Sha256::new();
    for (path, bytes) in &package.files {
        if path == SIGNATURE_FILE {
            continue;
        }
        hash.update((path.len() as u64).to_be_bytes());
        hash.update(path.as_bytes());
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes.as_ref());
    }
    hash.finalize().into()
}

fn verify_signature(public_key: &[u8; 32], package: &Package, sig_bytes: &[u8]) -> bool {
    let Ok(sig_text) = std::str::from_utf8(sig_bytes) else {
        return false;
    };
    let Ok(raw_sig) = STANDARD.decode(sig_text.trim()) else {
        return false;
    };
    let Ok(sig_array): Result<[u8; 64], _> = raw_sig.try_into() else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    let signature = Signature::from_bytes(&sig_array);
    let digest = package_digest(package);
    let mut message = Vec::with_capacity(SIGNING_DOMAIN.len() + digest.len());
    message.extend_from_slice(SIGNING_DOMAIN);
    message.extend_from_slice(&digest);
    verifying_key.verify(&message, &signature).is_ok()
}
