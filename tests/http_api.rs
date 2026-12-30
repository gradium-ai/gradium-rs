use gradium::{
    ApiKey, Client, Error, Location,
    api::{
        AudioFile, CreateVoiceBody, Credits, ExportedTag, GetVoicesQuery, ListPronunciationsQuery,
        ListVoiceEmbeddingsQuery, PodcastScriptRequest, PodcastSource,
        PronunciationDictionaryCreate, PronunciationDictionaryUpdate, PronunciationRuleCreate,
        Rank, TtsPostRequest, TtsResponse, VoiceGenerationRequest, VoiceUpdate,
    },
};
use serde_json::json;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

mod common;
use common::Server;

/// Answers one HTTP request with `status` and `body`, and returns the request.
async fn serve_once(
    status: &'static str,
    body: String,
) -> anyhow::Result<(Client, Server<String>)> {
    let (base_url, server) = common::serve(vec![(status, body)]).await?;
    let client = Client::from_location(ApiKey::from("test-key"), Location::Default)
        .with_base_url(&base_url)?;
    Ok((client, tokio::spawn(async move { Ok(server.await??.remove(0)) })))
}

fn voice() -> serde_json::Value {
    json!({
        "uid": "voice-1", "name": "Harper", "description": null, "filename": null,
        "start_s": null, "is_catalog": true, "is_pro_clone": false, "language": "en",
        "rank": 1.5, "tags": [{"category": "gender", "value": "female"}, {"value": "warm"}],
        "future_field": 1
    })
}

fn request_line(request: &str) -> &str {
    request.lines().next().unwrap()
}

