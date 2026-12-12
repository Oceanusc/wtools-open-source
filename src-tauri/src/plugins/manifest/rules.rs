use super::EnterPayload;
use crate::{launcher::catalog::Payload, platform::WindowInfo};
use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};
use std::{collections::VecDeque, path::Path, sync::{Arc, Mutex}};

pub(super) fn content_kind(kind: &str) -> bool {
    matches!(kind, "regex" | "over" | "img" | "files")
}

pub(super) fn window_payload(window: &WindowInfo) -> Value {
    let mut value = json!(window);
    if let Some(path) = &window.directory {
        value["path"] = json!(path.to_string_lossy());
        if let Ok(url) = reqwest::Url::from_directory_path(path) {
            value["url"] = json!(url.as_str());
        }
    }
    value
}

fn range(rule: &Value, n: usize) -> bool {
    let min = rule.get("minLength").and_then(Value::as_u64).unwrap_or(0);
    let max = rule
        .get("maxLength")
        .and_then(Value::as_u64)
        .unwrap_or(u64::MAX);
    min <= n as u64 && n as u64 <= max
}

pub(super) fn compile_pattern(expr: &str) -> Option<Regex> {
    if expr.len() > 1024 {
        return None;
    }
    let (expr, flags) = if let Some(after) = expr.strip_prefix('/') {
        match after.rsplit_once('/') {
            Some(result) => result,
            None => (expr, ""),
        }
    } else {
        (expr, "")
    };
    RegexBuilder::new(expr)
        .size_limit(256 * 1024)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .build()
        .ok()
}

#[test]
#[ignore = "manual release benchmark"]
fn benchmark_rule_matching() {
    let mut samples = Vec::new();
    for _ in 0..101 {
        let start = std::time::Instant::now();
        for i in 0..16 {
            let expr = format!("/^item{i}-[a-z]+$/i");
            assert!(pattern(&expr, &format!("ITEM{i}-test")));
        }
        samples.push(start.elapsed().as_nanos());
    }
    samples.sort_unstable();
    println!("16 plugin rules median={}ns p95={}ns", samples[50], samples[95]);
}

// Only expressions are cached. No input text or match results are retained.
static PATTERNS: Mutex<VecDeque<(String, Arc<Regex>)>> = Mutex::new(VecDeque::new());

pub(crate) fn release_patterns() {
    let patterns = std::mem::take(&mut *PATTERNS.lock().unwrap());
    drop(patterns);
}

fn cached_pattern(expr: &str) -> Option<Arc<Regex>> {
    const LIMIT: usize = 32;
    {
        let mut cache = PATTERNS.lock().unwrap();
        if let Some(index) = cache.iter().position(|(key, _)| key == expr) {
            let entry = cache.remove(index)?;
            let regex = entry.1.clone();
            cache.push_front(entry);
            return Some(regex);
        }
    }
    let regex = Arc::new(compile_pattern(expr)?);
    let mut cache = PATTERNS.lock().unwrap();
    if let Some((_, existing)) = cache.iter().find(|(key, _)| key == expr) {
        return Some(existing.clone());
    }
    if cache.len() == LIMIT { cache.pop_back(); }
    cache.push_front((expr.to_owned(), regex.clone()));
    Some(regex)
}

#[test]
fn patterns_preserve_flags_and_match_each_input_independently() {
    assert!(pattern("/^abc$/i", "ABC"));
    assert!(!pattern("/^abc$/i", "other"));
    assert!(!pattern("/^abc$/", "ABC"));
    assert!(pattern("/^abc$/m", "x\nabc"));
    assert!(!pattern("[", "abc"));
    assert!(!pattern(&"a".repeat(1025), "abc"));
    release_patterns();
    assert!(pattern("/^abc$/i", "ABC"));
}

fn pattern(expr: &str, text: &str) -> bool {
    cached_pattern(expr).is_some_and(|re| re.is_match(text))
}

pub(super) fn matches_window(rule: &Value, window: &WindowInfo) -> bool {
    let Some(matching) = rule.get("match").and_then(Value::as_object) else { return false; };
    let app_matches = !window.app.is_empty() && matching.get("app").and_then(Value::as_array).is_some_and(|names| {
        names.iter().filter_map(Value::as_str).any(|name| name.eq_ignore_ascii_case(&window.app))
    });
    let class_matches = matching.get("className").is_none_or(|classes| classes.as_array().is_some_and(|classes| {
        classes.iter().filter_map(Value::as_str).any(|name| name == window.class_name.as_str())
    }));
    (app_matches && class_matches) || (!window.title.is_empty() && matching.get("title")
        .and_then(Value::as_str).is_some_and(|expr| !expr.is_empty() && pattern(expr, &window.title)))
}

pub(super) fn matches_rule(
    rule: &Value,
    query: &str,
    context: Option<&Payload>,
) -> Option<(&'static str, EnterPayload)> {
    match rule.get("type")?.as_str()? {
        ty @ ("regex" | "over") => {
            let text = match context {
                Some(Payload::Text(s)) => s,
                None => query,
                _ => return None,
            };
            if text.is_empty()
                || text.len() > 64 * 1024
                || !range(rule, text.encode_utf16().count())
            {
                return None;
            }
            if rule
                .get("exclude")
                .and_then(Value::as_str)
                .is_some_and(|v| pattern(v, text))
            {
                return None;
            }
            if ty == "regex" && !pattern(rule.get("match")?.as_str()?, text) {
                return None;
            }
            let kind = if ty == "regex" { "regex" } else { "over" };
            Some((kind, EnterPayload::Json(json!(text))))
        }
        "img" => {
            let Some(Payload::Image(image)) = context else { return None };
            Some(("img", EnterPayload::Image(image.clone())))
        }
        "files" => {
            let Some(Payload::Files(files)) = context else {
                return None;
            };
            if !range(rule, files.len()) || files.len() > 256 {
                return None;
            }
            if let Some(expression) = rule.get("match").and_then(Value::as_str) {
                let regex = cached_pattern(expression)?;
                if !files.iter().all(|file| {
                    file.file_name().is_some_and(|name| regex.is_match(&name.to_string_lossy()))
                }) {
                    return None;
                }
            }
            let file_type = rule.get("fileType").and_then(Value::as_str)
                .filter(|kind| matches!(*kind, "file" | "directory"));
            let extensions = rule.get("extensions").and_then(Value::as_array);
            if file_type == Some("file") && extensions.is_some_and(|allowed| {
                !files.iter().all(|file| matches_extension(file, allowed))
            }) {
                return None;
            }
            // Resolve mixed selections at launch to keep metadata reads off the search path.
            let extensions = extensions.filter(|_| file_type.is_none());
            let items: Vec<_> = files.iter().map(|file| file_info(file)).collect();
            Some(("files", EnterPayload::Json(json!({
                "items": items,
                "fileType": file_type,
                "extensions": extensions,
            }))))
        }
        _ => None,
    }
}

pub(super) fn matches_extension(path: &Path, allowed: &[Value]) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| {
        allowed.iter().filter_map(Value::as_str)
            .any(|candidate| candidate.trim_start_matches('.').eq_ignore_ascii_case(extension))
    })
}

fn file_info(path: &Path) -> Value {
    json!({
        "name": path.file_name().map(|p| p.to_string_lossy()).unwrap_or_default(),
        "path": path.to_string_lossy(),
    })
}
