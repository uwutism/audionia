//! Best-effort Tailscale and LAN network diagnostics for Audionia Sync.
//! Failures never block startup.

use std::net::{IpAddr, UdpSocket};
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Default HTTP port for Audionia Sync (kept separate from Harmonia's 8085).
pub const DEFAULT_SYNC_PORT: u16 = 8095;

fn run_output(bin: &str, args: &[&str]) -> Option<std::process::Output> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().ok()
}

fn tailscale_bin() -> Option<PathBuf> {
    static BIN: OnceLock<Option<PathBuf>> = OnceLock::new();
    BIN.get_or_init(|| {
        if run_output("tailscale", &["--version"]).is_some() {
            return Some(PathBuf::from("tailscale"));
        }
        #[cfg(target_os = "windows")]
        {
            let install = PathBuf::from(r"C:\Program Files\Tailscale\tailscale.exe");
            if install.exists() {
                return Some(install);
            }
        }
        None
    })
    .clone()
}

/// Returns the active Tailscale IPv4 address if Tailscale is installed and connected.
pub fn tailscale_ipv4() -> Option<String> {
    let bin = tailscale_bin()?;
    let out = run_output(&bin.to_string_lossy(), &["ip", "-4"])?;
    if !out.status.success() {
        return None;
    }
    let ip = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?
        .to_string();
    Some(ip)
}

/// Returns the Tailscale daemon `BackendState` (e.g. `"Running"`, `"OnLine"`, `"Stopped"`).
pub fn tailscale_backend_state() -> Option<String> {
    let bin = tailscale_bin()?;
    let out = run_output(&bin.to_string_lossy(), &["status", "--json"])?;
    let v: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).ok()?;
    v.get("BackendState")
        .and_then(|s| s.as_str())
        .map(str::to_string)
}

/// Returns the primary local non-loopback, non-link-local IPv4 address via an instant UDP route probe.
pub fn lan_ipv4() -> Vec<String> {
    let mut out = Vec::new();
    for target in ["1.1.1.1:80", "192.0.2.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    if let IpAddr::V4(v4) = addr.ip() {
                        if !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified() {
                            let s = v4.to_string();
                            if !out.contains(&s) {
                                out.push(s);
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    out
}

/// Normalizes user-entered server addresses into canonical `http://host:port`.
/// Rejects `https://` and `wss://` explicitly without silent downgrade.
/// When no scheme and no explicit port are supplied, defaults to `DEFAULT_SYNC_PORT` (8095).
pub fn normalize_http_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("server URL is empty".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("wss://") {
        return Err("HTTPS/WSS is not supported without verified TLS; use http://".to_string());
    }

    let candidate = if let Some(scheme_pos) = trimmed.find("://") {
        let scheme = &trimmed[..scheme_pos];
        if !scheme.eq_ignore_ascii_case("http") {
            return Err(format!("unsupported URL scheme '{scheme}'; use http://"));
        }
        trimmed.to_string()
    } else {
        let host_part = trimmed.split('/').next().unwrap_or(trimmed);
        let with_scheme = format!("http://{trimmed}");
        let parsed = url::Url::parse(&with_scheme).map_err(|e| format!("{trimmed}: {e}"))?;
        if parsed.port().is_none() && !host_part.contains(':') {
            format!("http://{host_part}:{DEFAULT_SYNC_PORT}")
        } else {
            with_scheme
        }
    };

    let parsed = url::Url::parse(&candidate).map_err(|e| format!("{trimmed}: {e}"))?;
    if parsed.scheme() != "http" {
        return Err(format!(
            "unsupported URL scheme '{}'; use http://",
            parsed.scheme()
        ));
    }
    if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
        return Err("server URL has no host".to_string());
    }
    Ok(candidate.trim_end_matches('/').to_string())
}

/// Returns `true` when `url` points to Tailscale CGNAT IPv4 (`100.64.0.0/10`),
/// Tailscale IPv6 ULA (`fd7a:115c:a1e0::/48`), or MagicDNS `.ts.net` host.
pub fn is_tailscale_endpoint(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if h.ends_with(".ts.net") {
        return true;
    }
    match h.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            let [a, b, _, _] = v4.octets();
            a == 100 && (b & 0xC0) == 64
        }
        Ok(IpAddr::V6(v6)) => {
            let seg = v6.segments();
            seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
        }
        Err(_) => false,
    }
}