fn json_body(request: &str) -> serde_json::Value {
    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[tokio::test]
async fn voices_sends_only_the_filters_that_are_set() -> anyhow::Result<()> {
    let (client, server) = serve_once("200 OK", json!([voice()]).to_string()).await?;
    let client = client.with_additional_header("x-extra", "extra");
    let query = GetVoicesQuery::builder()
        .include_catalog(true)
        .language("es")
        .limit(10)
        .use_case("Ads & Social Media")
        .build();
    let voices = client.list_voices(&query).await?;
    assert_eq!(voices[0].uid, "voice-1");
    assert_eq!(voices[0].rank, Some(Rank(1.5)));
    assert_eq!(voices[0].tags[0].category, Some("gender".into()));
    assert_eq!(voices[0].tags[1].category, None);

    let request = server.await??;
    assert_eq!(
        request_line(&request),
        "GET /api/voices/?include_catalog=true&language=es&limit=10\
         &use_case=Ads+%26+Social+Media HTTP/1.1"
    );
    assert!(request.contains("x-api-key: test-key\r\n"));
    assert!(request.contains("x-api-source: rust-client/"));
    assert!(request.contains("x-extra: extra\r\n"));
    Ok(())
}

#[tokio::test]
async fn voices_without_filters_sends_no_query() -> anyhow::Result<()> {
    let (client, server) = serve_once("200 OK", "[]".to_string()).await?;
    assert!(client.list_voices(&GetVoicesQuery::builder().build()).await?.is_empty());
    assert_eq!(request_line(&server.await??), "GET /api/voices/ HTTP/1.1");
    Ok(())
}

#[tokio::test]
async fn similar_voices_keeps_the_id_in_one_path_segment() -> anyhow::Result<()> {
    let body = json!({"matches": [{"voice": voice(), "similarity": 0.8}]}).to_string();
    let (client, server) = serve_once("200 OK", body).await?;
    let found = client.similar_voices("a/b?c", "en", Some(3)).await?;
    assert_eq!(found[0].similarity, 0.8);
    assert_eq!(found[0].voice.name, "Harper");
    assert_eq!(
        request_line(&server.await??),
        "GET /api/voices/a%2Fb%3Fc/similar?language=en&top_k=3 HTTP/1.1"
    );
    for id in ["", ".", "..", "a\nb", ".\t."] {
        let error = client.similar_voices(id, "en", None).await.unwrap_err();
        assert!(error.to_string().contains("is not a valid ID"), "{error}");
    }
    Ok(())
}

#[tokio::test]
async fn search_voices_uploads_the_recording() -> anyhow::Result<()> {
    let (client, server) = serve_once("200 OK", json!({"matches": []}).to_string()).await?;
    let audio =
        AudioFile::builder().filename("clip.pcm_16000").content(b"recording".to_vec()).build();
    assert!(client.search_voices(audio, "fr", Some(2)).await?.is_empty());
    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/voices/search HTTP/1.1");
    assert!(request.contains("name=\"audio_file\"; filename=\"clip.pcm_16000\""));
    assert!(request.contains("\r\n\r\nrecording\r\n"));
    assert!(request.contains("name=\"language\"\r\n\r\nfr\r\n"));
    assert!(request.contains("name=\"top_k\"\r\n\r\n2\r\n"));
    Ok(())
}

#[tokio::test]
async fn verify_watermark_uploads_the_recording() -> anyhow::Result<()> {
    let body = json!({
        "generated_by_gradium": true, "confidence": 1.0, "duration_s": 96.1,
        "segments": [{"start_s": 50.0, "end_s": 96.1}]
    });
    let (client, server) = serve_once("200 OK", body.to_string()).await?;
    let client = client.with_additional_header("content-type", "text/plain");
    let verdict = client
        .verify_watermark(
            AudioFile::builder().filename("clip.wav").content(b"recording".to_vec()).build(),
        )
        .await?;
    assert!(verdict.generated_by_gradium);
    assert_eq!(verdict.segments[0].end_s, 96.1);
    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/watermark HTTP/1.1");
    assert!(request.contains("content-type: multipart/form-data; boundary="));
    assert!(!request.contains("text/plain"));
    assert!(request.contains("name=\"audio_file\"; filename=\"clip.wav\""));
    assert!(request.contains("x-api-key: test-key\r\n"));
    Ok(())
}

#[tokio::test]
async fn http_errors_carry_the_reason_and_the_status() -> anyhow::Result<()> {
    for (body, reason) in [
        (json!({"detail": "No such key."}).to_string(), Some("No such key.")),
        (json!({"detail": [{"msg": "bad"}]}).to_string(), Some(r#"[{"msg":"bad"}]"#)),
        ("<html>".to_string(), None),
    ] {
        let (client, server) = serve_once("404 Not Found", body).await?;
        let error = client.credits().await.unwrap_err();
        let message = match reason {
            Some(reason) => format!("error from server 404 Not Found: {reason}"),
            None => "error from server 404 Not Found".to_string(),
        };
        assert_eq!(error.to_string(), message);
        let Error::Http { status, detail } = error else { panic!("{error:?}") };
        assert_eq!((status.as_u16(), detail.as_deref()), (404, reason));
        server.await??;
    }
    Ok(())
}

#[tokio::test]
async fn a_refused_websocket_is_an_http_error() -> anyhow::Result<()> {
    let body = json!({"detail": "No such key."}).to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base_url = format!("http://{}/api", listener.local_addr()?);
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        common::read(&mut socket).await?;
        let head = format!("HTTP/1.1 401 Unauthorized\r\ncontent-length: {}\r\n\r\n", body.len());
        // The body comes after the head, in several pieces.
        for piece in [head.as_str(), &body[..5], &body[5..]] {
            socket.write_all(piece.as_bytes()).await?;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        anyhow::Ok(())
    });
    let client = Client::from_location(ApiKey::from("test-key"), Location::Default)
        .with_base_url(&base_url)?;
    let error = client.tts_multiplex().await.unwrap_err();
    let Error::Http { status, detail } = error else { panic!("{error:?}") };
    assert_eq!((status.as_u16(), detail.as_deref()), (401, Some("No such key.")));
    server.await??;
    Ok(())
}

#[tokio::test]
async fn credits_reads_the_billing_period() -> anyhow::Result<()> {
    let body = json!({
        "remaining_credits": 10, "allocated_credits": 100, "billing_period": "monthly",
        "next_rollover_date": "2027-01-15", "plan_name": "M"
    });
    let (client, server) = serve_once("200 OK", body.to_string()).await?;
    let credits = client.credits().await?;
    assert_eq!((credits.remaining_credits, credits.allocated_credits), (Credits(10), Credits(100)));
    assert_eq!(credits.next_rollover_date, Some("2027-01-15".into()));
    assert_eq!(credits.plan_name, "M");
    assert_eq!(request_line(&server.await??), "GET /api/usages/credits HTTP/1.1");
    Ok(())
}

#[tokio::test]
async fn create_voice_uploads_the_sample_and_the_options_that_are_set() -> anyhow::Result<()> {
    let sample =
        || AudioFile::builder().filename("sample.wav").content(b"recording".to_vec()).build();
    let created = json!({"uid": "new", "error": null, "was_updated": false}).to_string();

    let (client, server) = serve_once("201 Created", created.clone()).await?;
    let voice = CreateVoiceBody::builder()
        .name("My voice")
        .audio_file(sample())
        .language("en")
        .input_format("wav")
        .description("Calm")
        .start_s(1.5)
        .enhance(false)
        .timeout_s(20.0)
        .build();
    assert_eq!(client.create_voice(voice).await?, "new");
    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/voices/ HTTP/1.1");
    assert!(request.contains("name=\"audio_file\"; filename=\"sample.wav\""));
    for (name, value) in [
        ("name", "My voice"),
        ("language", "en"),
        ("input_format", "wav"),
        ("description", "Calm"),
        ("start_s", "1.5"),
        ("enhance", "false"),
        ("timeout_s", "20"),
    ] {
        assert!(request.contains(&format!("name=\"{name}\"\r\n\r\n{value}\r\n")), "{request}");
    }

    let (client, server) = serve_once("201 Created", created).await?;
    client
        .create_voice(
            CreateVoiceBody::builder().name("My voice").audio_file(sample()).language("en").build(),
        )
        .await?;
    let request = server.await??;
    for name in ["input_format", "description", "start_s", "enhance", "timeout_s"] {
        assert!(!request.contains(name), "{request}");
    }
    Ok(())
}

#[tokio::test]
async fn create_voice_tells_a_refusal_from_a_slow_voice() -> anyhow::Result<()> {
    let voice = || {
        CreateVoiceBody::builder()
            .name("My voice")
            .audio_file(AudioFile::builder().filename("a.wav").content(vec![1]).build())
            .language("en")
            .build()
    };

    // The server refuses a sample with a success status.
    let refused = json!({"uid": null, "error": "Too short."}).to_string();
    let (client, server) = serve_once("201 Created", refused).await?;
    let error = client.create_voice(voice()).await.unwrap_err();
    assert_eq!(error.to_string(), "the server did not create the voice: Too short.");
    server.await??;

    let slow = json!({"uid": "new", "error": "Please wait."}).to_string();
    let (client, server) = serve_once("201 Created", slow).await?;
    assert_eq!(client.create_voice(voice()).await?, "new");
    server.await??;
    Ok(())
}

#[tokio::test]
async fn a_voice_is_read_changed_and_deleted_by_id() -> anyhow::Result<()> {
    let (client, server) = serve_once("200 OK", voice().to_string()).await?;
    assert_eq!(client.get_voice("a/b").await?.name, "Harper");
    assert_eq!(request_line(&server.await??), "GET /api/voices/a%2Fb HTTP/1.1");

    let (client, server) = serve_once("200 OK", voice().to_string()).await?;
    let tag = ExportedTag::builder().value("warm").build();
    let changes = VoiceUpdate::builder().name("Narrator").tags([tag]).build();
    assert_eq!(client.update_voice("a/b", &changes).await?.uid, "voice-1");
    let request = server.await??;
    assert_eq!(request_line(&request), "PUT /api/voices/a%2Fb HTTP/1.1");
    let expected = json!({"name": "Narrator", "tags": [{"category": null, "value": "warm"}]});
    assert_eq!(json_body(&request), expected);

    let (client, server) = serve_once("204 No Content", String::new()).await?;
    client.delete_voice("a/b").await?;
    assert_eq!(request_line(&server.await??), "DELETE /api/voices/a%2Fb HTTP/1.1");

    let refusal = json!({"detail": "No such voice."}).to_string();
    let (client, server) = serve_once("404 Not Found", refusal).await?;
    let error = client.delete_voice("a").await.unwrap_err();
    assert_eq!(error.to_string(), "error from server 404 Not Found: No such voice.");
    server.await??;
    Ok(())
}

fn dictionary() -> serde_json::Value {
    json!({
        "uid": "dict-1", "org_uid": "org-1", "name": "Acronyms", "description": null,
        "language": "en", "created_at": "2026-05-23T12:00:00Z",
        "rules": [{"id": 7, "original": "SQL", "rewrite": "sequel", "case_sensitive": true}]
    })
}

#[tokio::test]
async fn create_pronunciation_sends_the_rules() -> anyhow::Result<()> {
    let (client, server) = serve_once("201 Created", dictionary().to_string()).await?;
    let rules = [
        PronunciationRuleCreate::builder()
            .original("SQL")
            .rewrite("sequel")
            .case_sensitive(true)
            .build(),
        PronunciationRuleCreate::builder().original("nginx").rewrite("engine x").build(),
    ];
    let body = PronunciationDictionaryCreate::builder()
        .name("Acronyms")
        .language("en")
        .rules(rules)
        .build();
    let created = client.create_pronunciation(&body).await?;
    assert_eq!(created.uid, "dict-1");
    assert_eq!(created.rules[0].id, 7);
    assert!(created.rules[0].case_sensitive);

    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/pronunciations/ HTTP/1.1");
    assert!(request.contains("content-type: application/json\r\n"), "{request}");
    let expected = json!({
        "name": "Acronyms", "language": "en",
        "rules": [
            {"original": "SQL", "rewrite": "sequel", "case_sensitive": true},
            {"original": "nginx", "rewrite": "engine x", "case_sensitive": false}
        ]
    });
    assert_eq!(json_body(&request), expected);
    Ok(())
}

#[tokio::test]
async fn list_pronunciations_sends_the_filters() -> anyhow::Result<()> {
    let body = json!({"dictionaries": [dictionary()], "total": 1}).to_string();
    let (client, server) = serve_once("200 OK", body).await?;
    let query = ListPronunciationsQuery::builder().limit(10).offset(5).language("en").build();
    let found = client.list_pronunciations(&query).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Acronyms");
    assert_eq!(
        request_line(&server.await??),
        "GET /api/pronunciations/?language=en&limit=10&offset=5 HTTP/1.1"
    );
    Ok(())
}

#[tokio::test]
async fn a_pronunciation_is_read_changed_and_deleted_by_id() -> anyhow::Result<()> {
    let (client, server) = serve_once("200 OK", dictionary().to_string()).await?;
    assert_eq!(client.get_pronunciation("a/b").await?.uid, "dict-1");
    assert_eq!(request_line(&server.await??), "GET /api/pronunciations/a%2Fb HTTP/1.1");

    // No rules at all differs from unchanged rules.
    for (changes, expected) in [
        (PronunciationDictionaryUpdate::builder().name("New").build(), json!({"name": "New"})),
        (PronunciationDictionaryUpdate::builder().rules([]).build(), json!({"rules": []})),
    ] {
        let (client, server) = serve_once("200 OK", dictionary().to_string()).await?;
        client.update_pronunciation("a/b", &changes).await?;
        let request = server.await??;
        assert_eq!(request_line(&request), "PUT /api/pronunciations/a%2Fb HTTP/1.1");
        assert_eq!(json_body(&request), expected);
    }

    let (client, server) = serve_once("204 No Content", String::new()).await?;
    client.delete_pronunciation("a/b").await?;
    assert_eq!(request_line(&server.await??), "DELETE /api/pronunciations/a%2Fb HTTP/1.1");
    Ok(())
}

/// A body with one JSON document per line.
fn lines(messages: &[serde_json::Value]) -> String {
    messages.iter().map(|message| format!("{message}\n")).collect()
}

#[tokio::test]
async fn voices_have_previews_to_listen_to() -> anyhow::Result<()> {
    let mut voice = voice();
    voice["locale"] = json!("en-us");
    voice["preview_samples"] = json!([{"id": 7, "text": null, "is_default": true}]);
    let (client, server) = serve_once("200 OK", voice.to_string()).await?;
    let voice = client.get_voice("voice-1").await?;
    assert_eq!(voice.locale, Some("en-us".into()));
    assert_eq!(voice.gender, None);
    server.await??;

    let (client, server) = serve_once("200 OK", "OggS".to_string()).await?;
    let audio = client.voice_preview_audio(voice.uid, voice.preview_samples[0].id).await?;
    assert_eq!(audio, b"OggS");
    assert_eq!(request_line(&server.await??), "GET /api/voices/voice-1/previews/7/audio HTTP/1.1");
    Ok(())
}

#[tokio::test]
async fn tts_post_streams_the_messages_of_the_response() -> anyhow::Result<()> {
    let body = lines(&[
        json!({"type": "text", "text": "Hé", "start_s": 0.0, "stop_s": 0.5}),
        json!({"type": "log", "level": "info", "message": "for tracing"}),
        json!({"type": "end_of_stream"}),
    ]);
    // Blank lines are no messages.
    let (client, server) = serve_once("200 OK", format!("\n{body}")).await?;
    let request = TtsPostRequest::builder()
        .text("Hé")
        .voice_id("voice-1")
        .json_config(&json!({"speed": 1}))
        .build();
    let mut stream = client.tts_post(&request).await?;
    let Some(TtsResponse::Text(text)) = stream.next_message().await? else {
        panic!("the text comes first");
    };
    assert_eq!(text.text, "Hé");
    assert_eq!(stream.next_message().await?, None);
    assert_eq!(stream.next_message().await?, None);

    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/speech/tts HTTP/1.1");
    let body = json!({"text": "Hé", "voice_id": "voice-1", "json_config": "{\"speed\":1}"});
    assert_eq!(json_body(&request), body);
    Ok(())
}

#[tokio::test]
async fn tts_post_fails_unless_the_output_is_complete() -> anyhow::Result<()> {
    for (messages, reason) in [
        (vec![], "stopped before the end"),
        (vec![json!({"type": "error", "message": "no", "code": 1011})], "server 1011: no"),
    ] {
        let (client, server) = serve_once("200 OK", lines(&messages)).await?;
        let request = TtsPostRequest::builder().text("Hello").voice_id("voice-1").build();
        let mut stream = client.tts_post(&request).await?;
        let error = stream.next_message().await.expect_err("the output is cut short");
        assert!(error.to_string().contains(reason), "{error}");
        assert_eq!(matches!(error, Error::Server { .. }), !messages.is_empty(), "{error:?}");
        assert_eq!(stream.next_message().await?, None);
        server.await??;
    }
    Ok(())
}

#[tokio::test]
async fn voices_are_generated_then_polled() -> anyhow::Result<()> {
    let candidate = |ready| {
        json!({"embeddings": [{"embedding_id": "vox_emb_1", "ready": ready, "expires_at": null}]})
            .to_string()
    };
    let (client, server) = serve_once("201 Created", candidate(false)).await?;
    let request =
        VoiceGenerationRequest::builder().prompt("Calm").language("en").n_samples(3).build();
    let candidates = client.generate_voice(&request).await?;
    assert!(!candidates[0].ready);
    let request = server.await??;
    assert_eq!(request_line(&request), "POST /api/voice-generator/generate HTTP/1.1");
    assert_eq!(json_body(&request), json!({"prompt": "Calm", "language": "en", "n_samples": 3}));

    let (client, server) = serve_once("200 OK", candidate(true)).await?;
    let query = ListVoiceEmbeddingsQuery::builder()
        .embedding_id(&candidates[0].embedding_id)
        .skip(0)
        .limit(1)
        .build();
    assert!(client.list_voice_embeddings(&query).await?[0].ready);
    assert_eq!(
        request_line(&server.await??),
        "GET /api/voice-generator/embeddings?embedding_id=vox_emb_1&limit=1&skip=0 HTTP/1.1"
    );
    Ok(())
}

#[tokio::test]
async fn podcast_script_streams_the_lines() -> anyhow::Result<()> {
    let line = json!({"type": "line", "index": 0, "speaker_id": 2, "text": "Hi"});
    let progress = json!({"type": "progress", "stage": "writing"});
    let done = json!({"type": "done", "lines": 1, "words": 1});
    let error = json!({"type": "error", "message": "no"});
    for (last, reason) in [
        (Some(done), None),
        (Some(error), Some("error from server: no")),
        (None, Some("stopped before the end")),
    ] {
        let messages: Vec<_> = [progress.clone(), line.clone()].into_iter().chain(last).collect();
        let (client, server) = serve_once("200 OK", lines(&messages)).await?;
        let source = PodcastSource::builder().filename("notes.txt").content(b"notes".to_vec());
        let request = PodcastScriptRequest::builder()
            .voices(["first", "second", "third"])
            .file(source.build())
            .instructions("Short")
            .build();
        let mut script = client.podcast_script(request).await?;
        let line = script.next_line().await?.expect("a line");
        assert_eq!((line.speaker_id.0, line.text.as_str()), (2, "Hi"));
        match (script.next_line().await, reason) {
            (Ok(None), None) => {}
            (Err(error), Some(reason)) => assert!(error.to_string().contains(reason), "{error}"),
            (end, _) => panic!("unexpected end: {end:?}"),
        }
        assert_eq!(script.next_line().await?, None);

        let request = server.await??;
        assert_eq!(request_line(&request), "POST /api/podcasts/script HTTP/1.1");
        let voices = |id| request.find(&format!("name=\"voices\"\r\n\r\n{id}\r\n"));
        assert!(voices("first").is_some() && voices("first") < voices("second"));
        assert!(voices("second") < voices("third"));
        assert!(request.contains("name=\"file\"; filename=\"notes.txt\""));
        assert!(request.contains("name=\"instructions\"\r\n\r\nShort\r\n"));
    }
    Ok(())
}
