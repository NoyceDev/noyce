//! OS-protected secret storage for integration credentials: Windows DPAPI, the macOS Keychain
//! (a long secret split over several Keychain items), and the Linux Secret Service. Where Linux
//! has no Secret Service (a server, WSL, `NOYCE_HEADLESS=1`), secrets are kept in owner-only
//! `0600` files under `<NOYCE_HOME>/secrets/`, readable by that user. Secrets are never logged.

use crate::{Error, noyce_home, write_private_file};
use std::io;
use std::path::{Path, PathBuf};

/// Keychain / Secret Service identity. Kept from the Gnomcode era on purpose: changing it
/// would orphan secrets that existing installs already stored under this name.
#[cfg(any(unix, test))]
const KEYSTORE_ID: &str = "gnomcode";

/// Validates a secret key name to prevent path traversal or shell metacharacters.
fn validate_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "secret name must be 1-64 ASCII letters, digits, '-' or '_'",
        )
        .into());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn secret_file_path_in(base: &std::path::Path, name: &str) -> PathBuf {
    base.join("secrets").join(format!("{name}.dpapi"))
}

#[cfg(target_os = "windows")]
fn secret_file_path(name: &str) -> PathBuf {
    secret_file_path_in(&noyce_home(), name)
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn file_secret_path_in(base: &Path, name: &str) -> PathBuf {
    base.join("secrets").join(format!("{name}.secret"))
}

#[cfg(unix)]
#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS keeps secrets in the Keychain only
fn restrict_secret_dir_700(dir: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = std::fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlinked secrets directory",
        )
        .into());
    }
    let mut perms = meta.permissions();
    perms.set_mode(0o700);
    std::fs::set_permissions(dir, perms)?;
    Ok(())
}

#[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
fn save_file_secret_at(path: &Path, value: &str) -> Result<(), Error> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlinked secret file",
        )
        .into());
    }
    if let Some(parent) = path.parent() {
        if let Ok(meta) = std::fs::symlink_metadata(parent)
            && meta.file_type().is_symlink()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing symlinked secrets directory",
            )
            .into());
        }
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        restrict_secret_dir_700(parent)?;
    }
    write_private_file(path, value.as_bytes())
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn load_file_secret_at(path: &Path) -> Result<Option<String>, Error> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing non-regular secret file",
        )
        .into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to read secret file with group or world permissions",
            )
            .into());
        }
    }
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| io::Error::other("Stored file secret is not valid UTF-8"))?;
    Ok(Some(text))
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn delete_file_secret_at(path: &Path) -> Result<(), Error> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing symlinked secret file",
            )
            .into());
        }
        Ok(_) => std::fs::remove_file(path)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn secret_service_available() -> bool {
    if noyce_core::env::var_os("HEADLESS").is_some_and(|v| v == "1")
        || noyce_core::env::var_os("SECRET_BACKEND").is_some_and(|v| v == "file")
    {
        return false;
    }
    static SECRET_TOOL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
        // A session bus without secret-tool (WSL, minimal desktops) made every read search PATH
        // for it, ~50 ms each on WSL; look once per run. Installing it later needs a restart.
        && *SECRET_TOOL.get_or_init(|| crate::executables::on_path("secret-tool"))
}

/// Returns the active OS/headless secret storage backend description for diagnostics.
#[must_use]
pub fn secret_backend_label() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Windows DPAPI"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS Keychain"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if secret_service_available() {
            "Linux Secret Service"
        } else {
            "Headless file store (0600)"
        }
    }
}

/// Saves a secret using the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or the OS secret store fails.
pub fn save_secret(name: &str, value: &str) -> Result<(), Error> {
    validate_name(name)?;
    save_secret_os(name, value)
}

/// Loads a secret from the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or the OS secret store fails.
pub fn load_secret(name: &str) -> Result<Option<String>, Error> {
    validate_name(name)?;
    load_secret_os(name)
}

/// Deletes a secret from the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or deletion fails.
pub fn delete_secret(name: &str) -> Result<(), Error> {
    validate_name(name)?;
    delete_secret_os(name)
}

#[cfg(target_os = "windows")]
fn run_dpapi(script: &str, stdin_data: &[u8]) -> Result<Vec<u8>, Error> {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(stdin_data)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other("Windows DPAPI secret operation failed").into());
    }
    Ok(output.stdout)
}

#[cfg(target_os = "windows")]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    save_secret_at(&secret_file_path(name), value)
}

#[cfg(target_os = "windows")]
fn save_secret_at(path: &std::path::Path, value: &str) -> Result<(), Error> {
    let script = concat!(
        "Add-Type -AssemblyName System.Security; ",
        "$in = [Console]::In.ReadToEnd(); ",
        "$bytes = [System.Text.Encoding]::UTF8.GetBytes($in); ",
        "$enc = [System.Security.Cryptography.ProtectedData]::Protect(",
        "$bytes, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); ",
        "[Console]::Out.Write([Convert]::ToBase64String($enc))"
    );
    let protected = run_dpapi(script, value.as_bytes())?;
    write_private_file(path, &protected)
}

