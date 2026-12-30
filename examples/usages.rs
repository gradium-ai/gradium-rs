//! Shows the credits left and what was consumed.

use anyhow::Result;
use clap::Parser;
use gradium::{ApiKey, Client, client::BaseUrl};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    api_key: Option<ApiKey>,

    #[arg(long)]
    base_url: Option<BaseUrl>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let client = Client::from_env(args.base_url, args.api_key.map(Into::into))?;
    let credits = client.credits().await?;
    println!("Credits: {:?}", credits);
    let usage = client.usage_summary().await?;
    println!("Usage: {:?}", usage);
    Ok(())
}
