use crate::platform;
use reqwest::{blocking::Client, redirect, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs, io::Read, ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub username: String,
    pub nickname: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Session {
    pub profile: Profile,
    pub token: String,
    refresh_token: String,
}

pub(crate) fn transform(bytes: &mut [u8], encrypt: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_mut_ptr() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let result = unsafe {
        if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        }
    };
    if result == 0 || output.pbData.is_null() {
        return Err("Windows 无法处理当前用户的加密数据".into());
    }
    let result = unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = bytes.to_vec();
        bytes.fill(0);
        LocalFree(output.pbData.cast());
        result
    };
    Ok(result)
}

pub(crate) fn read_secret<T: serde::de::DeserializeOwned>(file: &str) -> Result<Option<T>, String> {
    let path = platform::config_dir().map_err(|e| e.to_string())?.join(file);
    let mut bytes = match fs::File::open(path) {
        Ok(file) => read_limited(file, 128 * 1024)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut plain = transform(&mut bytes, false)?;
    let result = serde_json::from_slice(&plain).map_err(|_| "账号凭据格式无效".into());
    plain.fill(0);
    result
}

pub(crate) fn write_secret<T: Serialize>(file: &str, value: &Option<T>) -> Result<(), String> {
    let dir = platform::config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut plain = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let data = transform(&mut plain, true);
    plain.fill(0);
    platform::atomic_write(&dir.join(file), &data?).map_err(|e| e.to_string())
}

pub(crate) fn read_limited(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).map_err(|_| "读取服务响应失败".to_string())?;
    if bytes.len() as u64 > limit { return Err("服务响应超过体积上限".into()); }
    Ok(bytes)
}

pub(crate) fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(14))
        .connect_timeout(Duration::from_secs(6))
        .user_agent(concat!("WTools/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect::Policy::none())
        .build()
        .map_err(|_| "无法初始化网络连接".into())
}

pub(crate) fn response(request: reqwest::blocking::RequestBuilder) -> Result<(StatusCode, Value), String> {
    let response = request.send().map_err(|_| "无法连接服务，请稍后重试".to_string())?;
    let status = response.status();
    let bytes = read_limited(response, 2 * 1024 * 1024)?;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, value))
}

pub(crate) fn checked(result: (StatusCode, Value), fallback: &str) -> Result<Value, String> {
    let (status, value) = result;
    if status.is_success() && value.get("success").and_then(Value::as_bool) != Some(false) {
        return Ok(value);
    }
    Err(value.get("error").and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .map(|message| crate::launcher::catalog::shorten(message, 160))
        .unwrap_or_else(|| format!("{fallback} ({status})")))
}

pub(crate) fn session_from(username: &str, value: &Value) -> Result<Session, String> {
    let token = value.get("token").and_then(Value::as_str).unwrap_or("");
    let refresh = value.get("refreshToken").and_then(Value::as_str).unwrap_or("");
    if username.trim().is_empty() || username.len() > 240 || token.is_empty() || token.len() > 16_384
        || refresh.len() > 16_384
    {
        return Err("认证服务未返回有效凭据".into());
    }
    Ok(Session {
        profile: Profile { username: username.to_owned(), nickname: username.to_owned(), avatar_url: None },
        token: token.to_owned(),
        refresh_token: refresh.to_owned(),
    })
}

pub(crate) fn password_session(server: &str, username: String, password: String) -> Result<Session, String> {
    if username.trim().is_empty() || username.len() > 240 || password.is_empty() || password.len() > 2048 {
        return Err("请填写有效的账号和密码".into());
    }
    let reply = checked(response(client()?.post(format!("{server}/api/auth"))
        .json(&json!({ "uid": username, "password": password })))?, "认证失败")?;
    session_from(username.trim(), &reply)
}

pub(crate) fn refresh_session(server: &str, session: &Session) -> Result<Option<Session>, String> {
    if session.refresh_token.is_empty() { return Ok(None); }
    let raw = response(client()?.post(format!("{server}/api/auth/refresh"))
        .json(&json!({ "refreshToken": session.refresh_token })))?;
    if raw.0 == StatusCode::UNAUTHORIZED { return Ok(None); }
    let reply = checked(raw, "无法刷新账号会话")?;
    let mut updated = session_from(&session.profile.username, &reply)?;
    if updated.refresh_token.is_empty() { return Err("认证服务未返回刷新令牌".into()); }
    updated.profile = session.profile.clone();
    Ok(Some(updated))
}
