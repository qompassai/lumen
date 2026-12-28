//! param-inject/1 — the estate parameter-injection drive
//! contract, implemented natively for lumen-live2d.
//!
//! The spec of record is `param-inject-1.md` (hatch
//! `~/workspace/extraction-creation-skills-20261206/c6/schema/`):
//! a VTS-shaped WebSocket/JSON envelope, consent-token auth
//! with named refusals, per-capability permissions, a
//! parameter registry (the `estate-faceparams/1` built-ins
//! plus custom parameters, capped at 300 global / 100 per
//! plugin), `InjectParameterData` set/add semantics with
//! per-value weight blending against the live tracker value,
//! and a 1 Hz watchdog: a contribution expires 1000 ms after
//! receipt and the parameter reverts as if never fed.
//!
//! This module is the transport-agnostic core plus a minimal
//! WebSocket endpoint ([`serve`]). lumen-live2d carried no
//! WebSocket stack, so the endpoint is built on the
//! `tungstenite` crate (already in the estate cargo cache via
//! other workspace members) over a std `TcpListener`, one
//! thread per connection; the core itself takes explicit
//! clock readings (`now_ms`) so the watchdog is testable
//! without sleeping.
//!
//! Consent is a host act, never silent: a token exists only
//! after the host surface calls [`Drive::allow_plugin`] (the
//! CLI's `--allow` list is that act for the `drive` command).
//! The plugin then claims the token once via
//! `AuthenticationTokenRequest` and presents it per session
//! via `AuthenticationRequest`.
//!
//! The resolved vector is exposed in `estate-faceparams/1`
//! shape (an id → value map) and applied to a
//! [`crate::eval::ParamState`] by id via
//! [`Drive::apply_to_param_state`], exactly as a C4 tracker
//! take is consumed.
//!
//! Events (§6 of the spec): lumen-live2d's surface does carry
//! a channel here — subscribed sessions receive envelopes
//! queued by [`Drive::emit_event`], and the WebSocket
//! endpoint flushes a session's queued events after every
//! request it answers. No event is generated speculatively;
//! the host emits `TrackingFoundEvent` / `TrackingLostEvent`
//! / `ModelLoadedEvent` when its own tracker/model state
//! changes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::eval::ParamState;
use crate::moc3::Moc3Model;
use crate::{Live2dError, Live2dResult};

/// A contribution expires this many ms after receipt (the
/// spec's 1 Hz watchdog).
pub const WATCHDOG_MS: u64 = 1_000;
/// Custom-parameter cap, global (spec §4).
pub const MAX_CUSTOM_GLOBAL: usize = 300;
/// Custom-parameter cap, per plugin (spec §4).
pub const MAX_CUSTOM_PER_PLUGIN: usize = 100;
/// The default WebSocket port (spec §1).
pub const DEFAULT_PORT: u16 = 8001;

const CAP_CREATE: &str = "create_parameters";
const CAP_INJECT: &str = "inject_parameters";
const CAP_SUBSCRIBE: &str = "subscribe_events";
const ALL_CAPS: [&str; 3] = [CAP_CREATE, CAP_INJECT, CAP_SUBSCRIBE];

/// One registered parameter: range, default, and — for a
/// custom parameter — the plugin that created it.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    /// The parameter id.
    pub id: String,
    /// Inclusive minimum.
    pub min: f64,
    /// Inclusive maximum.
    pub max: f64,
    /// The default (rest) value, inside the range.
    pub default: f64,
    /// The creating plugin's name for a custom parameter;
    /// `None` for a built-in.
    pub owner: Option<String>,
}

/// One accepted injected value, stamped with the host clock.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Contribution {
    value: f64,
    weight: f64,
    at_ms: u64,
}

impl Contribution {
    fn active(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.at_ms) < WATCHDOG_MS
    }
}

#[derive(Debug, Clone)]
struct TokenRecord {
    token: String,
    plugin_name: String,
    capabilities: HashSet<String>,
    revoked: bool,
    claimed: bool,
}