#[cfg(target_os = "windows")]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    load_secret_at(&secret_file_path(name))
}

#[cfg(target_os = "windows")]
fn load_secret_at(path: &std::path::Path) -> Result<Option<String>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    let protected = std::fs::read(path)?;
    let script = concat!(
        "Add-Type -AssemblyName System.Security; ",
        "$b64 = [Console]::In.ReadToEnd().Trim(); ",
        "$enc = [Convert]::FromBase64String($b64); ",
        "$plain = [System.Security.Cryptography.ProtectedData]::Unprotect(",
        "$enc, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); ",
        "[Console]::Out.Write([System.Text.Encoding]::UTF8.GetString($plain))"
    );
    let plain = run_dpapi(script, &protected)?;
    let text = String::from_utf8(plain)
        .map_err(|_| io::Error::other("Stored secret is not valid UTF-8"))?;
    Ok(Some(text))
}

#[cfg(target_os = "windows")]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    delete_secret_at(&secret_file_path(name))
}

#[cfg(target_os = "windows")]
fn delete_secret_at(path: &std::path::Path) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// A Keychain item's service name: `com.gnomcode.<name>`, and for one piece of a long secret
/// `com.gnomcode.<name>.<generation>.<index>` (names hold no `.`, so the two never meet).
#[cfg(any(target_os = "macos", test))]
fn keychain_service(name: &str, piece: Option<(&str, usize)>) -> String {
    match piece {
        None => format!("com.gnomcode.{name}"),
        Some((generation, index)) => format!("com.gnomcode.{name}.{generation}.{index}"),
    }
}

/// What the item `com.gnomcode.<name>` holds for a secret kept in pieces.
#[cfg(any(target_os = "macos", test))]
const KEYCHAIN_MANIFEST: &str = "noyce-pieces-v1:";
/// Hex characters per piece: `security -i` reads at most 4095 bytes a line.
#[cfg(any(target_os = "macos", test))]
const KEYCHAIN_PIECE: usize = 3600;

/// The `security -i` lines that store `value` in the Keychain: the secret as hex, in pieces that
/// each fit on one line, under a new `generation`, then the manifest naming that generation and
/// how many pieces it has. Hex keeps every piece printable, so `security -w` reads it back as
/// saved, and keeps the secret out of argv, where process lists show it. The manifest goes
/// last, so a save cut short leaves the previous secret readable.
#[cfg(any(target_os = "macos", test))]
fn keychain_save_lines(name: &str, value: &str, generation: &str) -> Vec<String> {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        let _ = write!(hex, "{byte:02x}");
    }
    let pieces: Vec<&str> = hex
        .as_bytes()
        .chunks(KEYCHAIN_PIECE)
        .filter_map(|piece| std::str::from_utf8(piece).ok())
        .collect();
    let add = |service: String, text: &str| {
        format!("add-generic-password -U -s {service} -a {KEYSTORE_ID} -w {text}\n")
    };
    let mut lines: Vec<String> = pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| add(keychain_service(name, Some((generation, index))), piece))
        .collect();
    lines.push(add(
        keychain_service(name, None),
        &format!("{KEYCHAIN_MANIFEST}{generation}:{}", pieces.len()),
    ));
    lines
}

/// The generation and piece count a manifest names; `None` for an item saved whole by an
/// earlier version.
#[cfg(any(target_os = "macos", test))]
fn keychain_manifest(text: &str) -> Option<(String, usize)> {
    let (generation, count) = text.strip_prefix(KEYCHAIN_MANIFEST)?.split_once(':')?;
    if generation.is_empty() || !generation.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some((generation.to_owned(), count.parse().ok()?))
}

/// The secret from its pieces in order. A missing or damaged piece fails the whole read.
#[cfg(any(target_os = "macos", test))]
fn keychain_assemble(pieces: &[Option<String>]) -> Result<String, Error> {
    let damaged = || io::Error::other("A Keychain secret is incomplete; save it again");
    let mut bytes = Vec::new();
    for piece in pieces {
        let piece = piece.as_deref().ok_or_else(damaged)?;
        if piece.len() % 2 != 0 {
            return Err(damaged().into());
        }
        for pair in piece.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair).map_err(|_| damaged())?;
            bytes.push(u8::from_str_radix(pair, 16).map_err(|_| damaged())?);
        }
    }
    String::from_utf8(bytes)
        .map_err(|_| io::Error::other("Keychain secret is not valid UTF-8").into())
}

