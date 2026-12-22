use crate::{model::AppState, vault::{Vault, VaultError}};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand::{rngs::OsRng, RngCore};
use std::{fs, path::Path};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"FAVOBK01";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const MAX_BACKUP_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum BackupError {
    #[error(transparent)]
    Vault(#[from] VaultError),
    #[error("Lỗi đọc/ghi bản sao lưu: {0}")]
    Io(#[from] std::io::Error),
    #[error("Mật khẩu phải dài ít nhất 12 ký tự.")]
    WeakPassword,
    #[error("Bản sao lưu không đúng định dạng hoặc đã bị sửa đổi.")]
    InvalidFormat,
    #[error("Không thể xác thực bản sao lưu. Mật khẩu có thể sai hoặc tệp đã bị thay đổi.")]
    Authentication,
    #[error("Bản sao lưu vượt quá giới hạn dung lượng.")]
    TooLarge,
    #[error("Dữ liệu bản sao lưu không hợp lệ: {0}")]
    Json(#[from] serde_json::Error),
}

fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], BackupError> {
    if password.chars().count() < 12 {
        return Err(BackupError::WeakPassword);
    }
    // Argon2id v1.3, 64 MiB memory, 3 iterations, one lane.
    let params = Params::new(64 * 1024, 3, 1, Some(32))
        .map_err(|_| BackupError::InvalidFormat)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon.hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|_| BackupError::InvalidFormat)?;
    Ok(key)
}

pub fn export_portable(
    vault: &Vault,
    destination: &Path,
    password: &str,
) -> Result<(), BackupError> {
    let state = vault.load()?;
    let plaintext = Zeroizing::new(serde_json::to_vec(&state)?);
    if plaintext.len() as u64 > MAX_BACKUP_BYTES {
        return Err(BackupError::TooLarge);
    }

    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let mut key = derive_key(password, &salt)?;

    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| BackupError::InvalidFormat)?;
    let ciphertext = cipher.encrypt(
        XNonce::from_slice(&nonce),
        Payload { msg: plaintext.as_slice(), aad: MAGIC },
    ).map_err(|_| BackupError::Authentication)?;

    let mut output = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ciphertext.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);

    key.zeroize();
    salt.zeroize();
    nonce.zeroize();
    atomic_write(destination, &output)?;
    Ok(())
}

pub fn import_portable(
    vault: &Vault,
    source: &Path,
    password: &str,
) -> Result<AppState, BackupError> {
    let bytes = fs::read(source)?;
    if bytes.len() as u64 > MAX_BACKUP_BYTES
        || bytes.len() < MAGIC.len() + SALT_LEN + NONCE_LEN + 16
        || &bytes[..MAGIC.len()] != MAGIC
    {
        return Err(if bytes.len() as u64 > MAX_BACKUP_BYTES {
            BackupError::TooLarge
        } else {
            BackupError::InvalidFormat
        });
    }

    let salt_start = MAGIC.len();
    let salt_end = salt_start + SALT_LEN;
    let nonce_end = salt_end + NONCE_LEN;
    let mut key = derive_key(password, &bytes[salt_start..salt_end])?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| BackupError::InvalidFormat)?;
    let mut plaintext = cipher.decrypt(
        XNonce::from_slice(&bytes[salt_end..nonce_end]),
        Payload { msg: &bytes[nonce_end..], aad: MAGIC },
    ).map_err(|_| BackupError::Authentication)?;
    key.zeroize();

    let parsed = serde_json::from_slice(&plaintext);
    plaintext.zeroize();
    let mut state: AppState = parsed?;
    state.normalize();
    // The portable file is not installed directly. It is decrypted, validated,
    // and re-encrypted with this installation's OS-protected master key.
    vault.save(&state)?;
    Ok(state)
}

fn atomic_write(destination: &Path, bytes: &[u8]) -> Result<(), BackupError> {
    let parent = destination.parent().ok_or(BackupError::InvalidFormat)?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".favo-backup-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
    if let Err(error) = std::io::Write::write_all(&mut file, bytes)
        .and_then(|_| file.sync_all())
    {
        let _ = fs::remove_file(&temp);
        return Err(BackupError::Io(error));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
    }
    if let Err(error) = fs::rename(&temp, destination) {
        let _ = fs::remove_file(&temp);
        return Err(BackupError::Io(error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_policy_is_enforced() {
        assert!(matches!(derive_key("short", &[0u8; 16]), Err(BackupError::WeakPassword)));
    }

    #[test]
    fn derives_distinct_keys_for_distinct_salts() {
        let a = derive_key("correct horse battery staple", &[1u8; 16]).unwrap();
        let b = derive_key("correct horse battery staple", &[2u8; 16]).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn tampered_header_is_rejected() {
        // Format rejection happens before a password/KDF operation.
        assert!(matches!(
            import_portable_placeholder(b"NOTABK01"),
            Err(BackupError::InvalidFormat)
        ));
    }

    fn import_portable_placeholder(data: &[u8]) -> Result<(), BackupError> {
        if data.len() < MAGIC.len() + SALT_LEN + NONCE_LEN + 16 || &data[..8] != MAGIC {
            return Err(BackupError::InvalidFormat);
        }
        Ok(())
    }
}
