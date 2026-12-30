use gradium::api::{
    ApiVoiceResponse, CreditsSummary, ExportedTag, ReadyResponse, SttResponse, TtsResponse,
};
use serde_json::{Value, json};

#[test]
fn fields_the_server_may_leave_out_or_null_decode() {
    let mut ready = json!({
        "type": "ready", "model_name": "default", "sample_rate": 24000, "frame_size": 1920,
        "delay_in_frames": 10, "request_id": "id", "text_stream_names": null, "residency": null,
        "audio_stream_names": null, "model_ext": null
    });
    for _ in 0..2 {
        match serde_json::from_value(ready.clone()).unwrap() {
            TtsResponse::Ready(ready) => {
                assert!(ready.audio_stream_names.is_empty() && ready.text_stream_names.is_empty());
                assert_eq!((ready.residency, ready.model_ext), (None, None));
            }
            other => panic!("unexpected {other:?}"),
        }
        match serde_json::from_value(ready.clone()).unwrap() {
            SttResponse::Ready(ready) => {
                assert!(ready.text_stream_names.is_empty() && ready.residency.is_none());
                assert_eq!(ready.delay_in_frames, Some(10.0.into()));
            }
            other => panic!("unexpected {other:?}"),
        }
        for name in ["text_stream_names", "residency", "audio_stream_names", "model_ext"] {
            ready.as_object_mut().unwrap().remove(name);
        }
    }

    for stream_id in [json!({}), json!({"stream_id": null}), json!({"stream_id": 2})] {
        let expected = stream_id["stream_id"].as_u64().unwrap_or(0) as u32;
        let message = |mut fields: Value| {
            fields.as_object_mut().unwrap().extend(stream_id.as_object().unwrap().clone());
            fields
        };
        let audio = message(json!({"type": "audio", "audio": "", "start_s": 0.0, "stop_s": 0.1}));
        let text = message(json!({"type": "text", "text": "a", "start_s": 0.0, "stop_s": 0.1}));
        let end_text = message(json!({"type": "end_text", "stop_s": 0.1}));
        assert!(matches!(serde_json::from_value(audio).unwrap(),
            TtsResponse::Audio(audio) if audio.stream_id == expected));
        assert!(matches!(serde_json::from_value(text.clone()).unwrap(),
            TtsResponse::Text(text) if text.stream_id == expected));
        assert!(matches!(serde_json::from_value(text).unwrap(),
            SttResponse::Text(text) if text.stream_id == expected));
        assert!(matches!(serde_json::from_value(end_text).unwrap(),
            SttResponse::EndText(end) if end.stream_id == expected));
    }
}

#[test]
fn stt_reads_the_legacy_name_of_the_step_message() {
    for kind in ["step", "vad"] {
        let step = json!({
            "type": kind, "vad": [{"horizon_s": 2.0, "inactivity_prob": 0.5}], "step_idx": 1,
            "step_duration_s": 0.08, "total_duration_s": 0.16
        });
        assert!(matches!(serde_json::from_value(step).unwrap(),
            SttResponse::Step(step) if step.vad[0].horizon_s == 2.0));
    }
}

#[test]
fn http_fields_the_server_may_leave_out_or_null_decode() {
    for credits in [
        json!({"remaining_credits": 10, "allocated_credits": 100, "billing_period": "monthly"}),
        json!({
            "remaining_credits": 10, "allocated_credits": 100, "billing_period": "monthly",
            "next_rollover_date": null, "plan_name": null
        }),
    ] {
        let credits: CreditsSummary = serde_json::from_value(credits).unwrap();
        assert_eq!(credits.plan_name, "");
        assert_eq!(credits.next_rollover_date, None);
    }

    for voice in [
        json!({"uid": "v", "name": "Voice", "is_catalog": true, "is_pro_clone": false}),
        json!({
            "uid": "v", "name": "Voice", "is_catalog": true, "is_pro_clone": false, "tags": null
        }),
    ] {
        let voice: ApiVoiceResponse = serde_json::from_value(voice).unwrap();
        assert!(voice.tags.is_empty());
    }
}

#[test]
fn a_response_is_built_like_a_request() {
    let parsed: ApiVoiceResponse = serde_json::from_value(json!({
        "uid": "voice-1", "name": "Harper", "is_catalog": true, "is_pro_clone": false,
        "tags": [{"category": "gender", "value": "female"}]
    }))
    .unwrap();
    let built = ApiVoiceResponse::builder()
        .uid("voice-1")
        .name("Harper")
        .is_catalog(true)
        .is_pro_clone(false)
        .tags([ExportedTag::builder().category("gender").value("female").build()])
        .build();
    assert_eq!(built, parsed);

    let parsed: TtsResponse = serde_json::from_value(json!({
        "type": "ready", "model_name": "default", "sample_rate": 48000, "frame_size": 3840,
        "request_id": "request", "audio_stream_names": ["speaker-1"]
    }))
    .unwrap();
    let built = ReadyResponse::builder()
        .model_name("default")
        .sample_rate(48000)
        .frame_size(3840)
        .request_id("request")
        .audio_stream_names(["speaker-1"])
        .build();
    assert_eq!(TtsResponse::Ready(built), parsed);
}
