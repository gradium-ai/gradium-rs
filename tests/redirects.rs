//! Redirects must not take the credentials to another server.

use std::time::Duration;

use gradium::{ApiKey, Client, Location};
use tokio::{io::AsyncWriteExt, net::TcpListener};

mod common;
use common::{credits, read, serve};

fn client(base_url: &str) -> gradium::Result<Client> {
    Client::from_location(ApiKey::from("key"), Location::Default).with_base_url(base_url)
}

/// Answers one request with `head`, and gives the base URL to use.
async fn answer_with(head: String) -> anyhow::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base_url = format!("http://{}/api", listener.local_addr()?);
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        read(&mut socket).await?;
        let answer = format!("HTTP/1.1 {head}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        socket.write_all(answer.as_bytes()).await?;
        anyhow::Ok(())
    });
    Ok(base_url)
}

#[tokio::test]
async fn a_redirect_to_another_server_is_an_error_and_is_not_followed() -> anyhow::Result<()> {
    for status in ["302 Found", "307 Temporary Redirect"] {
        // Another port is another origin.
        let other = TcpListener::bind("127.0.0.1:0").await?;
        let location = format!("http://{}/elsewhere", other.local_addr()?);
        let base_url = answer_with(format!("{status}\r\nlocation: {location}")).await?;

        let request = tokio::spawn({
            let client = client(&base_url)?;
            async move { client.delete_voice("abc").await }
        });
        let reached = tokio::time::timeout(Duration::from_millis(300), other.accept()).await;
        assert!(reached.is_err(), "{status}: the redirect was followed");

        let error = format!("{:#}", request.await?.unwrap_err());
        assert!(error.contains("redirect to another server"), "{error}");
    }
    Ok(())
}

#[tokio::test]
async fn a_redirect_within_the_server_is_followed() -> anyhow::Result<()> {
    let redirect = ("307 Temporary Redirect\r\nlocation: /api/moved", String::new());
    let (base_url, server) = serve(vec![redirect, credits()]).await?;

    client(&base_url)?.credits().await?;

    let requests = server.await??;
    assert!(requests[1].starts_with("GET /api/moved "), "{}", requests[1]);
    assert!(requests[1].contains("x-api-key: key"), "{}", requests[1]);
    Ok(())
}

#[tokio::test]
async fn an_answer_that_is_not_a_success_is_an_error() -> anyhow::Result<()> {
    // Without a `location`, there is nothing to follow.
    let base_url = answer_with("302 Found".to_string()).await?;
    let error = client(&base_url)?.delete_voice("abc").await.unwrap_err();
    assert!(error.to_string().contains("302"), "{error}");
    Ok(())
}
