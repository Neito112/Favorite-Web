use crate::model::{AppState, Bookmark, Settings};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use keyring::Entry;
use rand::{rngs::OsRng, RngCore};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use thiserror::Error;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const VAULT_MAGIC: &[u8; 8] = b"FAVOVLT1";
const NONCE_BYTES: usize = 24;
const MAX_VAULT_BYTES: u64 = 256 * 1024 * 1024;
const KEYRING_SERVICE: &str = "com.neito112.favo";
const KEYRING_ACCOUNT: &str = "vault-master-key-v1";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Không thể truy cập kho khóa của hệ điều hành: {0}")]
    Keyring(#[from] keyring::Error),
    #[error("Không thể đọc/ghi dữ liệu: {0}")]
    Io(#[from] std::io::Error),
    #[error("Vault không đúng định dạng hoặc đã bị sửa đổi.")]
    InvalidVault,
    #[error("Không thể xác thực hoặc giải mã vault. Dữ liệu không bị ghi đè.")]
    Authentication,
    #[error("Dữ liệu vault quá lớn.")]
    TooLarge,
    #[error("JSON vault không hợp lệ: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Clone, Debug, Default)]
pub struct MigrationReport {
    pub imported_bookmarks: usize,
    pub imported_icons: usize,
    pub copied_fonts: usize,
    pub found_legacy_data: bool,
}

pub struct Vault {
    path: PathBuf,
    data_dir: PathBuf,
    key: [u8; 32],
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

impl Vault {
    pub fn open() -> Result<(Self, AppState, MigrationReport), VaultError> {
        let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        let data_dir = base.join("Favo-Rust");
        fs::create_dir_all(&data_dir)?;
        secure_dir_permissions(&data_dir);

        let key = load_or_create_master_key()?;
        let path = data_dir.join("vault.favo");
        let vault = Self { path, data_dir, key };

        let mut migration = MigrationReport::default();
        let state = if vault.path.exists() {
            vault.load()?
        } else if vault.path.with_extension("bak").exists() {
            let backup = vault.path.with_extension("bak");
            fs::copy(&backup, &vault.path)?;
            vault.load()?
        } else {
            let (state, report) = import_legacy_data(&vault.data_dir)?;
            migration = report;
            vault.save(&state)?;
            state
        };

        let mut state = state;
        state.normalize();
        Ok((vault, state, migration))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn fonts_dir(&self) -> PathBuf {
        self.data_dir.join("fonts")
    }

    pub fn temp_dir() -> PathBuf {
        std::env::temp_dir().join("Favo_DropZone")
    }

    pub fn load(&self) -> Result<AppState, VaultError> {
        let bytes = fs::read(&self.path)?;
        if bytes.len() as u64 > MAX_VAULT_BYTES {
            return Err(VaultError::TooLarge);
        }
        decrypt_payload(&self.key, &bytes)
    }

    pub fn save(&self, state: &AppState) -> Result<(), VaultError> {
        let plain = Zeroizing::new(serde_json::to_vec(state)?);
        if plain.len() as u64 > MAX_VAULT_BYTES {
            return Err(VaultError::TooLarge);
        }
        let encrypted = encrypt_payload(&self.key, plain.as_slice())?;
        atomic_replace(&self.path, &encrypted)?;
        Ok(())
    }

    /// Export is always ciphertext; the matching OS-keyring key is required to restore.
    pub fn export_backup(&self, destination: &Path) -> Result<(), VaultError> {
        fs::copy(&self.path, destination)?;
        Ok(())
    }

    /// Import only accepts an authenticated vault encrypted with this OS account's key.
    pub fn import_backup(&self, source: &Path) -> Result<AppState, VaultError> {
        let bytes = fs::read(source)?;
        if bytes.len() as u64 > MAX_VAULT_BYTES {
            return Err(VaultError::TooLarge);
        }
        let state = decrypt_payload(&self.key, &bytes)?;
        atomic_replace(&self.path, &bytes)?;
        Ok(state)
    }

    pub fn copy_fonts_from_legacy(&self) -> Result<usize, VaultError> {
        let target = self.fonts_dir();
        fs::create_dir_all(&target)?;
        let mut copied = 0usize;

        for root in legacy_roots() {
            for candidate in [
                root.join("fonts"),
                root.join("UserData").join("fonts"),
                root.join("data").join("fonts"),
            ] {
                if !candidate.is_dir() {
                    continue;
                }
                for entry in fs::read_dir(candidate)? {
                    let entry = entry?;
                    let source = entry.path();
                    if !source.is_file() || !is_font_file(&source) {
                        continue;
                    }
                    let Some(name) = source.file_name() else { continue };
                    let destination = target.join(name);
                    if !destination.exists() && fs::copy(&source, &destination).is_ok() {
                        copied += 1;
                    }
                }
            }
        }
        Ok(copied)
    }
}

fn load_or_create_master_key() -> Result<[u8; 32], VaultError> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)?;
    match entry.get_secret() {
        Ok(secret) => {
            if secret.len() != 32 {
                return Err(VaultError::InvalidVault);
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&secret);
            let mut secret = secret;
            secret.zeroize();
            Ok(key)
        }
        Err(keyring::Error::NoEntry) => {
            let mut key = [0u8; 32];
            OsRng.fill_bytes(&mut key);
            entry.set_secret(&key)?;
            Ok(key)
        }
        Err(error) => Err(VaultError::Keyring(error)),
    }
}

fn encrypt_payload(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| VaultError::InvalidVault)?;
    let mut nonce = [0u8; NONCE_BYTES];
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: VAULT_MAGIC,
            },
        )
        .map_err(|_| VaultError::Authentication)?;

    let mut output = Vec::with_capacity(VAULT_MAGIC.len() + nonce.len() + ciphertext.len());
    output.extend_from_slice(VAULT_MAGIC);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    nonce.zeroize();
    Ok(output)
}

