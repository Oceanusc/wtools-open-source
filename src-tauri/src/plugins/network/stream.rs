use super::{client, prepare, Failure, Key, Prepared, METADATA_LIMIT};
use crate::plugins::api_error::{self, ApiError};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, sync::{Arc, Condvar, LazyLock, Mutex}, time::{Duration, Instant}};
use tauri::{http::{Request, Response, StatusCode}, AppHandle};

pub(in crate::plugins) const START: &str = "/_wtools/network-stream/start";
pub(in crate::plugins) const READ: &str = "/_wtools/network-stream/read";
pub(in crate::plugins) const CANCEL: &str = "/_wtools/network-stream/cancel";
const BUFFER_LIMIT: usize = 1024 * 1024;
const DOWNLOAD_LIMIT: u64 = 1024 * 1024 * 1024;
struct Stream {
    token: Arc<()>, metadata: Option<Value>, chunks: VecDeque<Vec<u8>>, bytes: usize,
    done: bool, failure: Option<Value>, task: Option<tauri::async_runtime::JoinHandle<()>>,
    touched: Instant,
}
static STREAMS: LazyLock<(Mutex<HashMap<Key, Stream>>, Condvar)> = LazyLock::new(|| (Mutex::new(HashMap::new()), Condvar::new()));

fn finish(key: &Key, token: &Arc<()>, failure: Option<Value>) {
    if let Some(stream) = STREAMS.0.lock().unwrap().get_mut(key).filter(|stream| Arc::ptr_eq(&stream.token, token) && !stream.done) {
        stream.done = true; stream.failure = failure;
    }
    STREAMS.1.notify_all();
}

struct Guard { key: Key, token: Arc<()> }
impl Drop for Guard {
    fn drop(&mut self) { finish(&self.key, &self.token, Some(json!({"code":"ERR_ABORTED", "message":"流式请求已取消"}))); }
}

fn push(key: &Key, token: &Arc<()>, chunk: Vec<u8>) -> bool {
    let mut streams = STREAMS.0.lock().unwrap();
    loop {
        let Some(stream) = streams.get_mut(key).filter(|stream| Arc::ptr_eq(&stream.token, token) && !stream.done) else { return false; };
        if stream.touched.elapsed() > Duration::from_secs(30) {
            stream.done = true; stream.failure = Some(json!({"code":"ERR_TIMEOUT", "message":"流式响应超过 30 秒未被读取"}));
            STREAMS.1.notify_all(); return false;
        }
        if stream.bytes + chunk.len() <= BUFFER_LIMIT {
            stream.bytes += chunk.len(); stream.chunks.push_back(chunk); STREAMS.1.notify_all(); return true;
        }
        streams = STREAMS.1.wait_timeout(streams, Duration::from_secs(1)).unwrap().0;
    }
}

async fn execute(request: Prepared, key: Key, token: Arc<()>) -> Result<(), Failure> {
    let head = request.method == reqwest::Method::HEAD;
    let mut response = client()?.request(request.method, request.url).headers(request.headers).body(request.body)
        .timeout(Duration::from_millis(request.options.timeout)).send().await.map_err(Failure::network)?;
    if response.status().as_u16() < 200 { return Err(Failure::invalid("不支持协议升级响应")); }
    let headers: Vec<_> = response.headers().iter().map(|(name,value)| (name.as_str().to_owned(), value.as_bytes().iter().map(|b| char::from(*b)).collect::<String>())).collect();
    let metadata = json!({"url":response.url().as_str(), "status":response.status().as_u16(), "statusText":response.status().canonical_reason().unwrap_or(""), "headers":headers, "total":response.content_length()});
    if metadata.to_string().len() > METADATA_LIMIT { return Err(Failure::invalid("响应头过大")); }
    {
        let mut streams = STREAMS.0.lock().unwrap();
        let Some(stream) = streams.get_mut(&key).filter(|stream| Arc::ptr_eq(&stream.token, &token) && !stream.done) else { return Ok(()); };
        stream.metadata = Some(metadata);
    }
    STREAMS.1.notify_all();
    let mut received = 0u64;
    if !head {
        while let Some(chunk) = response.chunk().await.map_err(Failure::network)? {
            received += chunk.len() as u64;
            if received > DOWNLOAD_LIMIT { return Err(Failure {status:StatusCode::PAYLOAD_TOO_LARGE, name:"RangeError", message:"流式响应最多 1 GiB".into()}); }
            for bytes in chunk.chunks(64 * 1024) {
                let key = key.clone(); let token = Arc::clone(&token); let data = bytes.to_vec();
                if !tauri::async_runtime::spawn_blocking(move || push(&key, &token, data)).await.unwrap_or(false) { return Ok(()); }
            }
        }
    }
    finish(&key, &token, None);
    Ok(())
}

pub(in crate::plugins) fn cancel_all(label: &str) {
    let removed: Vec<_> = {
        let mut streams = STREAMS.0.lock().unwrap();
        let keys: Vec<_> = streams.keys().filter(|(owner,_)| owner == label).cloned().collect();
        keys.into_iter().filter_map(|key| streams.remove(&key)).collect()
    };
    STREAMS.1.notify_all();
    for stream in removed { if let Some(task) = stream.task { task.abort(); } }
}

