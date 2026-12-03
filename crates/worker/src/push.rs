//! Notifications for phones whose app is closed, through Firebase Cloud
//! Messaging (its HTTP v1 API).
//!
//! An app that is running keeps its gateway connection and makes its own
//! notifications, so only the sessions without one get a push. The server
//! cannot read the messages (they are encrypted on the sender's device):
//! what reaches the phone is who wrote, and where, never what.
//!
//! Firebase is reached with the key of a service account of the Firebase
//! project, the secret `FCM_SERVICE_ACCOUNT` (the JSON file the Firebase
//! console gives, whole). Without it nothing is sent, and nothing fails.

use std::cell::RefCell;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use worker::js_sys::{self, Array, Object, Reflect, Uint8Array};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::wasm_bindgen_futures::JsFuture;
use worker::{Env, Fetch, Headers, Method, Request, RequestInit};

use crate::Hub;
use crate::db::RowExt;
use crate::params;
use crate::routes::Req;
use crate::state::State;
use crate::util::{ApiResult, fail, now};

const SECRET: &str = "FCM_SERVICE_ACCOUNT";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// One notification waiting to go, once the request is answered.
pub struct Push {
    pub token: String,
    pub data: Value,
}

thread_local! {
    /// Google's access token and when it stops working (ms). Lost when the
    /// object sleeps, which only costs one more exchange.
    static ACCESS: RefCell<Option<(String, i64)>> = const { RefCell::new(None) };
}

// ------------------------------------------------------------------ routes

/// PUT /api/push {token}: where Firebase reaches this session's phone app.
/// One per session; a token another session had moves to this one (the
/// same phone signed in again).
pub fn register(st: &mut State, q: &mut Req) -> ApiResult {
    let token = q.get("token").and_then(Value::as_str).unwrap_or("").trim();
    if token.is_empty() || token.len() > 4096 {
        return fail(400, "Token inválido");
    }
    st.db.run(
        "DELETE FROM push_tokens WHERE session = ? OR token = ?",
        params![q.token_hash, token],
    )?;
    st.db.run(
        "INSERT INTO push_tokens(token, user_id, session, created) VALUES(?, ?, ?, ?)",
        params![token, q.uid, q.token_hash, now()],
    )?;
    Ok(json!({ "ok": true }))
}

/// DELETE /api/push: this session's phone stops getting them.
pub fn unregister(st: &mut State, q: &mut Req) -> ApiResult {
    st.db.run(
        "DELETE FROM push_tokens WHERE session = ?",
        params![q.token_hash],
    )?;
    Ok(json!({ "ok": true }))
}

// ------------------------------------------------------------------ queueing

