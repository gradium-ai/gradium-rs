//! The ways to create a client.

use anyhow::Result;
use clap::Parser;
use gradium::{ApiKey, Client, Location, WorkloadIdentity};
use std::path::PathBuf;

#[derive(Parser, Debug)]
struct Args {
    /// An API key. Without it, the credentials come from the environment.
    #[arg(long)]
    api_key: Option<ApiKey>,

    /// The ID of an identity provider, to authenticate as a workload instead.
    #[arg(long, requires = "identity_token_file", conflicts_with = "api_key")]
    provider_id: Option<String>,

    /// The file where the platform keeps the identity token of the workload.
    #[arg(long, requires = "provider_id")]
    identity_token_file: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = if let Some(api_key) = args.api_key {
        Client::from_location(api_key, Location::EU)
    } else if let (Some(provider_id), Some(path)) = (args.provider_id, args.identity_token_file) {
        // The client gets short-lived access tokens, and renews them.
        Client::from_location(WorkloadIdentity::from_file(provider_id, path), Location::EU)
    } else {
        // `GRADIUM_API_KEY`, or else the workload identity of `GRADIUM_PROVIDER_UID`.
        Client::from_env(None, None)?
    };

    println!("{} credits left", client.credits().await?.remaining_credits);
    Ok(())
}
