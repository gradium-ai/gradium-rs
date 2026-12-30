mod common;

use common::{credits, serve};
use gradium::{ApiKey, Client, Credentials, Location, WorkloadIdentity};
use serde_json::json;

const VARIABLES: [&str; 5] = [
    "GRADIUM_API_KEY",
    "GRADIUM_PROVIDER_UID",
    "GRADIUM_IDENTITY_TOKEN_FILE",
    "ACTIONS_ID_TOKEN_REQUEST_URL",
    "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
];

/// The argument, the environment, and the header expected.
type Case<'a> = (Option<Credentials>, &'a [(&'a str, &'a str)], &'a str);

/// Sets these variables, and unsets the other ones.
fn set(variables: &[(&str, &str)]) {
    // Safe: this file has a single test, so nothing else runs in its process.
    unsafe {
        VARIABLES.iter().for_each(|name| std::env::remove_var(name));
        variables.iter().for_each(|(name, value)| std::env::set_var(name, value));
    }
}

/// Alone in its file, so in its process: changing the environment is not thread-safe.
#[tokio::test]
async fn from_env_finds_the_credentials() -> anyhow::Result<()> {
    let key = ("GRADIUM_API_KEY", "key");
    let provider = ("GRADIUM_PROVIDER_UID", "provider");

    let cases: [Case; 4] = [
        (None, &[key], "x-api-key: key\r\n"),
        (None, &[key, provider], "x-api-key: key\r\n"),
        (Some(ApiKey::from("argument").into()), &[key], "x-api-key: argument\r\n"),
        (Some(ApiKey::from("argument").into()), &[], "x-api-key: argument\r\n"),
    ];
    for (argument, variables, expected) in cases {
        set(variables);
        let (base_url, server) = serve(vec![credits()]).await?;
        Client::from_env(Some(base_url.into()), argument)?.credits().await?;
        let request = &server.await??[0];
        assert!(request.contains(expected), "{request}");
    }

    let issued = || ("200 OK", json!({"access_token": "issued", "expires_in": 3600}).to_string());
    let path = std::env::temp_dir().join(format!("gradium-env-{}", std::process::id()));
    std::fs::write(&path, "from-file\n")?;
    set(&[
        ("GRADIUM_API_KEY", ""),
        provider,
        ("GRADIUM_IDENTITY_TOKEN_FILE", path.to_str().unwrap()),
    ]);
    let (base_url, server) = serve(vec![issued(), credits()]).await?;
    let result = Client::from_env(Some(base_url.into()), None)?.credits().await;
    std::fs::remove_file(&path)?;
    result?;
    let requests = server.await??;
    assert!(requests[0].ends_with("&provider_uid=provider&subject_token=from-file"));
    assert!(requests[1].contains("authorization: Bearer issued\r\n"));

    let github = ("200 OK", json!({"value": "from-github"}).to_string());
    let (base_url, server) = serve(vec![github, issued(), credits()]).await?;
    let url = format!("{base_url}/github?version=1");
    set(&[
        provider,
        ("ACTIONS_ID_TOKEN_REQUEST_URL", &url),
        ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "job"),
    ]);
    Client::from_env(Some(base_url.into()), None)?.credits().await?;
    let requests = server.await??;
    let expected = "GET /api/github?version=1&audience=https%3A%2F%2Fapi.gradium.ai HTTP/1.1\r\n";
    assert!(requests[0].starts_with(expected), "{}", requests[0]);
    assert!(requests[0].contains("authorization: Bearer job\r\n"));
    assert!(requests[1].ends_with("&provider_uid=provider&subject_token=from-github"));

    // Another audience than the default one.
    let github = ("200 OK", json!({"value": "from-github"}).to_string());
    let (base_url, server) = serve(vec![github, issued(), credits()]).await?;
    let url = format!("{base_url}/github?version=1");
    set(&[
        provider,
        ("ACTIONS_ID_TOKEN_REQUEST_URL", &url),
        ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "job"),
    ]);
    let identity = WorkloadIdentity::from_env()?.unwrap().with_audience("mine");
    Client::from_location(identity, Location::Default).with_base_url(base_url)?.credits().await?;
    let request = &server.await??[0];
    assert!(
        request.starts_with("GET /api/github?version=1&audience=mine HTTP/1.1\r\n"),
        "{request}"
    );

    for (variables, expected) in [
        (vec![], "GRADIUM_API_KEY"),
        (vec![("GRADIUM_PROVIDER_UID", "")], "GRADIUM_API_KEY"),
        (vec![provider], "GRADIUM_IDENTITY_TOKEN_FILE"),
    ] {
        set(&variables);
        let error = Client::from_env(Some("http://localhost".into()), None).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    Ok(())
}
