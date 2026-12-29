//! Calls the live Gradium API, and spends a few credits.
//!
//! A plain `cargo test` leaves these tests out. Run them with `GRADIUM_API_KEY` set:
//!
//! ```bash
//! cargo test --test integration -- --ignored
//! ```
//!
//! CI authenticates with its GitHub identity instead, for the provider in
//! `GRADIUM_PROVIDER_UID`: see `Credentials::from_env`. `GRADIUM_BASE_URL` selects another
//! deployment.

use anyhow::{Context, Result};
use gradium::{
    ApiKey, Client, Credentials,
    api::{
        AudioFile, AudioFormat, AudioInput, Credits, FlushId, GetVoicesQuery, Hertz, LanguageCode,
        PronunciationDictionaryCreate, PronunciationDictionaryResponse,
        PronunciationDictionaryUpdate, PronunciationRuleCreate, S2sSetup, SpeakerIndex, StreamId,
        SttResponse, SttSetup, TextInput, TtsResponse, TtsSetup,
    },
};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use tokio::sync::OnceCell;

/// Marlowe, a voice of the catalog.
const VOICE_ID: &str = "Bla6SbVMczYnOhfK";
const SENTENCE: &str = "The quick brown fox jumps over the lazy dog.";
const EXPECTED_WORDS: [&str; 5] = ["quick", "brown", "fox", "lazy", "dog"];

fn client() -> Result<Client> {
    // Shared, so that the tests use one access token.
    static CREDENTIALS: OnceLock<Credentials> = OnceLock::new();

    let credentials = match CREDENTIALS.get() {
        Some(credentials) => credentials.clone(),
        None => {
            let credentials = Credentials::from_env()?;
            CREDENTIALS.get_or_init(|| credentials).clone()
        }
    };
    Client::from_env(None, Some(credentials))
}

/// A WAV recording of `SENTENCE`, generated once for the whole run.
async fn recording(client: &Client) -> Result<Vec<u8>> {
    static RECORDING: OnceCell<Vec<u8>> = OnceCell::const_new();

    let generate = async || {
        let setup = TtsSetup::builder().voice_id(VOICE_ID).output_format(AudioFormat::Wav).build();
        Ok(client.tts(setup, SENTENCE).await?.raw_data().to_vec())
    };
    RECORDING.get_or_try_init(generate).await.cloned()
}

fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect()
}

fn assert_has_words(text: &str, expected: &[&str]) {
    let words = words(text);
    assert!(expected.iter().all(|word| words.contains(*word)), "{expected:?} not in {text:?}");
}

fn http_status(error: &anyhow::Error) -> Option<u16> {
    Some(error.downcast_ref::<reqwest::Error>()?.status()?.as_u16())
}

