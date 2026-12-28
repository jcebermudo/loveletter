//! What we send to Claude, and how we read its replies. Nothing here uses the
//! network.

use anthropic::ErrorType;
use anthropic::transport::mock::MockHttpClient;
use loveletter::run::claude::{Claude, ToolInfo};
use loveletter::run::outside::{Conversation, Reply, ToolResult, Turn};
use loveletter::settings::Settings;
use serde_json::{Value as Json, json};

fn conversation(schema: Json, tools: &[&str]) -> Conversation {
    Conversation {
        prompt: "Tell me about bees".to_string(),
        schema,
        tools: tools.iter().map(|tool| tool.to_string()).collect(),
        max_steps: (!tools.is_empty()).then_some(5),
        turns: Vec::new(),
    }
}

fn message(stop_reason: &str, content: Json) -> Json {
    json!({
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-6",
        "content": content, "stop_reason": stop_reason, "stop_sequence": null,
        "usage": {"input_tokens": 10, "output_tokens": 20},
    })
}

fn text(text: &str) -> Json {
    json!([{"type": "text", "text": text}])
}

fn ask(api: &MockHttpClient, conversation: &Conversation) -> Reply {
    ask_with(Some("medium"), api, conversation)
}

/// Sends a conversation to a stand-in for the API.
fn ask_with(effort: Option<&str>, api: &MockHttpClient, conversation: &Conversation) -> Reply {
    let settings = Settings {
        model: "claude-opus-5-6".to_string(),
        effort: effort.map(str::to_string),
    };
    let claude = Claude::new(api.client(), settings);
    let tools = conversation.tools.iter().map(|name| ToolInfo {
        name: name.clone(),
        description: format!("About {name}"),
        inputs: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
    });
    let tools: Vec<_> = tools.collect();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(claude.reply(conversation, &tools))
}

/// Has Claude reply with one message, and returns how we read it.
fn read(schema: Json, reply: Json) -> Result<Json, String> {
    let api = MockHttpClient::new();
    api.push_json(200, reply);
    match ask(&api, &conversation(schema, &["web.search"])) {
        Reply::Ready(json) => Ok(json),
        Reply::Failed { message, .. } => Err(message),
        _ => panic!("should have been ready or failed"),
    }
}

#[test]
fn asks_for_text_as_it_is() {
    let api = MockHttpClient::new();
    api.push_json(200, message("end_turn", text("Bees dance.")));
    let reply = ask(&api, &conversation(json!({"type": "string"}), &[]));
    assert!(matches!(reply, Reply::Ready(json) if json["answer"] == "Bees dance."));

    let sent = api.last_request().json();
    assert_eq!(sent["model"], "claude-opus-5-6");
    assert_eq!(sent["output_config"], json!({"effort": "medium"}));
    assert_eq!(sent["messages"].as_array().unwrap().len(), 1);
    assert!(sent.get("tools").is_none() && sent.get("cache_control").is_none());

    // Without an effort, the model's own default applies.
    api.push_json(200, message("end_turn", text("Bees dance.")));
    ask_with(None, &api, &conversation(json!({"type": "string"}), &[]));
    assert!(api.last_request().json().get("output_config").is_none());
}

