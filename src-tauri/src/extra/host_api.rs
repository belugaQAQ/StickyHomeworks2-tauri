//! Extra 后端 Host API 抽象与权限强校验。

use serde_json::{json, Value};
use uuid::Uuid;

use crate::data::{HomeworkContent, HomeworkRecord};

pub(crate) const PERMISSION_HOMEWORKS_READ: &str = "homeworks:read";
pub(crate) const PERMISSION_HOMEWORKS_WRITE: &str = "homeworks:write";
pub(crate) const PERMISSION_VOCABULARY_READ: &str = "vocabulary:read";
pub(crate) const PERMISSION_VOCABULARY_WRITE: &str = "vocabulary:write";
pub(crate) const PERMISSION_STORAGE_OWN: &str = "storage:own";

pub(crate) trait HostApiHandler {
    fn plugin_id(&self) -> &str;
    fn has_permission(&self, permission: &str) -> bool;

    fn log(&mut self, level: &str, message: &str);
    fn storage_get(&mut self, key: &str) -> Result<Value, String>;
    fn storage_set(&mut self, key: &str, value: Value) -> Result<(), String>;
    fn homeworks_list(&mut self) -> Result<Value, String>;
    fn homeworks_create(&mut self, input: Value) -> Result<Value, String>;
    fn homeworks_update(&mut self, input: Value) -> Result<Value, String>;
    fn homeworks_remove(&mut self, id: &str) -> Result<bool, String>;
    fn vocabulary_get(&mut self) -> Result<Value, String>;
    fn vocabulary_set(&mut self, input: Value) -> Result<Value, String>;
}

pub(crate) fn require_permission(host: &dyn HostApiHandler, permission: &str) -> Result<(), String> {
    if host.has_permission(permission) {
        Ok(())
    } else {
        Err(format!("扩展未声明权限：{permission}"))
    }
}

/// 将扩展传入的 JSON 解析为合法 `HomeworkRecord`（支持纯文本或 `tiptap-json@1`）。
pub(crate) fn parse_homework_input(input: Value, existing_id: Option<&str>) -> Result<HomeworkRecord, String> {
    let object = input
        .as_object()
        .ok_or_else(|| "作业参数必须是 JSON 对象".to_owned())?;

    let id = match existing_id {
        Some(fixed) => fixed.to_owned(),
        None => object
            .get("id")
            .and_then(Value::as_str)
            .filter(|raw| Uuid::parse_str(raw).is_ok())
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
    };

    let content = match object.get("content") {
        Some(Value::String(text)) => HomeworkContent::PlainText { text: text.clone() },
        Some(value @ Value::Object(_)) => {
            serde_json::from_value(value.clone()).map_err(|error| format!("作业 content 格式无效：{error}"))?
        }
        None => HomeworkContent::PlainText { text: String::new() },
        _ => return Err("作业 content 必须是字符串或结构化内容对象".to_owned()),
    };

    let subject = object
        .get("subject")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::data::OTHER_SUBJECT)
        .to_owned();

    let due_time = object
        .get("dueTime")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(normalize_due_time)
        .unwrap_or_else(|| format!("{}T00:00:00", chrono::Local::now().format("%Y-%m-%d")));

    let tags = object
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let first_expired_show_time = object
        .get("firstExpiredShowTime")
        .and_then(Value::as_str)
        .map(str::to_owned);

    Ok(HomeworkRecord {
        id,
        content,
        subject,
        due_time,
        tags,
        first_expired_show_time,
    })
}

fn normalize_due_time(raw: &str) -> String {
    if raw.len() == 10 && raw.as_bytes().get(4) == Some(&b'-') && raw.as_bytes().get(7) == Some(&b'-') {
        format!("{raw}T00:00:00")
    } else {
        raw.to_owned()
    }
}

/// 统一分发 JS 后端通过 `__sh2_host_call(method, argsJson)` 发起的宿主调用。
pub(crate) fn dispatch_host_call(host: &mut dyn HostApiHandler, method: &str, args: Value) -> Result<Value, String> {
    match method {
        "log.info" => {
            host.log("info", args.get("message").and_then(Value::as_str).unwrap_or(""));
            Ok(Value::Bool(true))
        }
        "log.warn" => {
            host.log("warn", args.get("message").and_then(Value::as_str).unwrap_or(""));
            Ok(Value::Bool(true))
        }
        "log.error" => {
            host.log("error", args.get("message").and_then(Value::as_str).unwrap_or(""));
            Ok(Value::Bool(true))
        }
        "storage.get" => {
            require_permission(host, PERMISSION_STORAGE_OWN)?;
            let key = required_string_arg(&args, "key")?;
            host.storage_get(key)
        }
        "storage.set" => {
            require_permission(host, PERMISSION_STORAGE_OWN)?;
            let key = required_string_arg(&args, "key")?;
            let value = args.get("value").cloned().unwrap_or(Value::Null);
            host.storage_set(key, value)?;
            Ok(Value::Bool(true))
        }
        "homeworks.list" => {
            require_permission(host, PERMISSION_HOMEWORKS_READ)?;
            host.homeworks_list()
        }
        "homeworks.create" => {
            require_permission(host, PERMISSION_HOMEWORKS_WRITE)?;
            let record = args.get("homework").cloned().unwrap_or(Value::Null);
            host.homeworks_create(record)
        }
        "homeworks.update" => {
            require_permission(host, PERMISSION_HOMEWORKS_WRITE)?;
            let record = args.get("homework").cloned().unwrap_or(Value::Null);
            host.homeworks_update(record)
        }
        "homeworks.remove" => {
            require_permission(host, PERMISSION_HOMEWORKS_WRITE)?;
            let id = required_string_arg(&args, "id")?;
            Ok(json!({ "removed": host.homeworks_remove(id)? }))
        }
        "vocabulary.get" => {
            require_permission(host, PERMISSION_VOCABULARY_READ)?;
            host.vocabulary_get()
        }
        "vocabulary.set" => {
            require_permission(host, PERMISSION_VOCABULARY_WRITE)?;
            let input = args.get("vocabulary").cloned().unwrap_or(Value::Null);
            host.vocabulary_set(input)
        }
        _ => Err(format!("未知宿主 API：{method}")),
    }
}

fn required_string_arg<'a>(args: &'a Value, field: &str) -> Result<&'a str, String> {
    args.get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("缺少参数：{field}"))
}