fn english_wav() -> SttSetup {
    SttSetup::builder()
        .input_format(AudioFormat::Wav)
        .json_config(&serde_json::json!({"language": "en"}))
        .build()
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn credits_and_usage() -> Result<()> {
    let client = client()?;

    let credits = client.credits().await?;
    let usage = client.usage_summary().await?;

    assert!(credits.allocated_credits >= Credits(0));
    assert!(!credits.billing_period.as_str().is_empty());
    assert!(usage.consumed_credits >= Credits(0));
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn invalid_api_key_is_refused() -> Result<()> {
    let client = Client::from_env(None, Some(ApiKey::from("gd_not_a_key").into()))?;

    let error = client.credits().await.unwrap_err();

    assert!(matches!(http_status(&error), Some(401 | 403)), "{error:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn catalog_voices() -> Result<()> {
    let voice = client()?.get_voice(VOICE_ID).await?;
    assert!(voice.uid == VOICE_ID && voice.is_catalog, "{voice:?}");

    let query = GetVoicesQuery::builder().include_catalog(true).language("en").limit(5).build();

    let voices = client()?.list_voices(&query).await?;

    assert!((1..=5).contains(&voices.len()), "{voices:?}");
    assert!(
        voices.iter().all(|voice| voice.language == Some(LanguageCode::from("en"))),
        "{voices:?}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn voices_close_to_a_voice_and_to_a_recording() -> Result<()> {
    let client = client()?;
    let file =
        AudioFile::builder().filename("sentence.wav").content(recording(&client).await?).build();

    let similar = client.similar_voices(VOICE_ID, "en", Some(3)).await?;
    let found = client.search_voices(file, "en", Some(3)).await?;

    for matches in [similar, found] {
        assert!((1..=3).contains(&matches.len()), "{matches:?}");
        assert!(matches.is_sorted_by(|a, b| a.similarity >= b.similarity), "{matches:?}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn refused_request_has_a_status() -> Result<()> {
    let error = client()?.similar_voices(VOICE_ID, "en", Some(10_000)).await.unwrap_err();

    assert_eq!(http_status(&error), Some(422), "{error:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn watermark_check_reads_the_whole_recording() -> Result<()> {
    let client = client()?;
    let recording = recording(&client).await?;
    // 16-bit mono at 48 kHz.
    let duration_s = recording.len() as f64 / (48_000.0 * 2.0);

    let verdict = client
        .verify_watermark(AudioFile::builder().filename("sentence.wav").content(recording).build())
        .await?;

    // The verdict itself is not reliable on a clip of a few seconds.
    assert!((verdict.duration_s.0 - duration_s).abs() < 0.5, "{verdict:?}, sent {duration_s} s");
    assert!((0.0..=1.0).contains(&verdict.confidence.0), "{verdict:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn speech_transcribes_back_to_its_text() -> Result<()> {
    let client = client()?;
    let recording = recording(&client).await?;
    assert!(recording.starts_with(b"RIFF"));

    let result = client.stt(english_wav(), recording).await?;

    let segments = result.text_with_timestamps();
    assert_has_words(&result.text(), &EXPECTED_WORDS);
    assert!(segments.iter().all(|segment| segment.stop_s >= Some(segment.start_s)), "{segments:?}");
    assert!(!result.request_id().as_str().is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn realtime_tts() -> Result<()> {
    let setup = TtsSetup::builder().voice_id(VOICE_ID).output_format(AudioFormat::Pcm).build();
    let mut stream = client()?.tts_realtime(setup).await?;
    assert_eq!(stream.sample_rate(), Hertz(48_000));

    stream.send_text("Hello,").await?;
    stream.send_text("this is a test.").await?;
    stream.send_eos().await?;
    let mut audio_bytes = 0;
    let mut text = String::new();
    while let Some(message) = stream.next_message().await? {
        match message {
            TtsResponse::Audio(audio) => audio_bytes += audio.raw_audio()?.len(),
            TtsResponse::Text(segment) => text += &format!(" {}", segment.text),
            _ => {}
        }
    }

    // Half a second.
    assert!(audio_bytes > 48_000, "{audio_bytes} bytes");
    assert_has_words(&text, &["hello", "test"]);
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn unknown_voice_is_an_error() -> Result<()> {
    let setup = TtsSetup::builder().voice_id("this-voice-does-not-exist").build();

    // `client()` stays out of the check: a failure to authenticate must not pass it.
    let client = client()?;
    client.credits().await?;
    let result = client.tts(setup, "Hello.").await;

    assert!(result.is_err());
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn multiplexed_tts() -> Result<()> {
    let mut stream = client()?.tts_multiplex().await?;
    for id in ["first", "second"] {
        let setup = TtsSetup::builder()
            .voice_id(VOICE_ID)
            .output_format(AudioFormat::Pcm)
            .client_req_id(id)
            .close_ws_on_eos(false)
            .build();
        stream.send_setup(setup).await?;
        stream.send_text("Hello.", id).await?;
        stream.send_eos(id).await?;
    }

    let mut audio_bytes = HashMap::new();
    let mut ended = HashSet::new();
    while ended.len() < 2 {
        match stream.next_message().await?.context("closed before both requests ended")? {
            TtsResponse::Audio(audio) => {
                let bytes = audio.raw_audio()?.len();
                *audio_bytes.entry(audio.client_req_id.context("no request id")?).or_insert(0) +=
                    bytes;
            }
            TtsResponse::EndOfStream(end) => {
                ended.insert(end.client_req_id.context("no request id")?);
            }
            TtsResponse::Error(error) => anyhow::bail!(error.message),
            _ => {}
        }
    }

    assert!(
        ["first", "second"]
            .iter()
            .all(|id| audio_bytes.get(&(*id).into()).copied().unwrap_or(0) > 0),
        "{audio_bytes:?}"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn full_duplex_tts_has_one_stream_per_speaker() -> Result<()> {
    let setup = TtsSetup::builder()
        .voice_id("4SZHfMpw-p46Ywgs")
        .model_name("full-duplex-tts")
        .additional_voice_ids(["_6Aslh2DxfmnRLmP"])
        .json_config(&serde_json::json!({"separate_output_streams": true}))
        .output_format(AudioFormat::Pcm)
        .build();
    let mut stream = client()?.tts_realtime(setup).await?;

    stream.send_speaker_text("Hi, and welcome to Kitchen Table.", SpeakerIndex(0)).await?;
    stream.send_speaker_text("Today, we have a sourdough update.", SpeakerIndex(1)).await?;
    stream.send_eos().await?;
    let mut speakers = HashSet::new();
    while let Some(message) = stream.next_message().await? {
        if let TtsResponse::Audio(audio) = message {
            speakers.insert(audio.stream_id);
        }
    }

    assert_eq!(speakers, HashSet::from([StreamId(0), StreamId(1)]));
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn realtime_stt() -> Result<()> {
    let client = client()?;
    let recording = recording(&client).await?;
    let mut stream = client.stt_realtime(english_wav()).await?;

    for chunk in recording.chunks(4096) {
        stream.send_audio(chunk).await?;
    }
    stream.send_flush(FlushId(7)).await?;
    stream.send_eos().await?;
    let mut transcript = String::new();
    let mut flushed = Vec::new();
    let (mut segment_ends, mut steps) = (0, 0);
    while let Some(message) = stream.next_message().await? {
        match message {
            SttResponse::Text(text) => transcript += &format!(" {}", text.text),
            SttResponse::EndText(_) => segment_ends += 1,
            SttResponse::Step(_) => steps += 1,
            SttResponse::Flushed(message) => flushed.push(message.flush_id),
            _ => {}
        }
    }

    assert_has_words(&transcript, &EXPECTED_WORDS);
    assert_eq!(flushed, [FlushId(7)]);
    assert!(segment_ends > 0 && steps > 0, "{segment_ends} segment ends, {steps} steps");
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn streams_from_pieces_of_input() -> Result<()> {
    let client = client()?;
    let setup = TtsSetup::builder().voice_id(VOICE_ID).output_format(AudioFormat::Wav).build();

    let text: TextInput = SENTENCE.split(' ').collect();
    let mut speech = client.tts_stream(setup, text).await?;
    let mut recording = Vec::new();
    while let Some(chunk) = speech.next_audio().await? {
        recording.extend(chunk.audio);
    }
    let chunks: Vec<_> = recording.chunks(4096).map(|chunk| Ok(chunk.to_vec())).collect();
    let audio = AudioInput::from_stream(futures_util::stream::iter(chunks));
    let mut transcript = client.stt_stream(english_wav(), audio).await?;
    let mut text = String::new();
    while let Some(piece) = transcript.next_text().await? {
        text += &format!(" {}", piece.text);
    }

    assert_has_words(&text, &EXPECTED_WORDS);
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn speech_translates_to_another_language() -> Result<()> {
    let client = client()?;
    let setup = S2sSetup::builder()
        .voice_id(VOICE_ID)
        .input_format(AudioFormat::Wav)
        .json_config(&serde_json::json!({"target_language": "fr"}))
        .build();

    let result = client.s2s(setup, recording(&client).await?).await?;

    assert!(!result.text().trim().is_empty());
    // Half a second of 16-bit samples.
    assert!(result.raw_data().len() > result.sample_rate().0 as usize);
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn pronunciation_changes_the_speech() -> Result<()> {
    let client = client()?;
    let dictionary = PronunciationDictionaryCreate::builder()
        .name("gradium-rs integration test")
        .language("en")
        .rules([PronunciationRuleCreate::builder().original("Zorglub").rewrite("apple").build()])
        .build();
    let dictionary = client.create_pronunciation(&dictionary).await?;

    let checked = check_pronunciation(&client, &dictionary).await;

    // Even after a failure, so that the test leaves nothing behind.
    client.delete_pronunciation(&dictionary.uid).await?;
    checked?;
    let error = client.get_pronunciation(&dictionary.uid).await.unwrap_err();
    assert_eq!(http_status(&error), Some(404), "{error:?}");
    Ok(())
}

async fn check_pronunciation(
    client: &Client,
    dictionary: &PronunciationDictionaryResponse,
) -> Result<()> {
    let changes = PronunciationDictionaryUpdate::builder()
        .rules([PronunciationRuleCreate::builder().original("Zorglub").rewrite("banana").build()])
        .build();
    client.update_pronunciation(&dictionary.uid, &changes).await?;
    let updated = client.get_pronunciation(&dictionary.uid).await?;
    anyhow::ensure!(updated.name == dictionary.name, "{updated:?}");
    anyhow::ensure!(
        updated.rules.len() == 1 && updated.rules[0].rewrite == "banana",
        "{updated:?}"
    );

    let setup = TtsSetup::builder()
        .voice_id(VOICE_ID)
        .output_format(AudioFormat::Wav)
        .pronunciation_id(&dictionary.uid)
        .build();
    let speech = client.tts(setup, "I would like to eat a Zorglub today.").await?;
    let heard = client.stt(english_wav(), speech.raw_data().to_vec()).await?.text();
    anyhow::ensure!(words(&heard).contains("banana"), "heard {heard:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "calls the live API"]
async fn temporary_token_opens_one_websocket() -> Result<()> {
    let client = client()?;
    let temporary = client.generate_temp_token().await?;
    let client = client.with_temp_token(temporary.token);
    let setup = TtsSetup::builder().voice_id(VOICE_ID).output_format(AudioFormat::Pcm).build();

    let speech = client.tts(setup.clone(), "Hello.").await?;

    assert!(!speech.raw_data().is_empty());
    assert!(client.tts(setup, "Hello.").await.is_err(), "the token worked twice");
    Ok(())
}
