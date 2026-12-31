pub mod auto_record;
pub mod bulk;
pub mod gallery_dl;
pub mod image;
pub mod manager;
pub mod naming;
pub mod network;
pub mod rate_limit;
pub mod record;

pub use manager::DownloadManager;
pub use network::NetworkMonitor;
