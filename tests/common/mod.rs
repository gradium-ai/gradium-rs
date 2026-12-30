use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub type Server<T> = tokio::task::JoinHandle<anyhow::Result<T>>;

/// Answers one HTTP request after another with `answers`, and returns the requests.
///
/// The first item is the base URL to give the client.
#[allow(dead_code, reason = "Each test file compiles its own copy of this module")]
pub async fn serve(
    answers: Vec<(&'static str, String)>,
) -> anyhow::Result<(String, Server<Vec<String>>)> {
    let count = answers.len();
    let mut answers = answers.into_iter();
    serve_with(count, move |_| answers.next().unwrap()).await
}

/// Like `serve`, for `count` requests whose answers depend on them.
pub async fn serve_with(
    count: usize,
    mut answer_to: impl FnMut(&str) -> (&'static str, String) + Send + 'static,
) -> anyhow::Result<(String, Server<Vec<String>>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base_url = format!("http://{}/api", listener.local_addr()?);
    let answer = async move {
        let mut requests = Vec::new();
        for _ in 0..count {
            let (mut socket, _) = listener.accept().await?;
            let request = read(&mut socket).await?;
            write(&mut socket, answer_to(&request)).await?;
            requests.push(request);
        }
        Ok(requests)
    };
    // A client that sends too few requests must fail the test, not hang it.
    let server = tokio::spawn(async move {
        tokio::time::timeout(std::time::Duration::from_secs(20), answer).await?
    });
    Ok((base_url, server))
}

/// Answers the HTTP request of a connection.
#[allow(dead_code, reason = "Each test file compiles its own copy of this module")]
pub async fn answer(socket: &mut TcpStream, answer: (&str, String)) -> anyhow::Result<()> {
    read(socket).await?;
    write(socket, answer).await
}

#[allow(dead_code, reason = "Each test file compiles its own copy of this module")]
pub async fn read(socket: &mut TcpStream) -> anyhow::Result<String> {
    let mut request = Vec::new();
    loop {
        let read = socket.read_buf(&mut request).await?;
        let text = String::from_utf8_lossy(&request);
        if let Some((head, sent)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map_or(0, |length| length.parse().unwrap());
            if sent.len() >= length {
                break;
            }
        }
        anyhow::ensure!(read > 0, "incomplete request: {text}");
    }
    Ok(String::from_utf8(request)?)
}

async fn write(socket: &mut TcpStream, (status, body): (&str, String)) -> anyhow::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    Ok(socket.write_all(response.as_bytes()).await?)
}

/// An answer to `Client::credits`.
#[allow(dead_code, reason = "Each test file compiles its own copy of this module")]
pub fn credits() -> (&'static str, String) {
    let body = serde_json::json!({
        "remaining_credits": 10, "allocated_credits": 100, "billing_period": "monthly"
    });
    ("200 OK", body.to_string())
}
