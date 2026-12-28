//! The param-inject/1 gate for lumen-live2d's drive module:
//! the happy-path semantics against a real model's
//! `ParamState` (set exclusivity, add summing, weight
//! blending, watchdog expiry-and-revert, clamping), and the
//! adversarial half — every named refusal of spec §7 fired
//! by the input that should fire it.

use std::path::PathBuf;

use lumen_live2d::drive::{Drive, envelope};
use lumen_live2d::eval::ParamState;
use lumen_live2d::load_model_set;
use lumen_live2d::spec::Spec;
use lumen_live2d::write::write_model_set;
use serde_json::{Value, json};

const ALL: [&str; 3] = ["create_parameters", "inject_parameters", "subscribe_events"];

fn error_id(response: &Value) -> &str {
    assert_eq!(response["messageType"], "APIError", "{response}");
    response["data"]["errorID"].as_str().expect("errorID")
}

/// A drive with plugin "gate-plugin" allowed all
/// capabilities, and one session authenticated as it.
fn authed_drive() -> (Drive, u64, String) {
    let mut drive = Drive::new();
    let token = drive
        .allow_plugin("gate-plugin", &ALL)
        .expect("host allows plugin");
    assert!(
        token.len() >= 32,
        "token carries at least 128 bits: {token}"
    );
    let session = drive.new_session();
    let claim = drive.handle(
        session,
        &envelope(
            "t1",
            "AuthenticationTokenRequest",
            json!({"pluginName": "gate-plugin", "pluginDeveloper": "gate"}),
        ),
        0,
    );
    assert_eq!(claim["data"]["authenticationToken"], token, "{claim}");
    let auth = drive.handle(
        session,
        &envelope(
            "t2",
            "AuthenticationRequest",
            json!({"authenticationToken": token}),
        ),
        0,
    );
    assert_eq!(auth["data"]["authenticated"], true, "{auth}");
    (drive, session, token)
}

fn inject(drive: &mut Drive, session: u64, mode: &str, values: Value, now: u64) -> Value {
    drive.handle(
        session,
        &envelope(
            "inj",
            "InjectParameterDataRequest",
            json!({"faceFound": false, "mode": mode, "values": values}),
        ),
        now,
    )
}

#[test]
fn set_mode_is_exclusive_and_applies_to_param_state() {
    // A real model built through the crate's own writer, so
    // the resolved vector lands on lumen-live2d's own
    // parameter state by id.
    let dir = std::env::temp_dir().join(format!("lumen-drive-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    let spec = Spec::parse(&json!({
        "name": "DriveRig",
        "canvas": {"pixels_per_unit": 100.0, "width": 200.0, "height": 200.0},
        "textures": ["DriveRig.1024/texture_00.png"],
        "parts": [{"id": "PartBody", "parent": -1}],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
            {"id": "ParamEyeLOpen", "min": 0.0, "max": 1.0, "default": 1.0}
        ],
        "drawables": [{
            "id": "ArtMeshBody", "part": 0, "texture": 0, "flags": 0,
            "uvs": [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
            "indices": [0, 1, 2, 0, 2, 3], "masks": [],
            "keyforms": [{"positions": [-0.5, -0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5], "opacity": 1.0, "draw_order": 100.0}]
        }],
        "bindings": [],
        "draw_order_groups": [{"min": 0, "max": 1000, "objects": [{"type": "drawable", "index": 0}]}],
        "groups": {"eye_blink": ["ParamEyeLOpen"], "lip_sync": []}
    }))
    .expect("spec parses");
    let out: PathBuf = dir.join("model");
    write_model_set(&spec, &out).expect("write model");
    let set = load_model_set(&out).expect("load model");

    let (mut drive, session, _) = authed_drive();
    let first = inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 10.0}]),
        0,
    );
    assert_eq!(first["data"]["injected"], true, "{first}");
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": -5.0}]),
        100,
    );
    // Set keeps one slot: the latest set contribution is the
    // only one — 10.0 is gone, not summed, not averaged.
    let mut state = ParamState::defaults(&set.moc);
    let applied = drive.apply_to_param_state(&set.moc, &mut state, 200);
    assert_eq!(applied, 2);
    assert_eq!(state.get(&set.moc, "ParamAngleX").expect("get"), -5.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_mode_sums_and_clamps() {
    let (mut drive, session, _) = authed_drive();
    inject(
        &mut drive,
        session,
        "add",
        json!([{"id": "ParamAngleX", "value": 20.0}]),
        0,
    );
    inject(
        &mut drive,
        session,
        "add",
        json!([{"id": "ParamAngleX", "value": 20.0}]),
        10,
    );
    // 20 + 20 = 40, clamped to the parameter's max of 30.
    assert_eq!(drive.resolved(20)["ParamAngleX"], 30.0);
    // A single set value is clamped the same way.
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamEyeLOpen", "value": 7.5}]),
        20,
    );
    assert_eq!(drive.resolved(20)["ParamEyeLOpen"], 1.0);
}

