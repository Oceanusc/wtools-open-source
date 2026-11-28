use reqwest::Url;
use serde_json::Value;
use std::{ffi::c_void, ptr::{null, null_mut}, time::{Duration, Instant}};
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);

impl Handle {
    fn new(ptr: *mut c_void) -> Result<Self, String> {
        if ptr.is_null() { Err(network_error()) } else { Ok(Self(ptr)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0); }
    }
}

pub struct Socket {
    handle: Handle,
    _connection: Handle,
    _session: Handle,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn network_error() -> String {
    format!("连接同步服务失败 ({})", std::io::Error::last_os_error())
}

impl Socket {
    pub fn connect(url: &Url) -> Result<Self, String> {
        let host = url.host_str().ok_or("同步服务器地址无效")?;
        let port = url.port_or_known_default().ok_or("同步服务器端口无效")?;
        let agent = wide(concat!("WTools/", env!("CARGO_PKG_VERSION")));
        let host = wide(host);
        let method = wide("GET");
        let root = wide("/");
        unsafe {
            let session = Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
            if WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 9000) == 0 {
                return Err(network_error());
            }
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
            let flags = if url.scheme() == "https" { WINHTTP_FLAG_SECURE } else { 0 };
            let request = Handle::new(WinHttpOpenRequest(connection.0, method.as_ptr(), root.as_ptr(), null(), null(), null(), flags))?;
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            if WinHttpSetOption(request.0, WINHTTP_OPTION_REDIRECT_POLICY, (&policy as *const u32).cast(), 4) == 0
                || WinHttpSetOption(request.0, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0) == 0
                || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(request.0, null_mut()) == 0
            {
                return Err(network_error());
            }
            let handle = Handle::new(WinHttpWebSocketCompleteUpgrade(request.0, 0))?;
            Ok(Self { handle, _connection: connection, _session: session })
        }
    }

    pub fn send(&self, value: &Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        let status = unsafe { WinHttpWebSocketSend(self.handle.0, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, bytes.as_ptr().cast(), bytes.len() as u32) };
        if status != 0 { return Err(format!("同步数据发送失败 ({status})")); }
        Ok(())
    }

    pub fn receive(&self) -> Result<Value, String> {
        let mut buffer = [0u8; 16 * 1024];
        let mut bytes = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(18);
        loop {
            let mut received = 0;
            let mut kind = 0;
            let status = unsafe {
                WinHttpWebSocketReceive(self.handle.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut received, &mut kind)
            };
            if status != 0 || Instant::now() >= deadline {
                return Err(format!("等待同步服务响应失败 ({status})"));
            }
            if kind == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                return Err("同步服务已关闭连接".into());
            }
            bytes.extend_from_slice(&buffer[..received as usize]);
            if bytes.len() > 24 * 1024 * 1024 { return Err("同步数据超过体积上限".into()); }
            if kind == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
                return serde_json::from_slice(&bytes).map_err(|_| "同步服务返回了无效消息".into());
            }
            if kind != WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE {
                return Err("同步服务返回了不支持的消息".into());
            }
        }
    }
}