fn decrypt_payload(key: &[u8; 32], bytes: &[u8]) -> Result<AppState, VaultError> {
    if bytes.len() < VAULT_MAGIC.len() + NONCE_BYTES + 16
        || &bytes[..VAULT_MAGIC.len()] != VAULT_MAGIC
    {
        return Err(VaultError::InvalidVault);
    }
    let nonce_start = VAULT_MAGIC.len();
    let nonce_end = nonce_start + NONCE_BYTES;
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| VaultError::InvalidVault)?;
    let mut plaintext = cipher
        .decrypt(
            XNonce::from_slice(&bytes[nonce_start..nonce_end]),
            Payload {
                msg: &bytes[nonce_end..],
                aad: VAULT_MAGIC,
            },
        )
        .map_err(|_| VaultError::Authentication)?;

    let parsed = serde_json::from_slice(&plaintext);
    plaintext.zeroize();
    let mut state: AppState = parsed?;
    state.normalize();
    Ok(state)
}

fn atomic_replace(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let parent = path.parent().ok_or(VaultError::InvalidVault)?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".vault-{}.tmp", Uuid::new_v4()));
    let backup = path.with_extension("bak");

    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        let _ = fs::remove_file(&temp);
        return Err(VaultError::Io(error));
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
    }

    let had_current = path.exists();
    if had_current {
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup)?;
    }

    if let Err(error) = fs::rename(&temp, path) {
        if had_current && backup.exists() {
            let _ = fs::rename(&backup, path);
        }
        let _ = fs::remove_file(&temp);
        return Err(VaultError::Io(error));
    }

    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn secure_dir_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "woff" | "woff2"))
        .unwrap_or(false)
}