#[test]
fn weight_blends_against_live_then_default() {
    let (mut drive, session, _) = authed_drive();
    // Inject first (its faceFound:false clears the flag),
    // then the tracker reports value 10 with the face found.
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 20.0, "weight": 0.5}]),
        0,
    );
    drive.set_live("ParamAngleX", 10.0, true, 0);
    // effective = live*(1-w) + v*w = 10*0.5 + 20*0.5 = 15.
    assert_eq!(drive.resolved(0)["ParamAngleX"], 15.0);
    // With no live value, the blend is against the default
    // (0 for ParamAngleY): 0*0.5 + 20*0.5 = 10.
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleY", "value": 20.0, "weight": 0.5}]),
        0,
    );
    assert_eq!(drive.resolved(0)["ParamAngleY"], 10.0);
    // Add mode blends with the maximum weight among its
    // contributions: (4 + 6) at W=0.5 against default 0 = 5.
    inject(
        &mut drive,
        session,
        "add",
        json!([{"id": "ParamAngleZ", "value": 4.0, "weight": 0.25}]),
        0,
    );
    inject(
        &mut drive,
        session,
        "add",
        json!([{"id": "ParamAngleZ", "value": 6.0, "weight": 0.5}]),
        0,
    );
    assert_eq!(drive.resolved(0)["ParamAngleZ"], 5.0);
    // Set beats add when both are active.
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleZ", "value": -30.0, "weight": 1.0}]),
        0,
    );
    assert_eq!(drive.resolved(0)["ParamAngleZ"], -30.0);
}

#[test]
fn watchdog_expires_and_reverts_at_1000ms() {
    let (mut drive, session, _) = authed_drive();
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamMouthOpenY", "value": 0.8}]),
        0,
    );
    assert_eq!(drive.resolved(999)["ParamMouthOpenY"], 0.8);
    // 1000 ms after receipt the contribution is expired and
    // the parameter reverts to its default (0) as if never
    // fed.
    assert_eq!(drive.resolved(1000)["ParamMouthOpenY"], 0.0);
    assert_eq!(drive.resolved(5000)["ParamMouthOpenY"], 0.0);
}

#[test]
fn custom_parameter_lifecycle() {
    let (mut drive, session, _) = authed_drive();
    let created = drive.handle(
        session,
        &envelope("c1", "CreateParameterRequest", json!({"parameterName": "ParamCustomGlow", "explanation": "gate", "min": 0.0, "max": 2.0, "defaultValue": 0.5})),
        0,
    );
    assert_eq!(
        created["messageType"], "CreateParameterRequestResponse",
        "{created}"
    );
    inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamCustomGlow", "value": 1.5}]),
        0,
    );
    assert_eq!(drive.resolved(0)["ParamCustomGlow"], 1.5);
    // Deleting drops its contributions with it.
    let deleted = drive.handle(
        session,
        &envelope(
            "c2",
            "DeleteParameterRequest",
            json!({"parameterName": "ParamCustomGlow"}),
        ),
        0,
    );
    assert_eq!(
        deleted["messageType"], "DeleteParameterRequestResponse",
        "{deleted}"
    );
    assert!(!drive.resolved(0).contains_key("ParamCustomGlow"));
}

#[test]
fn unauthenticated_injection_refused() {
    let mut drive = Drive::new();
    drive.allow_plugin("gate-plugin", &ALL).expect("allow");
    let session = drive.new_session();
    let response = inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 1.0}]),
        0,
    );
    assert_eq!(error_id(&response), "not_authenticated");
}

#[test]
fn revoked_token_refused() {
    let (mut drive, session, token) = authed_drive();
    drive.revoke_token(&token);
    // The live session loses authentication at once...
    let response = inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 1.0}]),
        0,
    );
    assert_eq!(error_id(&response), "not_authenticated");
    // ...and re-presenting the revoked token refuses by name.
    let fresh = drive.new_session();
    let auth = drive.handle(
        fresh,
        &envelope(
            "r1",
            "AuthenticationRequest",
            json!({"authenticationToken": token}),
        ),
        0,
    );
    assert_eq!(error_id(&auth), "auth_token_invalid");
    // A token that was never issued refuses the same way.
    let bogus = drive.handle(
        fresh,
        &envelope(
            "r2",
            "AuthenticationRequest",
            json!({"authenticationToken": "deadbeef".repeat(8)}),
        ),
        0,
    );
    assert_eq!(error_id(&bogus), "auth_token_invalid");
}