/// Runs `security -i` with `lines` on stdin.
#[cfg(target_os = "macos")]
fn keychain_run(lines: &[String]) -> Result<(), Error> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .map(|mut stdin| stdin.write_all(lines.concat().as_bytes()));
    let status = child.wait()?;
    if !matches!(written, Some(Ok(()))) || !status.success() {
        return Err(io::Error::other("macOS Keychain save failed").into());
    }
    Ok(())
}

/// Saves to the Keychain in pieces (see [`keychain_save_lines`]) and counts the save only when
/// the whole secret reads back, then removes the previous pieces and any copy an earlier
/// version kept in the file store.
#[cfg(target_os = "macos")]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    let before = keychain_find(&keychain_service(name, None))
        .as_deref()
        .and_then(keychain_manifest);
    let generation = format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    keychain_run(&keychain_save_lines(name, value, &generation))?;
    if keychain_load(name)?.as_deref() != Some(value) {
        return Err(io::Error::other("macOS Keychain save failed").into());
    }
    if let Some((old, count)) = before.filter(|(old, _)| *old != generation) {
        keychain_delete_pieces(name, &old, count);
    }
    delete_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

/// A secret an earlier version kept in the file store moves into the Keychain when read; the
/// file is deleted once the Keychain holds it, and kept (and still read) if that fails.
#[cfg(target_os = "macos")]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    match load_file_secret_at(&file_secret_path_in(&noyce_home(), name))? {
        Some(value) => {
            if save_secret_os(name, &value).is_err() {
                tracing::warn!("could not move a stored secret into the macOS Keychain");
            }
            Ok(Some(value))
        }
        None => keychain_load(name),
    }
}

/// One Keychain item's text, `None` when there is none.
#[cfg(target_os = "macos")]
fn keychain_find(service: &str) -> Option<String> {
    let output = std::process::Command::new("security")
        .args([
            "find-generic-password",
            "-w",
            "-s",
            service,
            "-a",
            KEYSTORE_ID,
        ])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.trim_end_matches(['\r', '\n']).to_owned())
}

/// The secret: its pieces when the item holds a manifest, or the item itself when an earlier
/// version saved it whole.
#[cfg(target_os = "macos")]
fn keychain_load(name: &str) -> Result<Option<String>, Error> {
    let Some(text) = keychain_find(&keychain_service(name, None)) else {
        return Ok(None);
    };
    let Some((generation, count)) = keychain_manifest(&text) else {
        return Ok(Some(text));
    };
    let pieces: Vec<Option<String>> = (0..count)
        .map(|index| keychain_find(&keychain_service(name, Some((&generation, index)))))
        .collect();
    keychain_assemble(&pieces).map(Some)
}

#[cfg(target_os = "macos")]
fn keychain_delete_pieces(name: &str, generation: &str, count: usize) {
    for index in 0..count {
        keychain_delete_service(&keychain_service(name, Some((generation, index))));
    }
}

