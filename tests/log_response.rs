use gradium::api::{LogLevel, SttResponse, SttSetup, TtsResponse, TtsSetup};

#[test]
fn log_messages_decode_on_both_protocols() {
    let value = serde_json::json!({
        "type": "log", "level": "warning", "message": "unused json_config keys: tmep",
        "request_id": "abc"
    });
    match serde_json::from_value::<TtsResponse>(value.clone()).unwrap() {
        TtsResponse::Log(log) => {
            assert_eq!(log.level, LogLevel::Warning);
            assert_eq!(log.message, "unused json_config keys: tmep");
            assert_eq!(log.client_req_id, None);
        }
        other => panic!("unexpected {other:?}"),
    }
    match serde_json::from_value::<SttResponse>(value).unwrap() {
        SttResponse::Log(log) => assert_eq!(log.level, LogLevel::Warning),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn unknown_stt_response_types_default_to_unknown_but_known_malformed_messages_fail() {
    let value = serde_json::json!({"type": "future_event", "payload": 1});
    assert!(matches!(serde_json::from_value::<SttResponse>(value).unwrap(), SttResponse::Unknown));
    for value in [
        serde_json::json!({"type": "text"}),
        serde_json::json!({"type": "ready"}),
        serde_json::json!({"type": "log"}),
        serde_json::json!({}),
    ] {
        assert!(serde_json::from_value::<SttResponse>(value).is_err());
    }
}

#[test]
fn log_level_is_sent_only_when_set() {
    let tts = serde_json::to_value(TtsSetup::builder().voice_id("voice").build()).unwrap();
    let stt = serde_json::to_value(SttSetup::builder().build()).unwrap();
    assert!(tts.get("log_level").is_none() && stt.get("log_level").is_none());

    let level = LogLevel::Warning;
    let tts = serde_json::to_value(
        TtsSetup::builder().voice_id("voice").log_level(level.clone()).build(),
    )
    .unwrap();
    let stt = serde_json::to_value(SttSetup::builder().log_level(level).build()).unwrap();
    assert_eq!(tts["log_level"], "warning");
    assert_eq!(stt["log_level"], "warning");
}