#[derive(Debug, Default)]
struct Session {
    plugin_name: Option<String>,
    capabilities: HashSet<String>,
    subscriptions: HashSet<String>,
    outbox: Vec<Value>,
}

/// The drive host: registry, tokens, sessions, live tracker
/// values, and unexpired contributions. All state is behind
/// this one struct; the WebSocket endpoint shares it through
/// an `Arc<Mutex<Drive>>`.
#[derive(Debug)]
pub struct Drive {
    params: Vec<ParamDef>,
    tokens: HashMap<String, TokenRecord>,
    sessions: HashMap<u64, Session>,
    next_session: u64,
    token_counter: u64,
    set_contribs: HashMap<String, Contribution>,
    add_contribs: HashMap<String, Vec<Contribution>>,
    live: HashMap<String, (f64, u64)>,
    face_found: bool,
}

impl Default for Drive {
    fn default() -> Drive {
        Drive::new()
    }
}

/// The `estate-faceparams/1` built-ins, fixed by spec §4.
fn builtins() -> Vec<ParamDef> {
    let rows: [(&str, f64, f64, f64); 11] = [
        ("ParamAngleX", -30.0, 30.0, 0.0),
        ("ParamAngleY", -30.0, 30.0, 0.0),
        ("ParamAngleZ", -30.0, 30.0, 0.0),
        ("ParamEyeLOpen", 0.0, 1.0, 1.0),
        ("ParamEyeROpen", 0.0, 1.0, 1.0),
        ("ParamEyeBallX", -1.0, 1.0, 0.0),
        ("ParamEyeBallY", -1.0, 1.0, 0.0),
        ("ParamBrowLY", -1.0, 1.0, 0.0),
        ("ParamBrowRY", -1.0, 1.0, 0.0),
        ("ParamMouthOpenY", 0.0, 1.0, 0.0),
        ("ParamMouthForm", -1.0, 1.0, 0.0),
    ];
    rows.iter()
        .map(|(id, min, max, default)| ParamDef {
            id: (*id).to_string(),
            min: *min,
            max: *max,
            default: *default,
            owner: None,
        })
        .collect()
}

fn now_wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn err_response(request_id: &Value, error_id: &str, message: impl Into<String>) -> Value {
    json!({
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": "APIError",
        "data": {"errorID": error_id, "message": message.into()},
    })
}

fn ok_response(request_id: &Value, message_type: &str, data: Value) -> Value {
    json!({
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": format!("{message_type}Response"),
        "data": data,
    })
}