#[cfg(target_os = "macos")]
fn keychain_delete_service(service: &str) {
    use std::process::Command;
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", service, "-a", KEYSTORE_ID])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Deletes the secret's pieces, its item, and any copy in the file store.
#[cfg(target_os = "macos")]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    let service = keychain_service(name, None);
    if let Some((generation, count)) = keychain_find(&service)
        .as_deref()
        .and_then(keychain_manifest)
    {
        keychain_delete_pieces(name, &generation, count);
    }
    keychain_delete_service(&service);
    delete_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    if secret_service_available()
        && let Ok(mut child) = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                &format!("Noyce {name}"),
                "service",
                KEYSTORE_ID,
                "account",
                name,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(value.as_bytes());
        }
        if let Ok(status) = child.wait()
            && status.success()
        {
            return Ok(());
        }
    }
    save_file_secret_at(&file_secret_path_in(&noyce_home(), name), value)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    use std::process::Command;
    if secret_service_available()
        && let Ok(output) = Command::new("secret-tool")
            .args(["lookup", "service", KEYSTORE_ID, "account", name])
            .output()
        && output.status.success()
        && !output.stdout.is_empty()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        return Ok(Some(text));
    }
    load_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    use std::process::Command;
    if secret_service_available() {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", KEYSTORE_ID, "account", name])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    delete_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_secret_names() {
        assert!(save_secret("", "val").is_err());
        assert!(save_secret("../escape", "val").is_err());
        assert!(save_secret("bad name", "val").is_err());
        assert!(load_secret("a/b").is_err());
        assert!(delete_secret("a;b").is_err());
    }

    /// A secret of any length and any bytes goes into the Keychain as printable hex pieces, each
    /// on one `security -i` line, with the manifest last, and reads back as saved.
    #[test]
    fn keychain_secrets_of_any_length_go_in_as_pieces_and_read_back() {
        let name = "a".repeat(64);
        for value in [
            String::new(),
            "tok-1".to_owned(),
            "a\" -w x\\\n'b c".to_owned(),
            // An Atlassian OAuth token set is well over the 2,000 bytes one line could hold.
            format!(
                "{{\"access_token\":\"{}\",\"refresh_token\":\"r\u{e9}\"}}",
                "x".repeat(9000)
            ),
        ] {
            let lines = keychain_save_lines(&name, &value, "18c0ffee");
            let (manifest, pieces) = lines.split_last().expect("manifest");
            for line in &lines {
                assert!(line.len() <= 4095, "one stdin line each");
                assert_eq!(line.matches('\n').count(), 1);
                assert!(line.ends_with('\n'));
            }
            assert!(manifest.starts_with(&format!("add-generic-password -U -s com.gnomcode.{name} -a gnomcode -w noyce-pieces-v1:18c0ffee:")));
            let text = manifest.trim_end().rsplit(" -w ").next().expect("text");
            assert_eq!(
                keychain_manifest(text),
                Some(("18c0ffee".to_owned(), pieces.len()))
            );
            let read: Vec<Option<String>> = pieces
                .iter()
                .enumerate()
                .map(|(index, line)| {
                    assert!(line.contains(&format!(" -s com.gnomcode.{name}.18c0ffee.{index} ")));
                    let piece = line.trim_end().rsplit(" -w ").next().map(str::to_owned);
                    assert!(
                        piece
                            .as_deref()
                            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
                    );
                    piece
                })
                .collect();
            assert_eq!(keychain_assemble(&read).expect("read back"), value);
            if !value.is_empty() {
                assert!(!lines.concat().contains(&value), "never as plain text");
            }
        }
        assert!(keychain_save_lines("big", &"x".repeat(9000), "g").len() > 3);
    }

    #[test]
    fn a_missing_or_damaged_piece_fails_the_whole_read() {
        assert!(keychain_assemble(&[Some("7b".into()), None]).is_err());
        assert!(keychain_assemble(&[Some("7".into())]).is_err());
        assert!(keychain_assemble(&[Some("zz".into())]).is_err());
        assert!(
            keychain_assemble(&[Some("ff".into())]).is_err(),
            "not UTF-8"
        );
        // A whole secret saved by an earlier version is no manifest.
        assert_eq!(keychain_manifest("tok-1"), None);
        assert_eq!(keychain_manifest("noyce-pieces-v1:../x:2"), None);
        assert_eq!(keychain_manifest("noyce-pieces-v1:g:x"), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_dpapi_roundtrip_never_stores_plaintext() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = secret_file_path_in(dir.path(), "slack_test_token");

        let secret = "xoxb-test-secret-1234567890";
        save_secret_at(&path, secret).expect("save");
        let raw = std::fs::read_to_string(&path).expect("raw");
        assert!(
            !raw.contains(secret),
            "secret must never be stored in plaintext"
        );

        let loaded = load_secret_at(&path).expect("load");
        assert_eq!(loaded.as_deref(), Some(secret));

        delete_secret_at(&path).expect("delete");
        assert_eq!(load_secret_at(&path).expect("after delete"), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn secret_service_is_only_used_when_secret_tool_is_installed() {
        assert!(!secret_service_available() || crate::executables::on_path("secret-tool"));
    }

    #[test]
    fn private_file_secret_roundtrip_and_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_secret_path_in(dir.path(), "linear_test_key");
        save_file_secret_at(&path, "lin-secret-xyz").expect("save");
        assert_eq!(
            load_file_secret_at(&path).expect("load").as_deref(),
            Some("lin-secret-xyz")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let mut perms = std::fs::metadata(&path).expect("meta").permissions();
            perms.set_mode(0o644);
            std::fs::set_permissions(&path, perms).expect("chmod 644");
            assert!(load_file_secret_at(&path).is_err());
        }
        delete_file_secret_at(&path).expect("delete");
        assert_eq!(load_file_secret_at(&path).expect("deleted"), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_headless_fallback_roundtrips_0600_secret_without_dbus() {
        if std::env::var_os("NOYCE_TEST_HEADLESS_SECRET").is_some() {
            save_secret("headless_ci_key", "tok-abc-123").expect("save");
            assert_eq!(
                load_secret("headless_ci_key").expect("load").as_deref(),
                Some("tok-abc-123")
            );
            assert_eq!(secret_backend_label(), "Headless file store (0600)");
            delete_secret("headless_ci_key").expect("delete");
            assert_eq!(load_secret("headless_ci_key").expect("deleted"), None);
            return;
        }
        let home = tempfile::tempdir().expect("tempdir");
        let out = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "secrets::tests::linux_headless_fallback_roundtrips_0600_secret_without_dbus",
            ])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("NOYCE_HOME", home.path())
            .env("NOYCE_HEADLESS", "1")
            .env("NOYCE_TEST_HEADLESS_SECRET", "1")
            .output()
            .expect("spawn");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}
