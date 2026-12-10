//! The MCP Apps surface (SEP-1865, `io.modelcontextprotocol/ui`).
//!
//! One read-only App: the engine session + canon gate view. The
//! server advertises the Apps extension in its capabilities,
//! declares the view as an ordinary `ui://` resource carrying
//! the Apps MIME type, and links it from `engine_session_status`
//! via the tool's `_meta.ui.resourceUri`. The HTML is a single
//! self-contained file (no external origins — the resource's
//! `_meta.ui.csp` allows none) rendered from a live snapshot
//! taken at read time: every live engine session's status, pose
//! and face state (the same shapes `engine_session_status`,
//! `engine_pose` and `engine_face_state` serve) plus the canon
//! gate / resolve outcomes this process has served (`canon_gate`
//! / `canon_resolve` are stateless per call, so the handler keeps
//! a bounded in-memory roll of their verdicts for this view; the
//! tools' own results are unchanged).
//!
//! Graceful degradation is structural, not a fallback path:
//! every backing tool keeps returning its complete result as
//! ordinary text whether or not the client declared the
//! extension. The App is an enhancement for hosts that render
//! it, never the only path to the data.
//!
//! Bound: a resource read never opens a session, never steps or
//! seeks, and never pushes to a session's record log — it only
//! reads the live registry and the canon roll.

use rmcp::model::{MetaObject, Resource};
use serde_json::{Map, Value, json};

/// The Apps extension identifier (SEP-1865).
pub const UI_EXTENSION_ID: &str = "io.modelcontextprotocol/ui";

/// The one Apps resource this server serves.
pub const VIEW_URI: &str = "ui://lumen/engine-session";

/// The Apps profile MIME type the view is served as.
pub const APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

/// The settings object advertised for the extension: the MIME
/// types this server can serve as Apps.
pub fn extension_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert("mimeTypes".to_string(), json!([APP_MIME_TYPE]));
    settings
}

/// The resource-level `_meta` for the view: the Apps `ui`
/// object. The page is fully self-contained, so the CSP allows
/// no external origins of any kind and no host permissions are
/// requested.
pub fn resource_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert(
        "ui".to_string(),
        json!({
            "csp": {
                "connectDomains": [],
                "resourceDomains": [],
                "frameDomains": [],
                "baseUriDomains": [],
            },
            "permissions": {},
        }),
    );
    meta
}

/// The tool-level `_meta` linking a tool to its App resource.
pub fn tool_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert("ui".to_string(), json!({"resourceUri": VIEW_URI}));
    meta
}

/// The view as a listable resource.
pub fn view_resource() -> Resource {
    let mut resource = Resource::new(VIEW_URI, "engine-session");
    resource.title = Some("Engine session + canon gate".to_string());
    resource.description = Some(
        "Lumen's live engine sessions rendered as an MCP App: each session's \
         rig, frame, loaded clips and pose/face state, with the canon gate \
         and resolve verdicts this process has served. The same state is \
         available as ordinary text from the engine_session_status, \
         engine_pose, engine_face_state, canon_gate and canon_resolve tools."
            .to_string(),
    );
    resource.mime_type = Some(APP_MIME_TYPE.to_string());
    resource.meta = Some(resource_ui_meta());
    resource
}

/// Render the view HTML from a live snapshot payload (built by
/// the handler at read time from the session registry and the
/// canon roll).
pub fn render_view(payload: &Value) -> String {
    embed_payload(payload)
}

/// Embed a JSON payload in the page. The payload rides in a
/// `application/json` script block; `<` is escaped so a rig
/// name, handle or verdict string can never close the block
/// early.
fn embed_payload(payload: &Value) -> String {
    let raw = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    let safe = raw.replace('<', "\\u003c");
    PAGE.replace("__LUMEN_PAYLOAD__", &safe)
}