fn legacy_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(appdata) = dirs::config_dir() {
        roots.push(appdata.join("Favo").join("UserData"));
        roots.push(appdata.join("favo-app").join("UserData"));
        roots.push(appdata.join("Favorite-Web").join("UserData"));
    }
    if let Some(data) = dirs::data_local_dir() {
        roots.push(data.join("Favo").join("UserData"));
        roots.push(data.join("favo-app").join("UserData"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("data"));
        roots.push(cwd.join("UserData"));
        roots.push(cwd.join("Favorite-Web").join("data"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.push(parent.join("data"));
            roots.push(parent.join("resources").join("data"));
            roots.push(parent.join("UserData"));
            if let Some(grandparent) = parent.parent() {
                roots.push(grandparent.join("data"));
                roots.push(grandparent.join("resources").join("data"));
            }
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

fn import_legacy_data(destination: &Path) -> Result<(AppState, MigrationReport), VaultError> {
    let mut state = AppState::default();
    let mut report = MigrationReport::default();
    let roots = legacy_roots();

    for root in &roots {
        let bookmarks_dir = if root.ends_with("UserData") {
            root.join("bookmarks")
        } else {
            root.join("bookmarks")
        };
        if !bookmarks_dir.is_dir() {
            continue;
        }
        report.found_legacy_data = true;

        for entry in fs::read_dir(&bookmarks_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let bytes = match fs::read(&path) {
                Ok(bytes) if bytes.len() <= 1024 * 1024 => bytes,
                _ => continue,
            };
            let value: Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let mut bookmark = Bookmark::default();
            bookmark.id = string_field(&value, &["id", "bookmarkId"])
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            bookmark.title = string_field(&value, &["title", "name"]).unwrap_or_default();
            bookmark.url = string_field(&value, &["url", "href"]).unwrap_or_default();
            bookmark.category = string_field(&value, &["category", "group"])
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Uncategorized".to_owned());
            bookmark.is_favorite = bool_field(&value, &["isFavorite", "favorite"]);
            bookmark.deleted = bool_field(&value, &["deleted", "isDeleted"]);
            bookmark.icon_url = string_field(&value, &["iconUrl", "icon_url"]);
            bookmark.created_at = string_field(&value, &["createdAt", "created_at"])
                .unwrap_or_else(|| bookmark.created_at.clone());
            bookmark.updated_at = string_field(&value, &["updatedAt", "updated_at"])
                .unwrap_or_else(|| bookmark.created_at.clone());

            if let Some(icon_ref) = string_field(&value, &["localIconPath", "iconPath"]) {
                if let Some(file_name) = Path::new(&icon_ref).file_name() {
                    for root in &roots {
                        for candidate in [
                            root.join("icons").join(file_name),
                            root.join("UserData").join("icons").join(file_name),
                            root.join("data").join("icons").join(file_name),
                        ] {
                            if candidate.is_file() {
                                if let Ok(bytes) = fs::read(candidate) {
                                    if bytes.len() <= 5 * 1024 * 1024 {
                                        bookmark.icon_b64 = Some(BASE64.encode(bytes));
                                        report.imported_icons += 1;
                                    }
                                }
                                break;
                            }
                        }
                        if bookmark.icon_b64.is_some() {
                            break;
                        }
                    }
                }
            }
            if state.bookmarks.iter().any(|b| b.id == bookmark.id) {
                bookmark.id = Uuid::new_v4().to_string();
            }
            state.bookmarks.push(bookmark);
            report.imported_bookmarks += 1;
        }
    }

    for root in &roots {
        let settings_candidates = [
            root.join("settings.json"),
            root.join("UserData").join("settings.json"),
        ];
        for path in settings_candidates {
            if !path.is_file() {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    state.settings = legacy_settings(&value);
                    report.found_legacy_data = true;
                    break;
                }
            }
        }
        if state.settings.background_b64.is_none() {
            let background_candidates = [
                root.join("background.png"),
                root.join("UserData").join("background.png"),
            ];
            for path in background_candidates {
                if let Ok(bytes) = fs::read(path) {
                    if bytes.len() <= 20 * 1024 * 1024 {
                        state.settings.background_b64 = Some(BASE64.encode(bytes));
                        break;
                    }
                }
            }
        }
    }

    fs::create_dir_all(destination.join("fonts"))?;
    let _ = report;
    state.normalize();
    Ok((state, report))
}

fn string_field(value: &Value, names: &[&str]) -> Option<String> {
    names.iter()
        .find_map(|name| value.get(*name).and_then(Value::as_str).map(str::to_owned))
}

fn bool_field(value: &Value, names: &[&str]) -> bool {
    names.iter().find_map(|name| value.get(*name).and_then(Value::as_bool)).unwrap_or(false)
}

fn legacy_settings(value: &Value) -> Settings {
    let mut settings = Settings::default();
    if let Some(v) = string_field(value, &["theme"]) {
        settings.theme = v;
    }
    if let Some(v) = string_field(value, &["lang", "language"]) {
        settings.language = v;
    }
    if let Some(v) = string_field(value, &["font", "fontFamily"]) {
        settings.font_family = v;
    }
    if let Some(v) = string_field(value, &["accentColor", "accent_color"]) {
        settings.accent_color = v;
    }
    if let Some(v) = value.get("gridCols").and_then(Value::as_u64) {
        settings.grid_columns = v.clamp(4, 18) as u8;
    }
    if let Some(v) = value.get("bgOpacity").and_then(Value::as_u64) {
        settings.background_opacity = v.min(100) as u8;
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_vault_round_trip() {
        let mut key = [11u8; 32];
        let state = AppState::default();
        let encrypted = encrypt_payload(&key, &serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(&encrypted[..8], VAULT_MAGIC);
        let opened = decrypt_payload(&key, &encrypted).unwrap();
        assert_eq!(opened.bookmarks.len(), 0);
        key.zeroize();
    }

    #[test]
    fn tampering_is_detected() {
        let key = [9u8; 32];
        let state = AppState::default();
        let mut encrypted = encrypt_payload(&key, &serde_json::to_vec(&state).unwrap()).unwrap();
        let last = encrypted.len() - 1;
        encrypted[last] ^= 0x80;
        assert!(matches!(decrypt_payload(&key, &encrypted), Err(VaultError::Authentication)));
    }
}
