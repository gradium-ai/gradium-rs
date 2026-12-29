//! Speaks several texts at once over a single connection.

use anyhow::{Context, Result};
use clap::Parser;
use gradium::{
    ApiKey, Client,
    api::{AudioFormat, ClientReqId, TtsResponse, TtsSetup},
    client::BaseUrl,
};
use std::collections::{HashMap, HashSet};

#[derive(Parser, Debug)]
struct Args {
    #[arg(long)]
    api_key: Option<ApiKey>,

    #[arg(long)]
    base_url: Option<BaseUrl>,

    #[arg(long)]
    out_prefix: Option<String>,
}

fn name(client_req_id: &Option<ClientReqId>) -> &str {
    client_req_id.as_ref().map_or("unknown", ClientReqId::as_str)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let out_prefix = args.out_prefix.unwrap_or_else(|| "multiplex_out".to_string());

    let client = Client::from_env(args.base_url, args.api_key.map(Into::into))?;

    let texts = vec![
        ("req-01", "Hello, this is the first request."),
        ("req-02", "And this is the second request, sent over the same connection."),
    ];
    let mut pending: HashSet<ClientReqId> = texts.iter().map(|(id, _)| (*id).into()).collect();

    let stream = client.tts_multiplex().await?;
    let (mut tx, mut rx) = stream.split();

    // Sender task: for each text, send Setup + Text + EOS with a unique client_req_id.
    let sender = tokio::spawn(async move {
        for (req_id, text) in &texts {
            let setup = TtsSetup::builder()
                .voice_id("Bla6SbVMczYnOhfK")
                .output_format(AudioFormat::Wav)
                .client_req_id(*req_id)
                .close_ws_on_eos(false)
                .build();
            tx.send_setup(setup).await?;
            tx.send_text(*text, *req_id).await?;
            tx.send_eos(*req_id).await?;
        }
        Ok::<(), anyhow::Error>(())
    });

    // Receiver task: collect audio by client_req_id, stop once every request has
    // ended or failed. A request that fails may get no EndOfStream.
    let receiver = tokio::spawn(async move {
        let mut audio_map: HashMap<ClientReqId, Vec<Vec<u8>>> = HashMap::new();
        let mut failed = 0usize;

        while !pending.is_empty() {
            let msg = rx.next_message().await?.context("connection closed before the end")?;
            match msg {
                TtsResponse::Unknown => {}
                TtsResponse::Log(log) => println!("{}: {}", log.level, log.message),
                TtsResponse::Ready(ready) => {
                    let id = name(&ready.client_req_id);
                    println!("[{id}] ready, request_id={}", ready.request_id);
                }
                TtsResponse::Audio(audio) => {
                    let id = audio.client_req_id.clone().unwrap_or_default();
                    let raw = audio.raw_audio()?;
                    audio_map.entry(id).or_default().push(raw);
                }
                TtsResponse::Text(text) => {
                    let id = name(&text.client_req_id);
                    println!("[{id}] text: {}", text.text);
                }
                TtsResponse::EndOfStream(end) => {
                    let id = name(&end.client_req_id);
                    println!("[{id}] end of stream");
                    pending.remove(end.client_req_id.as_ref().context("an end without an ID")?);
                }
                TtsResponse::Error(error) => {
                    // Without an ID, the error is about the whole connection.
                    let Some(id) = &error.client_req_id else {
                        anyhow::bail!("error {:?}: {}", error.code, error.message);
                    };
                    eprintln!("[{id}] error {:?}: {}", error.code, error.message);
                    if pending.remove(id) {
                        audio_map.remove(id);
                        failed += 1;
                    }
                }
                TtsResponse::Flushed(flushed) => {
                    println!("[{}] flushed", name(&flushed.client_req_id))
                }
                TtsResponse::NeedMoreText(need) => {
                    println!("[{}] need more text", name(&need.client_req_id));
                }
            }
        }
        Ok::<_, anyhow::Error>((audio_map, failed))
    });

    sender.await??;
    let (audio_map, failed) = receiver.await??;

    for (req_id, chunks) in &audio_map {
        let data: Vec<u8> = chunks.concat();
        let filename = format!("{out_prefix}_{req_id}.wav");
        tokio::fs::write(&filename, &data).await?;
        println!("Wrote {} bytes to {filename}", data.len());
    }

    anyhow::ensure!(failed == 0, "{failed} requests failed");
    Ok(())
}