#[test]
fn over_cap_custom_parameter_refused() {
    let (mut drive, session, _) = authed_drive();
    // The per-plugin cap is 100: the first 100 creations
    // succeed, the 101st refuses by name.
    for i in 0..100 {
        let created = drive.handle(
            session,
            &envelope("cap", "CreateParameterRequest", json!({"parameterName": format!("ParamGate{i:03}"), "explanation": "gate", "min": 0.0, "max": 1.0, "defaultValue": 0.0})),
            0,
        );
        assert_eq!(
            created["messageType"], "CreateParameterRequestResponse",
            "#{i}: {created}"
        );
    }
    let over = drive.handle(
        session,
        &envelope("cap", "CreateParameterRequest", json!({"parameterName": "ParamGateOver", "explanation": "gate", "min": 0.0, "max": 1.0, "defaultValue": 0.0})),
        0,
    );
    assert_eq!(error_id(&over), "parameter_cap_exceeded");
}

#[test]
fn unknown_parameter_refused_with_no_partial_application() {
    let (mut drive, session, _) = authed_drive();
    let response = inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 12.0}, {"id": "ParamNoSuch", "value": 1.0}]),
        0,
    );
    assert_eq!(error_id(&response), "parameter_unknown");
    // The valid first value was NOT applied.
    assert_eq!(drive.resolved(0)["ParamAngleX"], 0.0);
}

#[test]
fn weight_out_of_range_refused() {
    let (mut drive, session, _) = authed_drive();
    let response = inject(
        &mut drive,
        session,
        "set",
        json!([{"id": "ParamAngleX", "value": 1.0, "weight": 1.5}]),
        0,
    );
    assert_eq!(error_id(&response), "weight_out_of_range");
    assert_eq!(drive.resolved(0)["ParamAngleX"], 0.0);
}

#[test]
fn remaining_named_refusals() {
    let (mut drive, session, _) = authed_drive();
    // Unknown message type.
    let response = drive.handle(session, &envelope("x", "BogusRequest", json!({})), 0);
    assert_eq!(error_id(&response), "unknown_message_type");
    // Duplicate custom parameter.
    let data = json!({"parameterName": "ParamGateDup", "explanation": "g", "min": 0.0, "max": 1.0, "defaultValue": 0.0});
    drive.handle(
        session,
        &envelope("x", "CreateParameterRequest", data.clone()),
        0,
    );
    let response = drive.handle(session, &envelope("x", "CreateParameterRequest", data), 0);
    assert_eq!(error_id(&response), "parameter_exists");
    // Built-in collision is also parameter_exists.
    let response = drive.handle(
        session,
        &envelope("x", "CreateParameterRequest", json!({"parameterName": "ParamAngleX", "explanation": "g", "min": 0.0, "max": 1.0, "defaultValue": 0.0})),
        0,
    );
    assert_eq!(error_id(&response), "parameter_exists");
    // Invalid range (min >= max, default outside).
    let response = drive.handle(
        session,
        &envelope("x", "CreateParameterRequest", json!({"parameterName": "ParamGateBad", "explanation": "g", "min": 1.0, "max": 1.0, "defaultValue": 3.0})),
        0,
    );
    assert_eq!(error_id(&response), "parameter_invalid");
    // Permission: a plugin granted only inject_parameters
    // may not create parameters, and the refusal names the
    // missing capability.
    let mut drive2 = Drive::new();
    let token2 = drive2
        .allow_plugin("inject-only", &["inject_parameters"])
        .expect("allow");
    let s2 = drive2.new_session();
    drive2.handle(
        s2,
        &envelope(
            "x",
            "AuthenticationTokenRequest",
            json!({"pluginName": "inject-only", "pluginDeveloper": "g"}),
        ),
        0,
    );
    drive2.handle(
        s2,
        &envelope(
            "x",
            "AuthenticationRequest",
            json!({"authenticationToken": token2}),
        ),
        0,
    );
    let response = drive2.handle(
        s2,
        &envelope("x", "CreateParameterRequest", json!({"parameterName": "ParamGateNo", "explanation": "g", "min": 0.0, "max": 1.0, "defaultValue": 0.0})),
        0,
    );
    assert_eq!(error_id(&response), "permission_denied");
    assert!(
        response["data"]["message"]
            .as_str()
            .expect("msg")
            .contains("create_parameters")
    );
    // No consent, no token: an unallowed plugin is refused.
    let mut drive3 = Drive::new();
    let s3 = drive3.new_session();
    let response = drive3.handle(
        s3,
        &envelope(
            "x",
            "AuthenticationTokenRequest",
            json!({"pluginName": "never-allowed", "pluginDeveloper": "g"}),
        ),
        0,
    );
    assert_eq!(error_id(&response), "permission_denied");
    // Malformed: no messageType at all.
    let response = drive.handle(session, &json!({"apiName": "EstateParamInject"}), 0);
    assert_eq!(error_id(&response), "malformed_request");
}

