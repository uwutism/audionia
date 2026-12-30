pub mod netdiag;
pub mod protocol;

#[cfg(feature = "client")]
pub mod client;

#[cfg(feature = "server")]
pub mod pairing;

#[cfg(feature = "server")]
pub mod server;

pub use netdiag::{
    is_tailscale_endpoint, lan_ipv4, normalize_http_server_url, tailscale_backend_state,
    tailscale_ipv4, DEFAULT_SYNC_PORT,
};
pub use protocol::*;

#[cfg(feature = "client")]
pub use client::{AudioniaRemoteClient, RemoteClientError};

#[cfg(feature = "server")]
pub use pairing::{PairingError, PairingStore};

#[cfg(feature = "server")]
pub use server::EmbeddedTailscaleServer;
