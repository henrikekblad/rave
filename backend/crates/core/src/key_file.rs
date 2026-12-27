//! The server's key files (`DATA_DIR/<name>.key`): 32 random bytes as hex,
//! created once with owner-only permissions and read at every start (the
//! link proxy's signing key, other accounts' secrets, the MFA key).

use std::fmt::Write as FmtWrite;

use rand::RngCore;

/// Create a new secret file exclusively (`create_new`) with `mode` on Unix,
/// so the secret is never readable by others between write and chmod and an
/// existing file or symlink is never followed. Returns `AlreadyExists` when
/// another start created it first.
pub fn write_new_secret_file(path: &std::path::Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, mode);
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = opts.open(path)?;
    // The creation mode was filtered by the process umask; fchmod the open
    // handle so the file gets exactly the target mode (e.g. 0640 for .mfa_key
    // under umask 077).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = file.set_permissions(std::fs::Permissions::from_mode(mode)) {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
    }
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Tighten an existing secret file whose mode has more permission bits than
/// `mode` (for example a key written before permissions were applied).
#[cfg(unix)]
pub fn tighten_secret_file(path: &std::path::Path, mode: u32, file_name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else { return };
    let current = meta.permissions().mode() & 0o777;
    if current & !mode == 0 {
        return;
    }
    match std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
        Ok(()) => tracing::warn!("Tightened {file_name} permissions from {current:o} to {mode:o}"),
        Err(e) => tracing::warn!("Could not tighten {file_name} permissions from {current:o} to {mode:o}: {e}"),
    }
}

#[cfg(not(unix))]
pub fn tighten_secret_file(_path: &std::path::Path, _mode: u32, _file_name: &str) {}

/// Generate or load a 32-byte signing secret from `{data_dir}/{file_name}`.
/// Creates and persists the file on first run.
pub fn load_or_create_key_file(data_dir: &str, file_name: &str) -> Result<Vec<u8>, String> {
    let path = std::path::Path::new(data_dir).join(file_name);

    let parse = |hex: String| -> Result<Vec<u8>, String> {
        let bytes = decode_hex(hex.trim())
            .map_err(|e| format!("{file_name} is corrupt: {e}"))?;
        if bytes.len() != 32 {
            return Err(format!("{file_name} must be 32 bytes (64 hex chars)"));
        }
        Ok(bytes)
    };
    let read_existing = || -> Result<Vec<u8>, String> {
        tighten_secret_file(&path, 0o600, file_name);
        let hex = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read {file_name}: {e}"))?;
        parse(hex)
    };

    match std::fs::read_to_string(&path) {
        Ok(hex) => {
            tighten_secret_file(&path, 0o600, file_name);
            return parse(hex);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Failed to read {file_name}: {e}")),
    }

    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(secret.as_mut_slice());
    let hex = encode_hex(&secret);
    match write_new_secret_file(&path, hex.as_bytes(), 0o600) {
        Ok(()) => {
            tracing::info!("Generated new signing key at {}", path.display());
            Ok(secret.to_vec())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_existing(),
        Err(e) => Err(format!("Failed to write {file_name}: {e}")),
    }
}

/// Lower-case hex of `bytes`.
pub fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// The bytes of a hex string.
pub fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn key_file_is_created_private_and_reused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_str().unwrap();
        let first = load_or_create_key_file(data, "test.key").unwrap();
        let path = dir.path().join("test.key");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let second = load_or_create_key_file(data, "test.key").unwrap();
        assert_eq!(first, second);
        // An older key left group- or world-readable is tightened on the read path.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load_or_create_key_file(data, "test.key").unwrap(), first);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_second_creator_reads_the_existing_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("race.key");
        write_new_secret_file(&path, b"already-there", 0o600).unwrap();
        assert!(write_new_secret_file(&path, b"other", 0o600).unwrap_err().kind() == std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"already-there");
    }
}