pub(in crate::plugins) fn perform(app: &AppHandle, label: &str, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    if !crate::plugins::runtime::is_running(app,label) || !crate::plugins::permissions::allows(app,label,"network") { return api_error::response(Err(ApiError::denied("插件未获网络权限"))); }
    if request.uri().path() == START {
        let page = request.headers().get("x-wtools-page").and_then(|value| value.to_str().ok()).unwrap_or("").to_owned();
        if !crate::plugins::runtime::events::page_current(label, &page) {
            return api_error::response(Err(ApiError::new("ERR_PAGE_RELOADED", "发起请求的页面已卸载")));
        }
        let prepared = match prepare(request) { Ok(prepared) => prepared, Err(error) => return error.response() };
        let key = (label.to_owned(), prepared.options.id.clone()); let token = Arc::new(());
        {
            let mut streams = STREAMS.0.lock().unwrap();
            if !crate::plugins::runtime::is_running(app,label) || !crate::plugins::runtime::events::page_current(label,&page) { return api_error::response(Err(ApiError::new("ERR_PAGE_RELOADED","发起请求的页面已卸载"))); }
            if !crate::plugins::permissions::allows(app,label,"network") { return api_error::response(Err(ApiError::denied("网络权限已撤销"))); }
            let stale: Vec<_> = streams.iter().filter(|(_,stream)| stream.touched.elapsed() > Duration::from_secs(30) && stream.done).map(|(key,_)| key.clone()).collect();
            for key in stale { streams.remove(&key); }
            if streams.len() >= 16 || streams.keys().filter(|(owner,_)| owner == label).count() >= 4 || streams.contains_key(&key) { return api_error::response(Err(ApiError::limit("每窗口最多 4 个流式请求，宿主合计最多 16 个"))); }
            streams.insert(key.clone(), Stream {token:Arc::clone(&token), metadata:None,chunks:VecDeque::new(),bytes:0,done:false,failure:None,task:None,touched:Instant::now()});
        }
        let worker_key = key.clone(); let worker_token = Arc::clone(&token);
        let task = tauri::async_runtime::spawn(async move {
            let _guard = Guard {key:worker_key.clone(),token:Arc::clone(&worker_token)};
            if let Err(error) = execute(prepared,worker_key.clone(),Arc::clone(&worker_token)).await {
                let code = match error.name {"TimeoutError"=>"ERR_TIMEOUT", "RangeError"=>"ERR_LIMIT_EXCEEDED", _=>"ERR_NETWORK"};
                finish(&worker_key,&worker_token,Some(json!({"code":code,"message":error.message})));
            }
        });
        let mut streams = STREAMS.0.lock().unwrap();
        if let Some(stream) = streams.get_mut(&key).filter(|stream| Arc::ptr_eq(&stream.token,&token)) { stream.task=Some(task); } else { task.abort(); }
        return api_error::response(Ok(json!(true)));
    }
    let result = (|| {
        if request.body().len() > 128 { return Err(ApiError::limit("流式请求标识过大")); }
        let value: Value = serde_json::from_slice(request.body()).map_err(|_| "无效的流式请求")?;
        let id = value["id"].as_str().filter(|id| super::valid_id(id)).ok_or("无效的流式请求标识")?;
        let key = (label.to_owned(),id.to_owned());
        if request.uri().path() == CANCEL {
            let stream = STREAMS.0.lock().unwrap().remove(&key);
            STREAMS.1.notify_all();
            if let Some(task) = stream.and_then(|stream|stream.task) { task.abort(); }
            return Ok(json!(true));
        }
        let deadline=Instant::now()+Duration::from_secs(20);
        let mut streams=STREAMS.0.lock().unwrap();
        loop {
            let stream=streams.get_mut(&key).ok_or_else(|| ApiError::new("ERR_ABORTED","流式请求已结束或取消"))?;
            stream.touched=Instant::now();
            if stream.metadata.is_some() || !stream.chunks.is_empty() || stream.done {
                let metadata=stream.metadata.take(); let chunk=stream.chunks.pop_front();
                if let Some(chunk)=&chunk { stream.bytes=stream.bytes.saturating_sub(chunk.len()); }
                let done=stream.done && stream.chunks.is_empty(); let failure=if done {stream.failure.clone()} else {None};
                if done {streams.remove(&key);}
                STREAMS.1.notify_all();
                return Ok(json!({"metadata":metadata,"chunk":chunk.map(|chunk|STANDARD.encode(chunk)),"done":done,"failure":failure}));
            }
            let remaining=deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {return Ok(json!({"metadata":null,"chunk":null,"done":false,"failure":null}));}
            streams=STREAMS.1.wait_timeout(streams,remaining).unwrap().0;
        }
    })();
    api_error::response(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelling_a_full_buffer_wakes_the_writer_and_preserves_other_windows() {
        let owner=format!("stream-test-{:?}",std::thread::current().id());
        let key=(owner.clone(),"one".into()); let other=(format!("{owner}-other"),"two".into());
        let token=Arc::new(());
        {
            let mut streams=STREAMS.0.lock().unwrap();
            for entry in [&key,&other] {
                streams.insert(entry.clone(),Stream {token:Arc::clone(&token),metadata:None,chunks:VecDeque::new(),bytes:0,done:false,failure:None,task:None,touched:Instant::now()});
            }
        }
        assert!(push(&key,&token,vec![1;BUFFER_LIMIT]));
        let worker_key=key.clone();let worker_token=Arc::clone(&token);
        let worker=std::thread::spawn(move||push(&worker_key,&worker_token,vec![2]));
        cancel_all(&owner);
        assert!(!worker.join().unwrap());
        assert!(STREAMS.0.lock().unwrap().contains_key(&other));
        STREAMS.0.lock().unwrap().remove(&other);
    }
}
