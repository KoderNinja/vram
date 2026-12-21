//! Local API authentication.
//!
//! A 256-bit random bearer token is stored in `<data_dir>/api-token` with
//! mode 0600, so only the daemon's user (and root) can read it. Every API
//! request must present it. Requests whose `Host` header is not a loopback
//! name are rejected to defeat DNS-rebinding attacks from web pages.

use std::path::{Path, PathBuf};

pub const TOKEN_FILE: &str = "api-token";

pub fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(TOKEN_FILE)
}

fn generate() -> std::io::Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn valid_format(t: &str) -> bool {
    t.len() == 64 && t.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Load the existing token if it is well-formed and private; otherwise create a new one.
pub fn load_or_create(data_dir: &Path) -> std::io::Result<String> {
    std::fs::create_dir_all(data_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(data_dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let p = token_path(data_dir);
    if let Ok(s) = std::fs::read_to_string(&p) {
        let t = s.trim();
        #[cfg(unix)]
        let private = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&p)?.permissions().mode() & 0o077 == 0
        };
        #[cfg(not(unix))]
        let private = true;
        if valid_format(t) && private {
            return Ok(t.to_string());
        }
        tracing::warn!(path = %p.display(), "existing API token malformed or not private; regenerating");
    }
    let t = generate()?;
    crate::config::write_private(&p, t.as_bytes())?;
    Ok(t)
}

/// Constant-time comparison.
pub fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Accepts `localhost`, `127.0.0.1`, `[::1]`, optionally with a port.
pub fn host_is_loopback(host: &str) -> bool {
    let h = host.trim();
    let name = if let Some(rest) = h.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inner, tail)) if tail.is_empty() || tail.starts_with(':') => inner,
            _ => return false,
        }
    } else {
        h.rsplit_once(':')
            .map(|(n, p)| {
                if p.chars().all(|c| c.is_ascii_digit()) {
                    n
                } else {
                    h
                }
            })
            .unwrap_or(h)
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_lifecycle() {
        let d = tempfile::tempdir().unwrap();
        let t1 = load_or_create(d.path()).unwrap();
        assert!(valid_format(&t1));
        assert_eq!(load_or_create(d.path()).unwrap(), t1, "persisted");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = token_path(d.path());
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            let t2 = load_or_create(d.path()).unwrap();
            assert_ne!(t1, t2, "world-readable token must be rotated");
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn eq() {
        assert!(token_eq("abc", "abc"));
        assert!(!token_eq("abc", "abd"));
        assert!(!token_eq("abc", "abcd"));
    }

    #[test]
    fn hosts() {
        for ok in [
            "localhost",
            "localhost:7878",
            "127.0.0.1:1",
            "[::1]:7878",
            "[::1]",
            "LOCALHOST",
        ] {
            assert!(host_is_loopback(ok), "{ok}");
        }
        for bad in [
            "evil.com",
            "127.0.0.1.evil.com",
            "localhost.evil.com:80",
            "[::2]:1",
            "",
            "10.0.0.1:7878",
            "[::1]x",
        ] {
            assert!(!host_is_loopback(bad), "{bad}");
        }
    }
}
