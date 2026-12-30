mod common;

use common::{Server, credits, serve, serve_with};
use gradium::{Client, Location, WorkloadIdentity};
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

fn issued(access_token: &str, expires_in: u32) -> (&'static str, String) {
    let body = json!({
        "access_token": access_token, "expires_in": expires_in, "token_type": "Bearer",
        "issued_token_type": "urn:ietf:params:oauth:token-type:access_token"
    });
    ("200 OK", body.to_string())
}

fn refused(status: &'static str, error: &str) -> (&'static str, String) {
    (status, json!({"error": error, "error_description": "Some reason"}).to_string())
}

/// A client whose identity tokens are `jwt-1`, `jwt-2`, and so on.
async fn client(
    answers: Vec<(&'static str, String)>,
) -> anyhow::Result<(Client, Server<Vec<String>>)> {
    let (base_url, server) = serve(answers).await?;
    Ok((client_of(&base_url)?, server))
}

/// Like `client`, for `count` requests of which only the exchanges get `answers`. A renewal
/// runs beside the other requests, in any order.
async fn client_with_exchanges(
    count: usize,
    answers: Vec<(&'static str, String)>,
) -> anyhow::Result<(Client, Server<Vec<String>>)> {
    let mut answers = answers.into_iter();
    let (base_url, server) = serve_with(count, move |request| {
        if request.starts_with("POST") { answers.next().unwrap() } else { credits() }
    })
    .await?;
    Ok((client_of(&base_url)?, server))
}

/// Its identity tokens are `jwt-1`, `jwt-2`, and so on.
fn identity() -> WorkloadIdentity {
    let count = Arc::new(AtomicUsize::new(0));
    WorkloadIdentity::from_fn("provider", move || {
        let number = count.fetch_add(1, Ordering::Relaxed) + 1;
        async move { Ok(format!("jwt-{number}").into()) }
    })
}

fn client_of(base_url: &str) -> gradium::Result<Client> {
    Client::from_location(identity(), Location::Default).with_base_url(base_url)
}

/// For each request, the identity token it exchanges or the access token it carries.
fn tokens(requests: &[String]) -> Vec<&str> {
    requests
        .iter()
        .map(|request| {
            let (head, body) = request.split_once("\r\n\r\n").unwrap();
            assert!(!head.contains("x-api-key"), "{head}");
            if head.starts_with("POST /api/oauth/token HTTP/1.1") {
                assert!(!head.contains("authorization"), "{head}");
                body.rsplit_once("subject_token=").unwrap().1
            } else {
                head.split_once("authorization: Bearer ").unwrap().1.lines().next().unwrap()
            }
        })
        .collect()
}

#[tokio::test]
async fn exchanges_the_token_of_a_file() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("gradium-identity-{}", std::process::id()));
    tokio::fs::write(&path, "header.payload+/=\n").await?;
    let (base_url, server) = serve(vec![issued("access", 3600), credits()]).await?;
    let identity = WorkloadIdentity::from_file("provider id", &path);
    let result = Client::from_location(identity, Location::Default)
        .with_base_url(&base_url)?
        .credits()
        .await;
    tokio::fs::remove_file(&path).await?;
    result?;

    let requests = server.await??;
    let (head, body) = requests[0].split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /api/oauth/token HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("content-type: application/x-www-form-urlencoded"), "{head}");
    assert_eq!(
        body,
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Atoken-exchange\
         &subject_token_type=urn%3Aietf%3Aparams%3Aoauth%3Atoken-type%3Ajwt\
         &provider_uid=provider+id&subject_token=header.payload%2B%2F%3D"
    );
    assert!(requests[1].contains("authorization: Bearer access\r\n"));
    Ok(())
}

#[tokio::test]
async fn clones_share_one_exchange() -> anyhow::Result<()> {
    let (client, server) =
        client(vec![issued("access", 3600), credits(), credits(), credits()]).await?;
    let clone = client.clone();
    let (first, second) = tokio::join!(client.credits(), clone.credits());
    first?;
    second?;
    client.credits().await?;
    assert_eq!(tokens(&server.await??), ["jwt-1", "access", "access", "access"]);
    Ok(())
}

