use serde_json::{json, Value};
use std::fmt;
use tauri::http::{header, Response, StatusCode};

#[derive(Debug)]
pub(super) struct ApiError {
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self { Self { code, message: message.into() } }
    pub fn denied(message: impl Into<String>) -> Self { Self::new("ERR_PERMISSION_DENIED", message) }
    pub fn closed() -> Self { Self::new("ERR_WINDOW_CLOSED", "目标窗口已关闭") }
    pub fn limit(message: impl Into<String>) -> Self { Self::new("ERR_LIMIT_EXCEEDED", message) }
    pub fn operation(error: impl fmt::Display) -> Self { Self::new("ERR_OPERATION_FAILED", error.to_string()) }
    pub fn io(error: std::io::Error) -> Self {
        let code = match error.kind() {
            std::io::ErrorKind::NotFound => "ERR_NOT_FOUND",
            std::io::ErrorKind::AlreadyExists => "ERR_ALREADY_EXISTS",
            std::io::ErrorKind::PermissionDenied => "ERR_PERMISSION_DENIED",
            _ => "ERR_IO",
        };
        Self::new(code, error.to_string())
    }
    pub fn value(&self) -> Value {
        let name = match self.code {
            "ERR_PERMISSION_DENIED" => "NotAllowedError",
            "ERR_TIMEOUT" => "TimeoutError",
            "ERR_LIMIT_EXCEEDED" => "RangeError",
            _ => "Error",
        };
        json!({"error": self.message, "code": self.code, "name": name})
    }
}

impl From<&str> for ApiError {
    fn from(message: &str) -> Self { Self::new("ERR_INVALID_ARGUMENT", message) }
}
impl From<String> for ApiError {
    fn from(message: String) -> Self { Self::operation(message) }
}
impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result { formatter.write_str(&self.message) }
}

pub(super) fn response(result: Result<Value, ApiError>) -> Response<Vec<u8>> {
    let (status, value) = match result {
        Ok(value) => (StatusCode::OK, json!({"value": value})),
        Err(error) => {
            let status = match error.code {
                "ERR_PERMISSION_DENIED" => StatusCode::FORBIDDEN,
                "ERR_WINDOW_CLOSED" | "ERR_NOT_FOUND" => StatusCode::NOT_FOUND,
                "ERR_LIMIT_EXCEEDED" => StatusCode::PAYLOAD_TOO_LARGE,
                "ERR_TIMEOUT" => StatusCode::REQUEST_TIMEOUT,
                _ => StatusCode::BAD_REQUEST,
            };
            (status, error.value())
        }
    };
    Response::builder().status(status).header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store").body(value.to_string().into_bytes()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_keep_machine_readable_codes() {
        assert_eq!(ApiError::io(std::io::Error::from(std::io::ErrorKind::NotFound)).code, "ERR_NOT_FOUND");
        assert_eq!(ApiError::io(std::io::Error::from(std::io::ErrorKind::AlreadyExists)).code, "ERR_ALREADY_EXISTS");
        assert_eq!(ApiError::denied("denied").value()["name"], "NotAllowedError");
        assert_eq!(response(Err(ApiError::limit("too large"))).status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}