/// The API only takes an object at the top, so lists and numbers are wrapped.
#[test]
fn asks_for_other_types_inside_an_object() {
    let list = json!({"type": "array", "items": {"type": "number"}});
    let api = MockHttpClient::new();
    api.push_json(200, message("end_turn", text(r#"{"answer": [1, 2]}"#)));
    let reply = ask(&api, &conversation(list.clone(), &[]));
    assert!(matches!(reply, Reply::Ready(json) if json["answer"] == json!([1, 2])));

    let format = &api.last_request().json()["output_config"]["format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["schema"]["properties"]["answer"], list);
    assert_eq!(format["schema"]["additionalProperties"], false);
}

#[test]
fn passes_tools_and_earlier_turns_along_unchanged() {
    let content = json!([
        {"type": "thinking", "thinking": "", "signature": "signed", "new_field": 1},
        {"type": "text", "text": ""},
        {"type": "tool_use", "id": "a", "name": "web-search", "input": {"query": "bees"}},
        {"type": "tool_use", "id": "b", "name": "made-up", "input": {}},
    ]);
    let text_type = json!({"type": "string"});
    let reply = read(text_type.clone(), message("tool_use", content.clone())).unwrap();
    let expected = json!([
        {"id": "a", "tool": "web.search", "inputs": {"query": "bees"}},
        {"id": "b", "tool": "made-up", "inputs": {}},
    ]);
    assert_eq!(reply["use"], expected);

    let mut conversation = conversation(text_type, &["web.search"]);
    let result = |id: &str, text: &str, failed| ToolResult {
        id: id.to_string(),
        text: text.to_string(),
        failed,
    };
    conversation.turns.push(Turn {
        message: reply["message"].clone(),
        results: vec![result("a", "", false), result("b", "no such tool", true)],
    });
    let api = MockHttpClient::new();
    api.push_json(200, message("end_turn", text("Done")));
    ask(&api, &conversation);

    let sent = api.last_request().json();
    assert_eq!(sent["tools"][0]["name"], "web-search");
    assert_eq!(sent["tools"][0]["description"], "About web.search");
    assert_eq!(sent["cache_control"]["type"], "ephemeral");
    // Everything goes back except empty text, which the API doesn't accept.
    let messages = sent["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    let kept = json!([content[0], content[2], content[3]]);
    assert_eq!(messages[1]["content"], kept);
    let results = messages[2]["content"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["content"], "(nothing)");
    assert_eq!(results[1]["is_error"], true);
}

#[test]
fn asks_again_when_an_answer_is_unusable() {
    let number = json!({"type": "number"});
    let cases = [
        (json!({"type": "string"}), message("end_turn", text(" "))),
        (number.clone(), message("end_turn", text("three"))),
        (number.clone(), message("end_turn", json!([]))),
        (
            number,
            message("schema_enforcement_failed", text(r#"{"answer": 3}"#)),
        ),
    ];
    for (schema, reply) in cases {
        let read = read(schema, reply.clone()).unwrap();
        assert!(read["no_answer"].is_string(), "{reply} gave {read}");
        assert!(read.get("answer").is_none());
    }
}

/// These can hold half an answer or half a tool use, so nothing in them counts.
#[test]
fn stops_when_a_reply_was_cut_off_or_refused() {
    let half = json!([
        {"type": "text", "text": "Bees"},
        {"type": "tool_use", "id": "a", "name": "web-search", "input": {}},
    ]);
    let cases = [
        ("max_tokens", "too long"),
        ("model_context_window_exceeded", "more than it can read"),
        ("refusal", "the model refused: it gave no reason"),
        ("something_new", "doesn't know"),
    ];
    for (stop_reason, expected) in cases {
        let reply = read(
            json!({"type": "string"}),
            message(stop_reason, half.clone()),
        );
        let error = reply.unwrap_err();
        assert!(error.contains(expected), "{stop_reason} gave {error}");
    }
}

#[test]
fn a_run_can_continue_after_the_api_fails() {
    let cases = [
        (401, ErrorType::Authentication, "sign in"),
        (404, ErrorType::NotFound, "settings.letter"),
        (429, ErrorType::RateLimit, "wait"),
        (400, ErrorType::InvalidRequest, "what the message says"),
    ];
    for (status, kind, expected) in cases {
        let api = MockHttpClient::new();
        // The SDK tries some errors three times.
        for _ in 0..3 {
            api.push_api_error(status, kind.clone(), "it went wrong");
        }
        let reply = ask(&api, &conversation(json!({"type": "string"}), &[]));
        let Reply::Paused { message, fix } = reply else {
            panic!("{status} should pause the run");
        };
        assert!(message.contains("it went wrong"), "{message}");
        assert!(fix.contains(expected), "{status} gave {fix}");
    }
}
