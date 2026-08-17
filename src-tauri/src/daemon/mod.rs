pub mod protocol;
#[cfg(unix)]
pub mod service;
pub mod sessions;

#[cfg(unix)]
pub mod unix;

#[cfg(unix)]
pub use unix::{DaemonClient, run_server};

pub fn default_data_dir() -> std::io::Result<std::path::PathBuf> {
    dirs::data_dir()
        .map(|path| path.join("local.orq.desktop"))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "user data directory unavailable",
            )
        })
}

pub fn run_default() -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        return run_server(&default_data_dir()?);
    }
    #[cfg(not(unix))]
    anyhow::bail!("PTY daemon transport is not implemented on this platform yet")
}

pub fn ping_default() -> anyhow::Result<serde_json::Value> {
    #[cfg(unix)]
    {
        let mut client = DaemonClient::connect(&default_data_dir()?)?;
        return Ok(client.request(protocol::Command::Ping)?);
    }
    #[cfg(not(unix))]
    anyhow::bail!("PTY daemon transport is not implemented on this platform yet")
}

pub fn shutdown_default(kill_agents: bool) -> anyhow::Result<serde_json::Value> {
    #[cfg(unix)]
    {
        let mut client = DaemonClient::connect(&default_data_dir()?)?;
        return Ok(client.request(protocol::Command::Shutdown { kill_agents })?);
    }
    #[cfg(not(unix))]
    anyhow::bail!("PTY daemon transport is not implemented on this platform yet")
}