/// A lifetime in seconds, and a wait past its half, when renewals start.
const LIFETIME: u32 = 4;
const UNTIL_RENEWAL: Duration = Duration::from_millis(2100);
/// Enough for a renewal in the background.
const RENEWAL: Duration = Duration::from_millis(500);

fn sorted(mut tokens: Vec<&str>) -> Vec<&str> {
    tokens.sort();
    tokens
}

#[tokio::test]
async fn renews_with_a_new_identity_token_before_expiry() -> anyhow::Result<()> {
    let (client, server) =
        client_with_exchanges(5, vec![issued("first", LIFETIME), issued("second", 3600)]).await?;
    client.credits().await?;
    tokio::time::sleep(UNTIL_RENEWAL).await;
    client.credits().await?;
    tokio::time::sleep(RENEWAL).await;
    client.credits().await?;
    let requests = server.await??;
    assert_eq!(tokens(&requests)[4], "second");
    assert_eq!(sorted(tokens(&requests)), ["first", "first", "jwt-1", "jwt-2", "second"]);
    Ok(())
}

#[tokio::test]
async fn keeps_a_valid_token_when_the_renewal_fails() -> anyhow::Result<()> {
    let unavailable = || refused("503 Service Unavailable", "temporarily_unavailable");
    let exchanges = vec![issued("first", LIFETIME), unavailable(), unavailable()];
    let (client, server) = client_with_exchanges(6, exchanges).await?;
    client.credits().await?;
    tokio::time::sleep(UNTIL_RENEWAL).await;
    client.credits().await?;
    tokio::time::sleep(RENEWAL).await;
    // Too soon after the failure to try again.
    client.credits().await?;
    tokio::time::sleep(UNTIL_RENEWAL).await;
    assert!(client.credits().await.is_err(), "The first token has expired");
    let requests = server.await??;
    assert_eq!(tokens(&requests)[5], "jwt-3");
    assert_eq!(sorted(tokens(&requests)), ["first", "first", "first", "jwt-1", "jwt-2", "jwt-3"]);
    Ok(())
}

#[tokio::test]
async fn a_slow_renewal_does_not_delay_requests() -> anyhow::Result<()> {
    let (base_url, server) =
        serve(vec![issued("first", LIFETIME), credits(), credits(), credits()]).await?;
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let identity = WorkloadIdentity::from_fn("provider", move || {
        let number = calls.fetch_add(1, Ordering::Relaxed) + 1;
        async move {
            if number > 1 {
                std::future::pending::<()>().await;
            }
            Ok(format!("jwt-{number}").into())
        }
    });
    let client = Client::from_location(identity, Location::Default).with_base_url(&base_url)?;
    client.credits().await?;
    tokio::time::sleep(UNTIL_RENEWAL).await;
    client.credits().await?;
    client.credits().await?;
    assert_eq!(count.load(Ordering::Relaxed), 2, "One renewal has started");
    assert_eq!(tokens(&server.await??), ["jwt-1", "first", "first", "first"]);
    Ok(())
}

#[tokio::test]
async fn an_exchange_outlives_the_request_that_started_it() -> anyhow::Result<()> {
    let (base_url, server) = serve(vec![issued("access", 3600), credits()]).await?;
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let identity = WorkloadIdentity::from_fn("provider", move || {
        calls.fetch_add(1, Ordering::Relaxed);
        async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            Ok("jwt".into())
        }
    });
    let client = Client::from_location(identity, Location::Default).with_base_url(&base_url)?;
    let cancelled = tokio::time::timeout(Duration::from_millis(100), client.credits()).await;
    assert!(cancelled.is_err());
    client.credits().await?;
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert_eq!(tokens(&server.await??), ["jwt", "access"]);
    Ok(())
}

#[tokio::test]
async fn requests_that_wait_share_a_failure() -> anyhow::Result<()> {
    let (client, server) = client(vec![
        refused("400 Bad Request", "invalid_grant"),
        issued("access", 3600),
        credits(),
    ])
    .await?;
    let (first, second) = tokio::join!(client.credits(), client.credits());
    assert_eq!(first.unwrap_err().to_string(), second.unwrap_err().to_string());
    // A later request tries again.
    client.credits().await?;
    assert_eq!(tokens(&server.await??), ["jwt-1", "jwt-2", "access"]);
    Ok(())
}