impl State {
    /// Queues the notification of a new message in a direct conversation,
    /// for its other members whose phone app is closed.
    pub fn push_message(&mut self, cid: i64, author: i64, files: bool) -> ApiResult<()> {
        if self.var(SECRET).is_empty() {
            return Ok(());
        }
        let rows = self.db.all(
            "SELECT p.token, p.session, p.user_id FROM push_tokens p
             JOIN dm_members d ON d.user_id = p.user_id
             JOIN sessions s ON s.token_hash = p.session
             WHERE d.channel_id = ? AND p.user_id != ?",
            params![cid, author],
        )?;
        if rows.is_empty() {
            return Ok(());
        }
        let name = self
            .db
            .get(
                "SELECT display_name FROM users WHERE id = ?",
                params![author],
            )?
            .map(|r| r.str("display_name").to_owned())
            .unwrap_or_default();
        let launch = json!({ "type": "home", "channelId": cid }).to_string();
        for r in rows {
            let uid = r.int("user_id");
            // Its app is running, with its connection: it notifies itself.
            if self
                .conns_of(uid)
                .iter()
                .any(|s| s.token_hash == r.str("session"))
            {
                continue;
            }
            if self.blocked_between(author, uid)? {
                continue;
            }
            self.push.push(Push {
                token: r.str("token").to_owned(),
                data: json!({
                    "title": name,
                    "files": if files { "1" } else { "0" },
                    "launch": launch,
                    "channel": cid.to_string(),
                }),
            });
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ sending

struct Account {
    email: String,
    key: String,
    project: String,
}

fn account(env: &Env) -> Option<Account> {
    let raw = env.secret(SECRET).ok()?.to_string();
    let v: Value = serde_json::from_str(&raw).ok()?;
    Some(Account {
        email: v["client_email"].as_str()?.to_owned(),
        key: v["private_key"].as_str()?.to_owned(),
        project: v["project_id"].as_str()?.to_owned(),
    })
}

/// Sends what the request queued. Waits on the network, so the chat's state
/// is not held meanwhile.
pub async fn send(hub: &Hub, list: Vec<Push>) {
    if list.is_empty() {
        return;
    }
    let Some(acc) = account(&hub.env) else {
        worker::console_error!("push: o segredo {SECRET} não é um JSON de conta de serviço");
        return;
    };
    let Some(access) = access_token(&acc).await else {
        return;
    };
    let url = format!(
        "https://fcm.googleapis.com/v1/projects/{}/messages:send",
        acc.project
    );
    for p in list {
        let body = json!({ "message": {
            "token": p.token,
            "data": p.data,
            // Delivered at once, even to a phone saving battery; kept a day
            // for one that is off.
            "android": { "priority": "high", "ttl": "86400s" },
        }});
        match post(&url, "application/json", &body.to_string(), Some(&access)).await {
            Ok((200, _)) => {}
            Ok((status, v)) => {
                let text = v.to_string();
                // The app was uninstalled, or its token replaced.
                if text.contains("UNREGISTERED")
                    || (status == 400 && text.contains("registration token"))
                {
                    if let Ok(st) = hub.st.try_borrow() {
                        let _ = st
                            .db
                            .run("DELETE FROM push_tokens WHERE token = ?", params![p.token]);
                    }
                } else {
                    if status == 401 {
                        ACCESS.with(|a| *a.borrow_mut() = None);
                    }
                    worker::console_error!("push: FCM respondeu {status}: {text}");
                }
            }
            Err(e) => worker::console_error!("push: {e}"),
        }
    }
}

/// Google's access token for the service account, from a JWT it signs.
async fn access_token(acc: &Account) -> Option<String> {
    let t = now();
    if let Some(tok) = ACCESS.with(|a| {
        a.borrow()
            .as_ref()
            .filter(|(_, until)| *until > t + 60_000)
            .map(|(tok, _)| tok.clone())
    }) {
        return Some(tok);
    }
    let iat = t / 1000;
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = URL_SAFE_NO_PAD.encode(
        json!({
            "iss": acc.email,
            "scope": SCOPE,
            "aud": TOKEN_URL,
            "iat": iat,
            "exp": iat + 3600,
        })
        .to_string(),
    );
    let input = format!("{header}.{claims}");
    let der = match pem_der(&acc.key) {
        Some(d) => d,
        None => {
            worker::console_error!("push: a private_key da conta de serviço não é um PEM");
            return None;
        }
    };
    let sig = match sign_rs256(&der, input.as_bytes()).await {
        Ok(s) => s,
        Err(e) => {
            worker::console_error!("push: assinando: {e:?}");
            return None;
        }
    };
    let jwt = format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig));
    let form =
        format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={jwt}");
    match post(TOKEN_URL, "application/x-www-form-urlencoded", &form, None).await {
        Ok((200, v)) => {
            let tok = v["access_token"].as_str()?.to_owned();
            let secs = v["expires_in"].as_i64().unwrap_or(3600);
            ACCESS.with(|a| *a.borrow_mut() = Some((tok.clone(), t + secs * 1000)));
            Some(tok)
        }
        Ok((status, v)) => {
            worker::console_error!("push: o Google recusou a conta de serviço ({status}): {v}");
            None
        }
        Err(e) => {
            worker::console_error!("push: {e}");
            None
        }
    }
}

/// The key inside a "-----BEGIN PRIVATE KEY-----" block (PKCS#8).
fn pem_der(pem: &str) -> Option<Vec<u8>> {
    let b64: String = pem
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .flat_map(|l| l.trim().chars())
        .collect();
    STANDARD.decode(b64).ok().filter(|d| !d.is_empty())
}

/// RSASSA-PKCS1-v1_5 with SHA-256, by the runtime's WebCrypto.
async fn sign_rs256(der: &[u8], data: &[u8]) -> Result<Vec<u8>, JsValue> {
    let crypto = Reflect::get(&js_sys::global(), &"crypto".into())?;
    let subtle = Reflect::get(&crypto, &"subtle".into())?;
    let alg = Object::new();
    Reflect::set(&alg, &"name".into(), &"RSASSA-PKCS1-v1_5".into())?;
    Reflect::set(&alg, &"hash".into(), &"SHA-256".into())?;
    let usages = Array::new();
    usages.push(&"sign".into());
    let args = Array::new();
    for a in [
        JsValue::from_str("pkcs8"),
        Uint8Array::from(der).into(),
        alg.clone().into(),
        JsValue::FALSE,
        usages.into(),
    ] {
        args.push(&a);
    }
    let import: js_sys::Function = Reflect::get(&subtle, &"importKey".into())?.dyn_into()?;
    let key = JsFuture::from(
        import
            .apply(&subtle, &args)?
            .dyn_into::<js_sys::Promise>()?,
    )
    .await?;
    let sign: js_sys::Function = Reflect::get(&subtle, &"sign".into())?.dyn_into()?;
    let out = sign.call3(&subtle, &alg, &key, &Uint8Array::from(data).into())?;
    let buf = JsFuture::from(out.dyn_into::<js_sys::Promise>()?).await?;
    Ok(Uint8Array::new(&buf).to_vec())
}

async fn post(
    url: &str,
    kind: &str,
    body: &str,
    bearer: Option<&str>,
) -> worker::Result<(u16, Value)> {
    let headers = Headers::new();
    headers.set("Content-Type", kind)?;
    if let Some(b) = bearer {
        headers.set("Authorization", &format!("Bearer {b}"))?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(body)));
    let mut res = Fetch::Request(Request::new_with_init(url, &init)?)
        .send()
        .await?;
    let status = res.status_code();
    let v = res.json().await.unwrap_or(Value::Null);
    Ok((status, v))
}
