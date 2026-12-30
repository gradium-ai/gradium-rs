# Gradium Rust Client

Async Rust client for the [Gradium Voice AI API](https://gradium.ai), with
text-to-speech (TTS), speech-to-text (STT/ASR), speech-to-speech (S2S), voices, watermark
checks, and credit and usage tracking.

## Installation

Add the client and an async runtime to your project:

```bash
cargo add gradium
cargo add tokio --features full
cargo add anyhow
cargo add serde_json
```

The default TLS backend is `native-tls`. To use Rustls instead:

```toml
[dependencies]
gradium = { version = "0.3.0", default-features = false, features = ["rustls"] }
```

## Authentication and configuration

Create an API key in your [Gradium account](https://gradium.ai) and set
`GRADIUM_API_KEY`. `Client::from_env(None, None)` reads that key and optionally
`GRADIUM_BASE_URL`. The default endpoint is `https://api.gradium.ai/api`.

```rust
use gradium::{ApiKey, Client, Location};

# fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let eu_client = Client::from_env(None, None)?.with_location(Location::EU);
let us_client = Client::from_location(ApiKey::from("your-api-key"), Location::US);
# Ok(())
# }
```

Without a key, `from_env` uses the workload identity that `GRADIUM_PROVIDER_UID` describes.

`Client::from_location()` and `Client::from_env()` accept any credentials: an `ApiKey`, a
`WorkloadIdentity` or a `TempToken`. On an existing client, use `with_api_key()`,
`with_workload_identity()` or `with_temp_token()`. The keys and tokens hide their
content from `Debug`, so they do not end up in logs by accident.

### Workload Identity Federation

A workload that runs on a cloud, on Kubernetes or in CI can authenticate with the identity
its platform gives it, so you have no API key to store. This is in private beta: once it is
enabled for your organization, connect the workload in
[Gradium Studio](https://studio.gradium.ai/platform/service-accounts) to get a provider ID.

The client exchanges the identity token of the platform for a short-lived access token,
and renews it before it expires. `from_env` does so when these variables are set:

- `GRADIUM_PROVIDER_UID`: the provider ID.
- `GRADIUM_IDENTITY_TOKEN_FILE`: the file where the platform keeps the identity token, such
  as a projected service account token of Kubernetes. Leave it out in a GitHub Actions job,
  which needs the `id-token: write` permission instead.

Or in code:

```rust
use gradium::{Client, Location, WorkloadIdentity};

let identity = WorkloadIdentity::from_file("provider-id", "/var/run/secrets/gradium/token");
let client = Client::from_location(identity, Location::Default);
```

`WorkloadIdentity::from_github_actions()` asks GitHub. On other platforms, use
`WorkloadIdentity::from_fn()` with a function that returns a fresh identity token.

To change the defaults, use `with_audience()` (for GitHub Actions),
`with_exchange_timeout()`, `with_renewal_margin()` or `with_retry_delay()`.

### Temporary tokens

An application on the device of a user must not hold your API key. Have your server generate
a temporary token for it. The token opens a single WebSocket, within 5 seconds.

```rust
use gradium::{Client, Location, api::TtsSetup};

# async fn example() -> anyhow::Result<()> {
// On your server.
let temporary = Client::from_env(None, None)?.generate_temp_token().await?;

// On the device.
let client = Client::from_location(temporary.token, Location::Default);
let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
let result = client.tts(setup, "Hello, world!").await?;
# Ok(())
# }
```

## Text-to-speech

Generate audio and save it to a file. Replace the voice ID with one from the
voice library or a custom voice you have created.

```rust
use gradium::{Client, api::{AudioFormat, TtsSetup}};

# fn example() {
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_env(None, None)?;
    let setup = TtsSetup::builder()
        .voice_id("Bla6SbVMczYnOhfK")
        .output_format(AudioFormat::Wav)
        .build();
    let result = client.tts(setup, "Hello, world!").await?;
    tokio::fs::write("output.wav", result.raw_data()).await?;
    println!("Request: {}", result.request_id());
    for piece in result.text_with_timestamps() {
        println!("{:.2} s: {}", piece.start_s, piece.text);
    }
    Ok(())
}
# }
```

### Streaming TTS

`tts_stream()` hands over the audio as it arrives. The text can be a string, or its pieces
as they come, such as the answer of a language model: see `TextInput::from_stream()`. The
server joins the pieces with a space, so split them on whitespace, never inside a word.

```rust
use gradium::{Client, api::{TextInput, TtsSetup}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let text: TextInput = ["Hello,", "world!"].into_iter().collect();
let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
let mut stream = client.tts_stream(setup, text).await?;
while let Some(chunk) = stream.next_audio().await? {
    println!("Received {} audio bytes", chunk.audio.len());
}
# Ok(())
# }
```

### Realtime TTS

To decide yourself when to send, use `tts_realtime()`. `send_eos()` signals that all text
has been submitted; keep reading until `next_message()` returns `None`. `split()` gives the
two directions to different tasks.

```rust
use gradium::{Client, api::{TtsResponse, TtsSetup}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
let mut connection = client.tts_realtime(setup).await?;
connection.send_text("Hello,").await?;
connection.send_text("world!").await?;
connection.send_eos().await?;
while let Some(message) = connection.next_message().await? {
    match message {
        TtsResponse::Audio(audio) => {
            println!("Received {} audio bytes", audio.raw_audio()?.len());
        }
        TtsResponse::Text(text) => println!("{}", text.text),
        _ => {}
    }
}
# Ok(())
# }
```

`tts_multiplex()` and `stt_multiplex()` carry several requests on one connection, each with
its own `client_req_id`.

### Full-Duplex TTS

The `full-duplex-tts` model turns a script into a conversation between two or three
voices. `voice_id` is speaker `0`, and `additional_voice_ids` are the next ones. Set
`separate_output_streams` to get one audio stream per speaker; without it, the voices
are mixed into one stream.

```rust
use gradium::{Client, api::{AudioFormat, TtsResponse, TtsSetup}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let setup = TtsSetup::builder()
    .voice_id("4SZHfMpw-p46Ywgs")
    .model_name("full-duplex-tts")
    .additional_voice_ids(["_6Aslh2DxfmnRLmP"])
    .json_config(&serde_json::json!({"separate_output_streams": true}))
    .output_format(AudioFormat::Pcm)
    .build();
let mut connection = client.tts_realtime(setup).await?;
connection.send_speaker_text("Hi, and welcome to Kitchen Table.", 0_u32).await?;
connection.send_speaker_text("Today, we have a sourdough update.", 1_u32).await?;
connection.send_eos().await?;
while let Some(message) = connection.next_message().await? {
    match message {
        TtsResponse::Audio(audio) => {
            println!("Speaker {}: {} audio bytes", audio.stream_id, audio.raw_audio()?.len());
        }
        TtsResponse::Text(text) => println!("Speaker {}: {}", text.stream_id, text.text),
        _ => {}
    }
}
# Ok(())
# }
```

### Pronunciation and model options

Use `pronunciation_id()` to apply a [pronunciation dictionary](#pronunciation-dictionaries),
and `json_config()` to pass model options as a JSON value.

```rust
use gradium::api::TtsSetup;

let setup = TtsSetup::builder()
    .voice_id("Bla6SbVMczYnOhfK")
    .pronunciation_id("your-pronunciation-dictionary-id")
    .json_config(&serde_json::json!({"temp": 0.3}))
    .build();
```

## Speech-to-text

Specify the format of the input audio. The default is PCM, so select
`AudioFormat::Wav` for a WAV file.

```rust
use gradium::{Client, api::{AudioFormat, SttSetup}};

# fn example() {
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_env(None, None)?;
    let audio = tokio::fs::read("input.wav").await?;
    let setup = SttSetup::builder()
        .input_format(AudioFormat::Wav)
        .json_config(&serde_json::json!({ "language": "en" }))
        .build();
    let result = client.stt(setup, audio).await?;
    println!("{}", result.text());
    for piece in result.text_with_timestamps() {
        println!("{:.2} s: {}", piece.start_s, piece.text);
    }
    Ok(())
}
# }
```

### Streaming STT

`stt_stream()` hands over the transcript as it arrives. The audio can be a whole recording,
or its chunks as they come, such as those of a microphone. This example also needs
`cargo add futures-util`.

```rust
use gradium::{Client, api::{AudioInput, SttSetup}};

# async fn example(
#     microphone: tokio::sync::mpsc::Receiver<Vec<u8>>,
# ) -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let chunks = futures_util::stream::unfold(microphone, |mut microphone| async {
    Some((Ok(microphone.recv().await?), microphone))
});
let audio = AudioInput::from_stream(chunks);
let setup = SttSetup::builder().build();
let mut stream = client.stt_stream(setup, audio).await?;
while let Some(piece) = stream.next_text().await? {
    println!("{:.2} s: {}", piece.start_s, piece.text);
}
# Ok(())
# }
```

`next_message()` also gives the end of each piece of text and the voice activity. To send
the audio yourself, or to flush the transcript, use `stt_realtime()`.

## Speech-to-speech

Translate a speech live, and speak the translation with a voice of your choice. The
`target_language` is required.

```rust
use gradium::{Client, api::{AudioFormat, S2sSetup}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let setup = S2sSetup::builder()
    .voice_id("Bla6SbVMczYnOhfK")
    .input_format(AudioFormat::Wav)
    .output_format(AudioFormat::Wav)
    .json_config(&serde_json::json!({ "target_language": "en" }))
    .build();
let result = client.s2s(setup, tokio::fs::read("french.wav").await?).await?;
println!("{}", result.text());
tokio::fs::write("english.wav", result.raw_data()).await?;
# Ok(())
# }
```

`s2s_stream()`, `s2s_realtime()` and `s2s_multiplex()` work like those of the other
endpoints.

## Audio formats

Speech inputs and outputs support `AudioFormat::Pcm`, `AudioFormat::Wav` and
`AudioFormat::Opus`. For another format of the server, pass its name: `"pcm_16000"`.

For PCM input, send mono signed 16-bit little-endian samples at 24 kHz.
The `sample_rate()` and `frame_size()` of a connection give a good size for audio chunks.
WAV input must contain PCM audio; Opus input uses an Ogg container.

## Voices

List voices with `list_voices()`. Without `include_catalog(true)`, it returns only your
organization's own voices. Find catalog voices that sound like another catalog voice
with `similar_voices()`, or like a recording with `search_voices()`.

```rust
use gradium::{Client, api::{AudioFile, GetVoicesQuery}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let query = GetVoicesQuery::builder().include_catalog(true).language("es").build();
for voice in client.list_voices(&query).await? {
    println!("{}: {}", voice.uid, voice.name);
}

let similar = client.similar_voices("Bla6SbVMczYnOhfK", "en", Some(3)).await?;
let recording = AudioFile::read("speaker.wav").await?;
let matching = client.search_voices(recording, "en", None).await?;
for found in similar.iter().chain(&matching) {
    println!("{}: {}", found.voice.name, found.similarity);
}
# Ok(())
# }
```

Clone your own voice from a recording of at least 10 seconds. `get_voice()`,
`update_voice()` and `delete_voice()` manage it.

```rust
use gradium::{Client, api::{AudioFile, CreateVoiceBody, TtsSetup}};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let sample = AudioFile::read("sample.wav").await?;
let voice = CreateVoiceBody::builder()
    .name("My voice")
    .audio_file(sample)
    .language("en")
    .build();
let voice_id = client.create_voice(voice).await?;
let setup = TtsSetup::builder().voice_id(&voice_id).build();
let result = client.tts(setup, "Hello, world!").await?;
# Ok(())
# }
```

## Pronunciation dictionaries

A dictionary tells how to read the names and acronyms of your domain. Manage them with
`list_pronunciations()`, `get_pronunciation()`, `update_pronunciation()` and
`delete_pronunciation()`.

```rust
use gradium::{
    Client,
    api::{PronunciationDictionaryCreate, PronunciationRuleCreate, TtsSetup},
};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let dictionary = PronunciationDictionaryCreate::builder()
    .name("Acronyms")
    .language("en")
    .rules([PronunciationRuleCreate::builder().original("SQL").rewrite("sequel").build()])
    .build();
let dictionary = client.create_pronunciation(&dictionary).await?;

let setup = TtsSetup::builder()
    .voice_id("Bla6SbVMczYnOhfK")
    .pronunciation_id(&dictionary.uid)
    .build();
let result = client.tts(setup, "I like SQL.").await?;
# Ok(())
# }
```

## Watermark

Check whether a recording was generated by Gradium. It must last from 1 second to 10
minutes and be sampled at 16 kHz or more.

```rust
use gradium::{Client, api::AudioFile};

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let verdict = client.verify_watermark(AudioFile::read("clip.wav").await?).await?;
println!("Generated by Gradium: {}", verdict.generated_by_gradium);
# Ok(())
# }
```

## Credits and usage

```rust
use gradium::Client;

# async fn example() -> anyhow::Result<()> {
let client = Client::from_env(None, None)?;
let credits = client.credits().await?;
let usage = client.usage_summary().await?;
println!("Remaining credits: {}", credits.remaining_credits);
println!("Used credits: {}", usage.consumed_credits);
# Ok(())
# }
```

## Types

`gradium::api` holds everything the API takes and returns, in one module per path:
`gradium::api::voices` for `/api/voices`. Import the types from `gradium::api`, which
re-exports them all. The client and its credentials are in `gradium`.

Each struct has a builder: `TtsSetup::builder()`, then one method per field, then `build()`. A
missing required field is a compile error. For an `Option` you already have, each optional
field also has a `maybe_` method, such as `maybe_language(language)`. The responses have one
too, to test your own code without a server.

Identifiers, codes and quantities have their own type, so that a voice ID does not go where a
language is expected. Methods accept a string for each text type, and the quantities are
written `Seconds(1.5)`.

## Errors

Client methods fail with a `gradium::Error`: `Http` when the server refuses a request, with
its status and the reason it gave; `Server` when it ends an accepted request with an error
message; `Other` for the rest, such as a failed connection or an invalid response.

```rust
use gradium::{Client, Error};

# async fn example(client: Client) -> anyhow::Result<()> {
match client.get_voice("voice-id").await {
    Ok(voice) => println!("{}", voice.name),
    Err(Error::Http { status, .. }) if status == 404 => println!("no such voice"),
    Err(error) => return Err(error.into()),
}
# Ok(())
# }
```

The streams of `tts_stream()`, `stt_stream()` and `s2s_stream()` return `Ok(None)` once the
output is complete, and an error if the connection closes before. On a realtime connection,
`next_message()` returns `Ok(None)` when the server sends end-of-stream or closes the
connection.

## Runnable examples

Run the examples from this repository with `GRADIUM_API_KEY` set:

| Example | What it shows |
|---|---|
| [client](examples/client.rs) | The ways to create a client |
| [tts](examples/tts.rs) | Text to speech, at once or as a stream |
| [tts_realtime](examples/tts_realtime.rs) | Sending a text while the audio comes back |
| [tts_multiplex](examples/tts_multiplex.rs) | Several requests on one connection |
| [stt](examples/stt.rs) | Speech to text, at once or as a stream |
| [stt_realtime](examples/stt_realtime.rs) | Sending audio like a microphone does |
| [s2s](examples/s2s.rs) | Live translation |
| [voices](examples/voices.rs) | Listing, comparing, cloning, renaming and deleting voices |
| [pronunciations](examples/pronunciations.rs) | Speaking with a pronunciation dictionary |
| [watermark](examples/watermark.rs) | Checking whether Gradium generated a recording |
| [temp_token](examples/temp_token.rs) | Giving an application a temporary token |
| [usages](examples/usages.rs) | Credits and usage |

```bash
cargo run --example tts -- --text "Hello, world!" --out-file hello.wav
cargo run --example stt -- --in-file hello.wav --streaming
cargo run --example s2s -- --in-file hello.wav --out-file bonjour.wav --target-language fr
cargo run --example voices -- list --language en
cargo run --example voices -- clone sample.wav --name "My voice"
cargo run --example pronunciations -- --out-file sql.wav
```

`cargo run --example <name> -- --help` lists the options. See
[docs.rs](https://docs.rs/gradium) for the API reference. The
[Python client documentation](https://github.com/gradium-ai/gradium-py/tree/main/docs) also
explains the speech API and WebSocket protocols.

## Integration tests

`cargo test` runs offline. The integration tests call the live API and spend a few
credits. Run them with `GRADIUM_API_KEY` set:

```bash
cargo test --test integration -- --ignored
```