#[tokio::test]
async fn each_deployment_has_its_own_token() -> anyhow::Result<()> {
    let (client, server) = client(vec![issued("first", 3600), credits(), credits()]).await?;
    let (other_url, other_server) = serve(vec![issued("other", 3600), credits()]).await?;
    client.credits().await?;
    client.clone().with_base_url(&other_url)?.credits().await?;
    client.credits().await?;
    assert_eq!(tokens(&server.await??), ["jwt-1", "first", "first"]);
    assert_eq!(tokens(&other_server.await??), ["jwt-2", "other"]);
    Ok(())
}

#[tokio::test]
async fn refusals_say_why_without_the_identity_token() -> anyhow::Result<()> {
    for (answer, expected) in [
        (
            refused("400 Bad Request", "invalid_grant"),
            "400 Bad Request: Some reason (invalid_grant)",
        ),
        (
            ("400 Bad Request", json!({"error": "invalid_grant"}).to_string()),
            "400 Bad Request: invalid_grant",
        ),
        (("502 Bad Gateway", "<html>".to_string()), "502 Bad Gateway"),
        // Following a redirect would hand the identity token to another host.
        (
            ("307 Temporary Redirect\r\nlocation: /elsewhere", String::new()),
            "307 Temporary Redirect",
        ),
    ] {
        let (client, server) = client(vec![answer]).await?;
        let error = format!("{:#}", client.credits().await.unwrap_err());
        assert_eq!(error, format!("the token exchange failed with {expected}"));
        assert_eq!(server.await??.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn a_missing_identity_token_is_an_error() {
    let missing = WorkloadIdentity::from_file("provider", "/nonexistent/token");
    let error = Client::from_location(missing, Location::Default).credits().await.unwrap_err();
    assert!(format!("{error:#}").contains("/nonexistent/token"), "{error:#}");
    let empty = WorkloadIdentity::from_fn("provider", || async { Ok("".into()) });
    let error = Client::from_location(empty, Location::Default).credits().await.unwrap_err();
    assert_eq!(error.to_string(), "the identity token is empty");
}

#[tokio::test]
async fn the_renewal_margin_can_be_changed() -> anyhow::Result<()> {
    let (client, server) = client(vec![issued("first", LIFETIME), credits(), credits()]).await?;
    let client = client.with_workload_identity(identity().with_renewal_margin(Duration::ZERO));
    client.credits().await?;
    // By default, this would renew the token.
    tokio::time::sleep(UNTIL_RENEWAL).await;
    client.credits().await?;
    assert_eq!(tokens(&server.await??), ["jwt-1", "first", "first"]);
    Ok(())
}

#[tokio::test]
async fn the_retry_delay_can_be_changed() -> anyhow::Result<()> {
    // The longest delay must not overflow.
    for (retry_delay, last) in [(Duration::ZERO, "second"), (Duration::MAX, "first")] {
        let unavailable = refused("503 Service Unavailable", "temporarily_unavailable");
        let exchanges = vec![issued("first", LIFETIME), unavailable, issued("second", 3600)];
        let count = if last == "second" { 7 } else { 6 };
        let (client, server) = client_with_exchanges(count, exchanges).await?;
        let client = client.with_workload_identity(identity().with_retry_delay(retry_delay));
        client.credits().await?;
        tokio::time::sleep(UNTIL_RENEWAL).await;
        for _ in 0..3 {
            client.credits().await?;
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let requests = server.await??;
        assert_eq!(tokens(&requests).last(), Some(&last), "{retry_delay:?}");
    }
    Ok(())
}

#[tokio::test]
async fn the_exchange_timeout_can_be_changed() {
    let identity = WorkloadIdentity::from_fn("provider", std::future::pending)
        .with_exchange_timeout(Duration::from_millis(50));
    let client = Client::from_location(identity, Location::Default);
    let error = tokio::time::timeout(Duration::from_secs(5), client.credits()).await;
    assert_eq!(error.unwrap().unwrap_err().to_string(), "the token exchange timed out");
}