const PAGE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Lumen — engine session + canon gate</title>
<style>
  body { font-family: system-ui, sans-serif; margin: 1rem; color: #1a1a1a; }
  h1 { font-size: 1.15rem; margin: 0 0 .25rem; }
  h2 { font-size: 1rem; margin: 1.1rem 0 .4rem; }
  .sub { color: #555; font-size: .85rem; margin-bottom: .75rem; }
  .chips { display: flex; flex-wrap: wrap; gap: .4rem; margin-bottom: .9rem; }
  .chip { border: 1px solid #bbb; border-radius: 999px; padding: .15rem .6rem; font-size: .8rem; }
  table { border-collapse: collapse; width: 100%; font-size: .85rem; }
  th, td { border-bottom: 1px solid #ddd; text-align: left; padding: .3rem .45rem; vertical-align: top; }
  .pass { color: #146c2e; }
  .refused, .fail { color: #b3261e; }
  .empty { color: #555; font-size: .85rem; }
  .mono { font-family: ui-monospace, monospace; font-size: .78rem; word-break: break-all; }
</style>
</head>
<body>
<h1>Engine session + canon gate</h1>
<div class="sub" id="sub">Loading…</div>
<div class="chips" id="chips"></div>
<h2>Sessions</h2>
<div id="sessions"></div>
<h2>Canon gate / resolve roll</h2>
<div id="canon"></div>
<script type="application/json" id="lumen-data">__LUMEN_PAYLOAD__</script>
<script>
"use strict";
function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, function (c) {
    return {"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"}[c];
  });
}
function render(payload) {
  var sessions = payload.sessions || [];
  var canon = payload.canon || [];
  document.getElementById("sub").textContent =
    sessions.length + " live session(s) · " + canon.length + " canon outcome(s) on the roll";
  var chips = document.getElementById("chips");
  chips.innerHTML = "";
  sessions.forEach(function (s) {
    var st = s.status || {};
    var span = document.createElement("span");
    span.className = "chip";
    span.textContent = "session " + st.session_id + " · " + (st.rig_name || "?") +
      " · frame " + st.frame;
    chips.appendChild(span);
  });
  var box = document.getElementById("sessions");
  if (!sessions.length) {
    box.innerHTML = '<div class="empty">No live engine sessions.</div>';
  } else {
    var html = "<table><thead><tr><th>Session</th><th>Rig</th><th>Frame</th>" +
      "<th>Pose hash</th><th>Clips</th><th>Face channels</th></tr></thead><tbody>";
    sessions.forEach(function (s) {
      var st = s.status || {};
      var face = (s.face && s.face.channels) || [];
      var clips = (st.clips || []).map(function (c) { return c.name; }).join(", ");
      html += "<tr><td>" + esc(st.session_id) + "</td><td>" + esc(st.rig_name) +
        "</td><td>" + esc(st.frame) + '</td><td class="mono">' + esc(st.pose_hash) +
        "</td><td>" + esc(clips) + "</td><td>" + face.length + "</td></tr>";
    });
    box.innerHTML = html + "</tbody></table>";
  }
  var cbox = document.getElementById("canon");
  if (!canon.length) {
    cbox.innerHTML = '<div class="empty">No canon gate or resolve calls served yet.</div>';
  } else {
    var cht = "<table><thead><tr><th>Tool</th><th>Handle</th><th>Lane</th>" +
      "<th>Outcome</th><th>Detail</th></tr></thead><tbody>";
    canon.forEach(function (e) {
      cht += "<tr><td>" + esc(e.tool) + "</td><td class=\"mono\">" + esc(e.handle) +
        "</td><td>" + esc(e.caller_lane) + '</td><td class="' + esc(e.outcome) + '">' +
        esc(e.outcome) + '</td><td class="mono">' + esc(e.detail) + "</td></tr>";
    });
    cbox.innerHTML = cht + "</tbody></table>";
  }
}
var initial = JSON.parse(document.getElementById("lumen-data").textContent);
render(initial);
// MCP Apps bridge (SEP-1865): when a host renders this page, it
// answers ui/initialize over postMessage; the app may then ask
// the host to call engine_session_status and push fresh results
// back as ui/notifications/tool-result. If no host answers, the
// embedded snapshot above stands — degradation is the default.
(function () {
  if (window.parent === window) return;
  var nextId = 1;
  var pending = {};
  window.addEventListener("message", function (ev) {
    var msg = ev.data;
    if (!msg || msg.jsonrpc !== "2.0") return;
    if (msg.id != null && pending[msg.id]) {
      var done = pending[msg.id];
      delete pending[msg.id];
      done(msg.result);
    } else if (msg.method === "ui/notifications/tool-result") {
      var content = (msg.params && msg.params.content) || [];
      for (var i = 0; i < content.length; i++) {
        if (content[i].type === "text") {
          try {
            var fresh = JSON.parse(content[i].text);
            initial.sessions.forEach(function (s) {
              if (s.status && fresh.session_id === s.status.session_id) s.status = fresh;
            });
            render(initial);
          } catch (e) { /* keep the embedded snapshot */ }
        }
      }
    }
  });
  function send(method, params) {
    return new Promise(function (resolve) {
      var id = nextId++;
      pending[id] = resolve;
      window.parent.postMessage({jsonrpc: "2.0", id: id, method: method, params: params}, "*");
    });
  }
  send("ui/initialize", {
    protocolVersion: "2026-01-26",
    appInfo: {name: "lumen-engine-session", version: "1"},
    appCapabilities: {}
  }).then(function () {
    var first = initial.sessions && initial.sessions[0];
    if (!first || !first.status) return null;
    return send("tools/call", {name: "engine_session_status",
      arguments: {session_id: first.status.session_id}});
  }).then(function (result) {
    var content = (result && result.content) || [];
    for (var i = 0; i < content.length; i++) {
      if (content[i].type === "text") {
        try {
          var fresh = JSON.parse(content[i].text);
          initial.sessions.forEach(function (s) {
            if (s.status && fresh.session_id === s.status.session_id) s.status = fresh;
          });
          render(initial);
        } catch (e) { /* keep the embedded snapshot */ }
      }
    }
  }).catch(function () { /* embedded snapshot stands */ });
})();
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_settings_name_the_apps_mime_type() {
        let settings = extension_settings();
        assert_eq!(settings["mimeTypes"], json!([APP_MIME_TYPE]));
    }

    #[test]
    fn view_resource_carries_the_apps_shape() {
        let resource = view_resource();
        assert_eq!(resource.uri, VIEW_URI);
        assert_eq!(resource.mime_type.as_deref(), Some(APP_MIME_TYPE));
        let meta = resource.meta.expect("resource meta");
        let csp = &meta["ui"]["csp"];
        for key in [
            "connectDomains",
            "resourceDomains",
            "frameDomains",
            "baseUriDomains",
        ] {
            assert_eq!(csp[key], json!([]), "csp {key} must be empty");
        }
        assert_eq!(meta["ui"]["permissions"], json!({}));
    }

    #[test]
    fn payload_cannot_close_the_script_block() {
        let payload = json!({
            "sessions": [{"status": {"rig_name": "</script><script>alert(1)</script>"}}],
            "canon": [],
        });
        let page = render_view(&payload);
        // The template's own two closing tags only (JSON block +
        // bridge script); the payload's `<` arrives escaped.
        assert_eq!(page.matches("</script>").count(), 2, "{page}");
        assert!(page.contains("\\u003c/script>"));
    }
}