fn valid_param_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Drive {
    /// A drive host with only the built-in registry.
    pub fn new() -> Drive {
        Drive {
            params: builtins(),
            tokens: HashMap::new(),
            sessions: HashMap::new(),
            next_session: 1,
            token_counter: 0,
            set_contribs: HashMap::new(),
            add_contribs: HashMap::new(),
            live: HashMap::new(),
            face_found: false,
        }
    }

    /// The host's consent act: allow one named plugin and
    /// mint its token (256 bits, from a SHA-256 over the
    /// plugin name, a host counter, the wall clock, and the
    /// process id). The token is issued to the plugin exactly
    /// once, when it next sends `AuthenticationTokenRequest`.
    /// Granting a capability the spec does not name is a
    /// host-side programming error and is refused by name.
    pub fn allow_plugin(
        &mut self,
        plugin_name: &str,
        capabilities: &[&str],
    ) -> Live2dResult<String> {
        for cap in capabilities {
            if !ALL_CAPS.contains(cap) {
                return Err(Live2dError::new(
                    "LMN-L2D-010",
                    format!("unknown capability '{cap}'"),
                ));
            }
        }
        self.token_counter += 1;
        let mut hasher = Sha256::new();
        hasher.update(plugin_name.as_bytes());
        hasher.update(self.token_counter.to_be_bytes());
        hasher.update(now_wall_ms().to_be_bytes());
        hasher.update(std::process::id().to_be_bytes());
        let token = format!("{:x}", hasher.finalize());
        self.tokens.insert(
            token.clone(),
            TokenRecord {
                token: token.clone(),
                plugin_name: plugin_name.to_string(),
                capabilities: capabilities.iter().map(|c| (*c).to_string()).collect(),
                revoked: false,
                claimed: false,
            },
        );
        Ok(token)
    }

    /// Revokes one token (host act, or a plugin revoking its
    /// own through `RevokeAuthenticationRequest`). Sessions
    /// authenticated with it lose authentication at once.
    pub fn revoke_token(&mut self, token: &str) {
        if let Some(record) = self.tokens.get_mut(token) {
            record.revoked = true;
        }
        // Sessions re-validate against the token table on
        // every call; see `authenticated_plugin`.
    }

    /// Opens a session and returns its id. A session starts
    /// unauthenticated.
    pub fn new_session(&mut self) -> u64 {
        let id = self.next_session;
        self.next_session += 1;
        self.sessions.insert(id, Session::default());
        id
    }

    /// Closes a session, dropping its subscriptions.
    pub fn close_session(&mut self, session: u64) {
        self.sessions.remove(&session);
    }

    /// Feeds the host's live tracker value for one parameter
    /// (the C4 side of the seam). A live value counts only
    /// while the face is found and the value is fresh
    /// (inside the watchdog window).
    pub fn set_live(&mut self, id: &str, value: f64, face_found: bool, now_ms: u64) {
        self.face_found = face_found;
        if let Some(def) = self.params.iter().find(|p| p.id == id) {
            let clamped = value.clamp(def.min, def.max);
            self.live.insert(id.to_string(), (clamped, now_ms));
        }
    }

    fn param(&self, id: &str) -> Option<&ParamDef> {
        self.params.iter().find(|p| p.id == id)
    }

    fn session_plugin(&self, session: u64) -> Option<String> {
        self.sessions.get(&session)?.plugin_name.clone()
    }

    /// The plugin a session is authenticated as, re-validated
    /// against the token table on every call so a revocation
    /// takes effect immediately.
    fn authenticated_plugin(&self, session: u64) -> Option<String> {
        let name = self.session_plugin(session)?;
        let caps = self.sessions.get(&session)?.capabilities.clone();
        let still_valid = self.tokens.values().any(|record| {
            record.plugin_name == name && !record.revoked && record.capabilities == caps
        });
        if still_valid { Some(name) } else { None }
    }

    fn require_cap(&self, session: u64, request_id: &Value, cap: &str) -> Result<String, Value> {
        let Some(plugin) = self.authenticated_plugin(session) else {
            return Err(err_response(
                request_id,
                "not_authenticated",
                "session is not authenticated",
            ));
        };
        let session_rec = self.sessions.get(&session).expect("session exists");
        if !session_rec.capabilities.contains(cap) {
            return Err(err_response(
                request_id,
                "permission_denied",
                format!("missing capability '{cap}'"),
            ));
        }
        Ok(plugin)
    }

    /// Handles one envelope for one session at host-clock
    /// reading `now_ms`, returning the response envelope.
    /// Refusals are `APIError` envelopes with the spec's
    /// named `errorID`s — never a panic, never silent.
    pub fn handle(&mut self, session: u64, request: &Value, now_ms: u64) -> Value {
        self.sessions.entry(session).or_default();
        if session >= self.next_session {
            self.next_session = session + 1;
        }
        let request_id = request.get("requestID").cloned().unwrap_or(Value::Null);
        let Some(message_type) = request.get("messageType").and_then(Value::as_str) else {
            return err_response(&request_id, "malformed_request", "missing messageType");
        };
        let data = request.get("data").cloned().unwrap_or(Value::Null);
        match message_type {
            "AuthenticationTokenRequest" => self.handle_token_request(session, &request_id, &data),
            "AuthenticationRequest" => self.handle_auth(session, &request_id, &data),
            "RevokeAuthenticationRequest" => self.handle_revoke(session, &request_id, &data),
            "CreateParameterRequest" => {
                self.handle_create(session, &request_id, &data, message_type)
            }
            "DeleteParameterRequest" => {
                self.handle_delete(session, &request_id, &data, message_type)
            }
            "ParameterListRequest" => match self.require_cap(session, &request_id, CAP_INJECT) {
                Err(e) => e,
                Ok(_) => {
                    let list: Vec<Value> = self
                        .params
                        .iter()
                        .map(|p| {
                            json!({
                                "parameterName": p.id,
                                "min": p.min,
                                "max": p.max,
                                "defaultValue": p.default,
                                "custom": p.owner.is_some(),
                            })
                        })
                        .collect();
                    ok_response(&request_id, message_type, json!({"parameters": list}))
                }
            },
            "InjectParameterDataRequest" => {
                self.handle_inject(session, &request_id, &data, message_type, now_ms)
            }
            "SubscribeEventsRequest" => {
                match self.require_cap(session, &request_id, CAP_SUBSCRIBE) {
                    Err(e) => e,
                    Ok(_) => {
                        let mut names: Vec<String> = Vec::new();
                        if let Some(name) = data.get("eventName").and_then(Value::as_str) {
                            names.push(name.to_string());
                        }
                        if let Some(arr) = data.get("eventNames").and_then(Value::as_array) {
                            names.extend(arr.iter().filter_map(|v| v.as_str().map(str::to_string)));
                        }
                        let subscribe = data
                            .get("subscribe")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let rec = self.sessions.get_mut(&session).expect("session exists");
                        for name in names {
                            if subscribe {
                                rec.subscriptions.insert(name);
                            } else {
                                rec.subscriptions.remove(&name);
                            }
                        }
                        ok_response(&request_id, message_type, json!({}))
                    }
                }
            }
            other => err_response(
                &request_id,
                "unknown_message_type",
                format!("unknown messageType '{other}'"),
            ),
        }
    }

    fn handle_token_request(&mut self, _session: u64, request_id: &Value, data: &Value) -> Value {
        let Some(name) = data.get("pluginName").and_then(Value::as_str) else {
            return err_response(request_id, "malformed_request", "missing pluginName");
        };
        let found = self
            .tokens
            .values_mut()
            .find(|r| r.plugin_name == name && !r.revoked && !r.claimed);
        match found {
            Some(record) => {
                record.claimed = true;
                let token = record.token.clone();
                ok_response(
                    request_id,
                    "AuthenticationToken",
                    json!({"authenticationToken": token}),
                )
            }
            None => err_response(
                request_id,
                "permission_denied",
                format!("host has not allowed plugin '{name}'"),
            ),
        }
    }

    fn handle_auth(&mut self, session: u64, request_id: &Value, data: &Value) -> Value {
        let token = data
            .get("authenticationToken")
            .and_then(Value::as_str)
            .or_else(|| data.get("token").and_then(Value::as_str));
        let Some(token) = token else {
            return err_response(
                request_id,
                "malformed_request",
                "missing authenticationToken",
            );
        };
        match self.tokens.get(token) {
            Some(record) if !record.revoked => {
                let rec = self.sessions.get_mut(&session).expect("session exists");
                rec.plugin_name = Some(record.plugin_name.clone());
                rec.capabilities = record.capabilities.clone();
                ok_response(
                    request_id,
                    "Authentication",
                    json!({"authenticated": true, "pluginName": record.plugin_name}),
                )
            }
            _ => err_response(
                request_id,
                "auth_token_invalid",
                "token is unknown or revoked",
            ),
        }
    }

    fn handle_revoke(&mut self, session: u64, request_id: &Value, data: &Value) -> Value {
        // A plugin revokes its own token; the host revokes any
        // token through `revoke_token`. Either way the named
        // token (or the session's own) dies here.
        let own_plugin = self.session_plugin(session);
        let token_arg = data
            .get("authenticationToken")
            .and_then(Value::as_str)
            .map(str::to_string);
        let target = self.tokens.values().find(|r| {
            token_arg.as_deref() == Some(r.token.as_str())
                || (token_arg.is_none() && Some(&r.plugin_name) == own_plugin.as_ref())
        });
        match target {
            Some(record) => {
                let token = record.token.clone();
                self.revoke_token(&token);
                if let Some(rec) = self.sessions.get_mut(&session) {
                    rec.plugin_name = None;
                    rec.capabilities.clear();
                }
                ok_response(request_id, "RevokeAuthentication", json!({"revoked": true}))
            }
            None => err_response(request_id, "auth_token_invalid", "no live token to revoke"),
        }
    }

    fn handle_create(
        &mut self,
        session: u64,
        request_id: &Value,
        data: &Value,
        message_type: &str,
    ) -> Value {
        let plugin = match self.require_cap(session, request_id, CAP_CREATE) {
            Err(e) => return e,
            Ok(p) => p,
        };
        let name = data.get("parameterName").and_then(Value::as_str);
        let (min, max, default) = (
            data.get("min").and_then(Value::as_f64),
            data.get("max").and_then(Value::as_f64),
            data.get("defaultValue").and_then(Value::as_f64),
        );
        let (Some(name), Some(min), Some(max), Some(default)) = (name, min, max, default) else {
            return err_response(
                request_id,
                "malformed_request",
                "CreateParameterRequest needs parameterName, min, max, defaultValue",
            );
        };
        if self.param(name).is_some() {
            return err_response(
                request_id,
                "parameter_exists",
                format!("parameter '{name}' already exists"),
            );
        }
        if !valid_param_name(name)
            || min >= max
            || !(min..=max).contains(&default)
            || !min.is_finite()
            || !max.is_finite()
            || !default.is_finite()
        {
            return err_response(
                request_id,
                "parameter_invalid",
                format!("parameter '{name}' has an invalid name or range"),
            );
        }
        let global_custom = self.params.iter().filter(|p| p.owner.is_some()).count();
        let mine = self
            .params
            .iter()
            .filter(|p| p.owner.as_deref() == Some(plugin.as_str()))
            .count();
        if global_custom >= MAX_CUSTOM_GLOBAL || mine >= MAX_CUSTOM_PER_PLUGIN {
            return err_response(
                request_id,
                "parameter_cap_exceeded",
                format!(
                    "custom parameter cap exceeded (global {global_custom}/{MAX_CUSTOM_GLOBAL}, plugin {mine}/{MAX_CUSTOM_PER_PLUGIN})"
                ),
            );
        }
        self.params.push(ParamDef {
            id: name.to_string(),
            min,
            max,
            default,
            owner: Some(plugin),
        });
        ok_response(request_id, message_type, json!({"parameterName": name}))
    }

    fn handle_delete(
        &mut self,
        session: u64,
        request_id: &Value,
        data: &Value,
        message_type: &str,
    ) -> Value {
        let plugin = match self.require_cap(session, request_id, CAP_CREATE) {
            Err(e) => return e,
            Ok(p) => p,
        };
        let Some(name) = data.get("parameterName").and_then(Value::as_str) else {
            return err_response(request_id, "malformed_request", "missing parameterName");
        };
        match self.param(name) {
            None => err_response(
                request_id,
                "parameter_unknown",
                format!("unknown parameter '{name}'"),
            ),
            Some(def) if def.owner.as_deref() != Some(plugin.as_str()) => err_response(
                request_id,
                "permission_denied",
                format!("parameter '{name}' was not created by this plugin"),
            ),
            Some(_) => {
                self.params.retain(|p| p.id != name);
                self.set_contribs.remove(name);
                self.add_contribs.remove(name);
                self.live.remove(name);
                ok_response(request_id, message_type, json!({"parameterName": name}))
            }
        }
    }

    fn handle_inject(
        &mut self,
        session: u64,
        request_id: &Value,
        data: &Value,
        message_type: &str,
        now_ms: u64,
    ) -> Value {
        if let Err(e) = self.require_cap(session, request_id, CAP_INJECT) {
            return e;
        }
        let mode = data.get("mode").and_then(Value::as_str).unwrap_or("set");
        if mode != "set" && mode != "add" {
            return err_response(
                request_id,
                "malformed_request",
                format!("unknown injection mode '{mode}'"),
            );
        }
        if let Some(found) = data.get("faceFound").and_then(Value::as_bool) {
            self.face_found = found;
        }
        let Some(values) = data.get("values").and_then(Value::as_array) else {
            return err_response(request_id, "malformed_request", "missing values array");
        };
        // Validate the whole request before applying any of
        // it: an unknown id or a bad weight refuses the whole
        // request with no partial application (spec §5).
        let mut parsed: Vec<(String, f64, f64)> = Vec::with_capacity(values.len());
        for entry in values {
            let (Some(id), Some(value)) = (
                entry.get("id").and_then(Value::as_str),
                entry.get("value").and_then(Value::as_f64),
            ) else {
                return err_response(
                    request_id,
                    "malformed_request",
                    "each value needs an id and a numeric value",
                );
            };
            let weight = entry.get("weight").and_then(Value::as_f64).unwrap_or(1.0);
            if !(0.0..=1.0).contains(&weight) {
                return err_response(
                    request_id,
                    "weight_out_of_range",
                    format!("weight {weight} for '{id}' is outside 0..=1"),
                );
            }
            let Some(def) = self.param(id) else {
                return err_response(
                    request_id,
                    "parameter_unknown",
                    format!("unknown parameter '{id}'"),
                );
            };
            parsed.push((id.to_string(), value.clamp(def.min, def.max), weight));
        }
        for (id, value, weight) in parsed {
            let contribution = Contribution {
                value,
                weight,
                at_ms: now_ms,
            };
            if mode == "set" {
                self.set_contribs.insert(id, contribution);
            } else {
                self.add_contribs.entry(id).or_default().push(contribution);
            }
        }
        ok_response(request_id, message_type, json!({"injected": true}))
    }

    /// The resolved parameter vector at `now_ms`, in
    /// `estate-faceparams/1` shape (an id → value map over
    /// every registered parameter). Expired contributions
    /// are dropped as a side effect.
    pub fn resolved(&mut self, now_ms: u64) -> BTreeMap<String, f64> {
        self.set_contribs.retain(|_, c| c.active(now_ms));
        for contribs in self.add_contribs.values_mut() {
            contribs.retain(|c| c.active(now_ms));
        }
        self.add_contribs.retain(|_, c| !c.is_empty());
        let mut out = BTreeMap::new();
        for def in &self.params {
            let live = match self.live.get(&def.id) {
                Some((value, at))
                    if self.face_found && now_ms.saturating_sub(*at) < WATCHDOG_MS =>
                {
                    *value
                }
                _ => def.default,
            };
            let effective = if let Some(c) = self.set_contribs.get(&def.id) {
                live * (1.0 - c.weight) + c.value * c.weight
            } else if let Some(contribs) = self.add_contribs.get(&def.id) {
                let total: f64 = contribs.iter().map(|c| c.value).sum();
                let total = total.clamp(def.min, def.max);
                let w = contribs.iter().map(|c| c.weight).fold(0.0_f64, f64::max);
                live * (1.0 - w) + total * w
            } else {
                live
            };
            out.insert(def.id.clone(), effective.clamp(def.min, def.max));
        }
        out
    }

    /// Applies the resolved vector to a model's parameter
    /// state, by id; registry parameters the model does not
    /// carry are skipped. Returns how many were applied.
    pub fn apply_to_param_state(
        &mut self,
        model: &Moc3Model,
        state: &mut ParamState,
        now_ms: u64,
    ) -> usize {
        let vector = self.resolved(now_ms);
        let mut applied = 0;
        for (id, value) in &vector {
            if model.parameter_index(id).is_some() {
                state
                    .set(model, id, *value as f32)
                    .expect("id was checked against the model");
                applied += 1;
            }
        }
        applied
    }

    /// Queues one §6 event envelope to every session
    /// subscribed to it, and returns how many sessions were
    /// queued. The WebSocket endpoint flushes each session's
    /// queue after answering its next request; a host driving
    /// the core directly drains with [`Drive::take_outbox`].
    pub fn emit_event(&mut self, event_name: &str, data: Value) -> usize {
        let envelope = json!({
            "apiName": "EstateParamInject",
            "apiVersion": "1.0",
            "requestID": Value::Null,
            "messageType": event_name,
            "data": data,
        });
        let mut queued = 0;
        for session in self.sessions.values_mut() {
            if session.subscriptions.contains(event_name) {
                session.outbox.push(envelope.clone());
                queued += 1;
            }
        }
        queued
    }

    /// Drains one session's queued event envelopes.
    pub fn take_outbox(&mut self, session: u64) -> Vec<Value> {
        self.sessions
            .get_mut(&session)
            .map(|s| std::mem::take(&mut s.outbox))
            .unwrap_or_default()
    }

    /// The registered parameters, built-ins first.
    pub fn parameters(&self) -> &[ParamDef] {
        &self.params
    }
}