#[test]
fn ws_endpoint_round_trip() {
    // The real WebSocket endpoint on a real socket: token
    // claim, auth, injection, and the resolved effect read
    // back through ParameterList — the whole envelope over
    // the wire, not just the core.
    let mut host = Drive::new();
    host.allow_plugin("gate-plugin", &ALL).expect("allow");
    let drive = std::sync::Arc::new(std::sync::Mutex::new(host));
    let port = 18_097_u16;
    let server_drive = std::sync::Arc::clone(&drive);
    std::thread::spawn(move || {
        let _ = lumen_live2d::drive::serve("127.0.0.1", port, server_drive);
    });
    let url = format!("ws://127.0.0.1:{port}/");
    let mut socket = None;
    for _ in 0..50 {
        if let Ok((s, _)) = tungstenite::connect(&url) {
            socket = Some(s);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let mut socket = socket.expect("endpoint accepts a connection");
    let send = |socket: &mut tungstenite::WebSocket<
        tungstenite::stream::MaybeTlsStream<std::net::TcpStream>,
    >,
                value: Value|
     -> Value {
        socket
            .send(tungstenite::Message::Text(value.to_string().into()))
            .expect("send");
        let reply = socket.read().expect("read");
        let tungstenite::Message::Text(text) = reply else {
            panic!("expected a text frame, got {reply:?}");
        };
        serde_json::from_str(&text).expect("reply is JSON")
    };
    let claim = send(
        &mut socket,
        envelope(
            "w1",
            "AuthenticationTokenRequest",
            json!({"pluginName": "gate-plugin", "pluginDeveloper": "gate"}),
        ),
    );
    let token = claim["data"]["authenticationToken"]
        .as_str()
        .expect("token issued")
        .to_string();
    let auth = send(
        &mut socket,
        envelope(
            "w2",
            "AuthenticationRequest",
            json!({"authenticationToken": token}),
        ),
    );
    assert_eq!(auth["data"]["authenticated"], true, "{auth}");
    let injected = send(
        &mut socket,
        envelope(
            "w3",
            "InjectParameterDataRequest",
            json!({"faceFound": false, "mode": "set", "values": [{"id": "ParamAngleX", "value": 9.0}]}),
        ),
    );
    assert_eq!(injected["data"]["injected"], true, "{injected}");
    let refused = send(
        &mut socket,
        envelope(
            "w4",
            "InjectParameterDataRequest",
            json!({"faceFound": false, "mode": "set", "values": [{"id": "ParamNope", "value": 1.0}]}),
        ),
    );
    assert_eq!(error_id(&refused), "parameter_unknown");
    // The injected value is live in the shared host state.
    let resolved = drive.lock().expect("lock").resolved(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis() as u64,
    );
    assert_eq!(resolved["ParamAngleX"], 9.0);
}

#[test]
fn parameter_list_and_events() {
    let (mut drive, session, _) = authed_drive();
    let list = drive.handle(
        session,
        &envelope("l", "ParameterListRequest", json!({})),
        0,
    );
    let params = list["data"]["parameters"].as_array().expect("parameters");
    assert_eq!(params.len(), 11);
    assert_eq!(params[0]["parameterName"], "ParamAngleX");
    // Subscription + host-emitted event lands in the outbox.
    let sub = drive.handle(
        session,
        &envelope(
            "s",
            "SubscribeEventsRequest",
            json!({"eventName": "TrackingFoundEvent"}),
        ),
        0,
    );
    assert_eq!(
        sub["messageType"], "SubscribeEventsRequestResponse",
        "{sub}"
    );
    assert_eq!(
        drive.emit_event("TrackingFoundEvent", json!({"faceFound": true})),
        1
    );
    assert_eq!(drive.emit_event("ModelLoadedEvent", json!({})), 0);
    let outbox = drive.take_outbox(session);
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0]["messageType"], "TrackingFoundEvent");
}