/// Runs the WebSocket endpoint (spec §1): JSON text frames
/// on `host:port`, one thread per connection, all
/// connections sharing `drive`. Blocks until the listener
/// fails; intended as the `drive` CLI command's whole job.
pub fn serve(host: &str, port: u16, drive: Arc<Mutex<Drive>>) -> Live2dResult<()> {
    let listener = std::net::TcpListener::bind((host, port)).map_err(|error| {
        Live2dError::new("LMN-L2D-011", format!("cannot bind {host}:{port}: {error}"))
    })?;
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = Arc::clone(&drive);
        std::thread::spawn(move || {
            let _ = serve_connection(stream, shared);
        });
    }
    Ok(())
}

fn serve_connection(
    stream: std::net::TcpStream,
    drive: Arc<Mutex<Drive>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut socket = tungstenite::accept(stream)?;
    let session = {
        let mut guard = drive.lock().expect("drive lock");
        guard.new_session()
    };
    while let Ok(message) = socket.read() {
        match message {
            tungstenite::Message::Text(text) => {
                let parsed: Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) => {
                        let response = err_response(
                            &Value::Null,
                            "malformed_request",
                            "frame is not valid JSON",
                        );
                        socket.send(tungstenite::Message::Text(response.to_string().into()))?;
                        continue;
                    }
                };
                let (response, events) = {
                    let mut guard = drive.lock().expect("drive lock");
                    let response = guard.handle(session, &parsed, now_wall_ms());
                    let events = guard.take_outbox(session);
                    (response, events)
                };
                socket.send(tungstenite::Message::Text(response.to_string().into()))?;
                for event in events {
                    socket.send(tungstenite::Message::Text(event.to_string().into()))?;
                }
            }
            tungstenite::Message::Ping(payload) => {
                socket.send(tungstenite::Message::Pong(payload))?;
            }
            tungstenite::Message::Close(_) => break,
            _ => {}
        }
    }
    drive.lock().expect("drive lock").close_session(session);
    Ok(())
}

/// A JSON object builder for request envelopes in tests and
/// host tooling: `{apiName, apiVersion, requestID,
/// messageType, data}` with `data` defaulting to `{}`.
pub fn envelope(request_id: &str, message_type: &str, data: Value) -> Value {
    let mut object = Map::new();
    object.insert("apiName".to_string(), json!("EstateParamInject"));
    object.insert("apiVersion".to_string(), json!("1.0"));
    object.insert("requestID".to_string(), json!(request_id));
    object.insert("messageType".to_string(), json!(message_type));
    object.insert("data".to_string(), data);
    Value::Object(object)
}
