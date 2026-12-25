//! QuickJS (`rquickjs`) 后端运行时：事件驱动、独立沙箱、内存上限与超时中断。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{Context, Error, Function, Runtime};
use serde_json::{json, Value};

use super::backend::{BackendInvocation, ExtraBackend};
use super::host_api::{dispatch_host_call, HostApiHandler};

pub(crate) const DEFAULT_BACKEND_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const DEFAULT_BACKEND_TIMEOUT: Duration = Duration::from_millis(500);

const BOOTSTRAP_JS: &str = r#"
globalThis.__sh2_plugin = null;
globalThis.module = { exports: {} };
globalThis.exports = globalThis.module.exports;
globalThis.defineExtraPlugin = function (definition) {
  globalThis.__sh2_plugin = definition;
  return definition;
};
globalThis.__sh2_invoke_host = function (method, args) {
  const raw = globalThis.__sh2_host_call(method, JSON.stringify(args === undefined ? {} : args));
  const envelope = JSON.parse(raw);
  if (!envelope.ok) {
    throw new Error(envelope.error || "Host call failed");
  }
  return envelope.result;
};
globalThis.__sh2_ctx = Object.freeze({
  pluginId: globalThis.__sh2_plugin_id,
  log: Object.freeze({
    info: (message) => globalThis.__sh2_invoke_host("log.info", { message: String(message ?? "") }),
    warn: (message) => globalThis.__sh2_invoke_host("log.warn", { message: String(message ?? "") }),
    error: (message) => globalThis.__sh2_invoke_host("log.error", { message: String(message ?? "") }),
  }),
  storage: Object.freeze({
    get: (key) => globalThis.__sh2_invoke_host("storage.get", { key }),
    set: (key, value) => globalThis.__sh2_invoke_host("storage.set", { key, value }),
  }),
  homeworks: Object.freeze({
    list: () => globalThis.__sh2_invoke_host("homeworks.list", {}),
    create: (homework) => globalThis.__sh2_invoke_host("homeworks.create", { homework }),
    update: (homework) => globalThis.__sh2_invoke_host("homeworks.update", { homework }),
    remove: (id) => globalThis.__sh2_invoke_host("homeworks.remove", { id }),
  }),
  vocabulary: Object.freeze({
    get: () => globalThis.__sh2_invoke_host("vocabulary.get", {}),
    set: (vocabulary) => globalThis.__sh2_invoke_host("vocabulary.set", { vocabulary }),
  }),
});
"#;

const DISPATCH_JS: &str = r#"
(function () {
  globalThis.__sh2_done = false;
  globalThis.__sh2_result_json = "null";
  globalThis.__sh2_error_text = null;

  function resolvePlugin() {
    if (globalThis.__sh2_plugin && typeof globalThis.__sh2_plugin === "object") {
      return globalThis.__sh2_plugin;
    }
    const exported = globalThis.module && globalThis.module.exports;
    if (exported && typeof exported === "object") {
      if (exported.default && typeof exported.default === "object") return exported.default;
      if (typeof exported.onRequest === "function" || typeof exported.onEvent === "function") return exported;
    }
    return null;
  }

  function finishOk(value) {
    globalThis.__sh2_result_json = JSON.stringify(value === undefined ? null : value);
    globalThis.__sh2_done = true;
  }

  function finishErr(error) {
    globalThis.__sh2_error_text = error && error.message ? String(error.message) : String(error);
    globalThis.__sh2_done = true;
  }

  try {
    const plugin = resolvePlugin();
    if (!plugin) {
      throw new Error("扩展后端未调用 defineExtraPlugin(...) 或导出有效对象");
    }
    const ctx = globalThis.__sh2_ctx;
    const inv = JSON.parse(globalThis.__sh2_invocation_json);

    let step = Promise.resolve();
    if (typeof plugin.onLoad === "function") {
      step = step.then(() => plugin.onLoad(ctx));
    }

    if (inv.kind === "request") {
      if (typeof plugin.onRequest !== "function") {
        throw new Error("扩展后端未实现 onRequest");
      }
      step = step.then(() => plugin.onRequest(ctx, inv.method, inv.params));
    } else if (inv.kind === "event") {
      step = step.then(() => {
        if (typeof plugin.onEvent === "function") {
          return plugin.onEvent(ctx, inv.event, inv.payload);
        }
        return null;
      });
    }

    step.then(finishOk, finishErr);
  } catch (error) {
    finishErr(error);
  }
})();
"#;

pub(crate) struct QuickJsBackend {
    pub(crate) memory_limit: usize,
    pub(crate) timeout: Duration,
}

impl Default for QuickJsBackend {
    fn default() -> Self {
        Self {
            memory_limit: DEFAULT_BACKEND_MEMORY_LIMIT_BYTES,
            timeout: DEFAULT_BACKEND_TIMEOUT,
        }
    }
}

impl ExtraBackend for QuickJsBackend {
    fn invoke(
        &self,
        source: &str,
        invocation: &BackendInvocation,
        host: Rc<RefCell<dyn HostApiHandler>>,
    ) -> Result<Value, String> {
        let runtime = Runtime::new().map_err(|error| error.to_string())?;
        runtime.set_memory_limit(self.memory_limit);

        let deadline = Instant::now() + self.timeout;
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));

        let plugin_id = host.borrow().plugin_id().to_owned();
        let invocation_json = match invocation {
            BackendInvocation::Request { method, params } => json!({
                "kind": "request",
                "method": method,
                "params": params,
            }),
            BackendInvocation::Event { event, payload } => json!({
                "kind": "event",
                "event": event,
                "payload": payload,
            }),
        }
        .to_string();

        let context = Context::full(&runtime).map_err(|error| error.to_string())?;

        let result = context.with(|ctx| -> Result<Value, String> {
            let globals = ctx.globals();
            globals
                .set("__sh2_plugin_id", plugin_id)
                .map_err(|error| error.to_string())?;
            globals
                .set("__sh2_invocation_json", invocation_json)
                .map_err(|error| error.to_string())?;

            let host_for_fn = Rc::clone(&host);
            let host_call = Function::new(ctx.clone(), move |method: String, args_json: String| -> String {
                let parsed: Value = serde_json::from_str(&args_json).unwrap_or(Value::Null);
                let mut guard = match host_for_fn.try_borrow_mut() {
                    Ok(guard) => guard,
                    Err(_) => {
                        return json!({ "ok": false, "error": "重入调用宿主 API 被拒绝" }).to_string();
                    }
                };
                match dispatch_host_call(&mut *guard, &method, parsed) {
                    Ok(value) => json!({ "ok": true, "result": value }).to_string(),
                    Err(error) => json!({ "ok": false, "error": error }).to_string(),
                }
            })
            .map_err(|error| error.to_string())?;

            globals
                .set("__sh2_host_call", host_call)
                .map_err(|error| error.to_string())?;

            eval_script(&ctx, BOOTSTRAP_JS)?;
            eval_script(&ctx, source)?;
            eval_script(&ctx, DISPATCH_JS)?;

            if let Err(job_error) = ctx.drain_jobs() {
                let message = match job_error.into_value(&ctx) {
                    Ok(value) => value
                        .as_exception()
                        .and_then(|exception| exception.message())
                        .unwrap_or_else(|| format!("{value:?}")),
                    Err(error) => error.to_string(),
                };
                return Err(message);
            }

            let done: bool = globals.get("__sh2_done").unwrap_or(false);
            if !done {
                return Err("扩展后端未在限定时间内完成响应".to_owned());
            }

            let error_text: Option<String> = globals.get("__sh2_error_text").unwrap_or(None);
            if let Some(error) = error_text {
                return Err(error);
            }

            let result_json: String = globals
                .get("__sh2_result_json")
                .map_err(|error| error.to_string())?;
            serde_json::from_str(&result_json).map_err(|error| format!("解析后端返回值失败：{error}"))
        });

        drop(context);
        result
    }
}

fn eval_script(ctx: &rquickjs::Ctx<'_>, source: &str) -> Result<(), String> {
    match ctx.eval::<(), _>(source) {
        Ok(()) => Ok(()),
        Err(Error::Exception) => Err(extract_pending_error(ctx)),
        Err(error) => Err(error.to_string()),
    }
}

fn extract_pending_error(ctx: &rquickjs::Ctx<'_>) -> String {
    let caught = ctx.catch();
    caught
        .as_exception()
        .and_then(|exception| exception.message())
        .unwrap_or_else(|| format!("{caught:?}"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{json, Value};

    use super::*;

    struct MockHost {
        plugin_id: String,
        permissions: Vec<String>,
        storage: BTreeMap<String, Value>,
        homeworks: Vec<Value>,
        logs: Vec<(String, String)>,
    }

    impl MockHost {
        fn new(permissions: &[&str]) -> Self {
            Self {
                plugin_id: "com.example.mock".to_owned(),
                permissions: permissions.iter().map(|s| (*s).to_owned()).collect(),
                storage: BTreeMap::new(),
                homeworks: vec![json!({ "id": "1", "subject": "数学", "content": { "type": "plain-text", "text": "练习题" } })],
                logs: Vec::new(),
            }
        }
    }

    impl HostApiHandler for MockHost {
        fn plugin_id(&self) -> &str {
            &self.plugin_id
        }

        fn has_permission(&self, permission: &str) -> bool {
            self.permissions.iter().any(|item| item == permission)
        }

        fn log(&mut self, level: &str, message: &str) {
            self.logs.push((level.to_owned(), message.to_owned()));
        }

        fn storage_get(&mut self, key: &str) -> Result<Value, String> {
            Ok(self.storage.get(key).cloned().unwrap_or(Value::Null))
        }

        fn storage_set(&mut self, key: &str, value: Value) -> Result<(), String> {
            self.storage.insert(key.to_owned(), value);
            Ok(())
        }

        fn homeworks_list(&mut self) -> Result<Value, String> {
            Ok(Value::Array(self.homeworks.clone()))
        }

        fn homeworks_create(&mut self, input: Value) -> Result<Value, String> {
            self.homeworks.push(input.clone());
            Ok(input)
        }

        fn homeworks_update(&mut self, input: Value) -> Result<Value, String> {
            Ok(input)
        }

        fn homeworks_remove(&mut self, _id: &str) -> Result<bool, String> {
            Ok(true)
        }

        fn vocabulary_get(&mut self) -> Result<Value, String> {
            Ok(json!({ "subjects": ["数学"], "tags": [] }))
        }

        fn vocabulary_set(&mut self, input: Value) -> Result<Value, String> {
            Ok(input)
        }
    }

    #[test]
    fn handles_request_and_reads_writes_homeworks_with_permission_check() {
        let backend = QuickJsBackend::default();
        let host = Rc::new(RefCell::new(MockHost::new(&[
            "homeworks:read",
            "homeworks:write",
            "storage:own",
        ])));
        let script = r#"
            defineExtraPlugin({
              onRequest(ctx, method, params) {
                if (method === "stats") {
                  const list = ctx.homeworks.list();
                  ctx.storage.set("lastCount", list.length);
                  ctx.log.info("counted " + list.length);
                  return { count: list.length, note: params.note };
                }
                if (method === "add") {
                  return ctx.homeworks.create({ subject: "英语", content: "背单词" });
                }
                throw new Error("unknown");
              }
            });
        "#;

        let res = backend
            .invoke(
                script,
                &BackendInvocation::Request {
                    method: "stats".to_owned(),
                    params: json!({ "note": "ok" }),
                },
                Rc::clone(&host) as Rc<RefCell<dyn HostApiHandler>>,
            )
            .expect("stats request should succeed");
        assert_eq!(res, json!({ "count": 1, "note": "ok" }));
        assert_eq!(host.borrow().storage.get("lastCount"), Some(&json!(1)));
        assert_eq!(host.borrow().logs.len(), 1);

        backend
            .invoke(
                script,
                &BackendInvocation::Request {
                    method: "add".to_owned(),
                    params: json!({}),
                },
                Rc::clone(&host) as Rc<RefCell<dyn HostApiHandler>>,
            )
            .expect("add request should succeed");
        assert_eq!(host.borrow().homeworks.len(), 2);
    }

    #[test]
    fn denies_undeclared_homework_write_permission() {
        let backend = QuickJsBackend::default();
        let host = Rc::new(RefCell::new(MockHost::new(&["homeworks:read"])));
        let script = r#"
            defineExtraPlugin({
              onRequest(ctx) {
                return ctx.homeworks.create({ subject: "语文", content: "越权测试" });
              }
            });
        "#;

        let err = backend
            .invoke(
                script,
                &BackendInvocation::Request {
                    method: "add".to_owned(),
                    params: json!({}),
                },
                host,
            )
            .expect_err("undeclared write must fail");
        assert!(err.contains("homeworks:write"), "unexpected error: {err}");
    }

    #[test]
    fn handles_async_on_request_and_on_event() {
        let backend = QuickJsBackend::default();
        let host = Rc::new(RefCell::new(MockHost::new(&["storage:own"])));
        let script = r#"
            defineExtraPlugin({
              async onLoad(ctx) {
                await Promise.resolve();
                ctx.storage.set("loaded", true);
              },
              async onRequest(ctx, method, params) {
                const v = await Promise.resolve(params.n * 2);
                return { doubled: v };
              },
              async onEvent(ctx, event, payload) {
                ctx.storage.set("lastEvent", event + ":" + payload.homeworkCount);
              }
            });
        "#;

        let res = backend
            .invoke(
                script,
                &BackendInvocation::Request {
                    method: "double".to_owned(),
                    params: json!({ "n": 21 }),
                },
                Rc::clone(&host) as Rc<RefCell<dyn HostApiHandler>>,
            )
            .expect("async request should succeed");
        assert_eq!(res, json!({ "doubled": 42 }));
        assert_eq!(host.borrow().storage.get("loaded"), Some(&json!(true)));

        backend
            .invoke(
                script,
                &BackendInvocation::Event {
                    event: "homework.changed".to_owned(),
                    payload: json!({ "homeworkCount": 7 }),
                },
                Rc::clone(&host) as Rc<RefCell<dyn HostApiHandler>>,
            )
            .expect("async event should succeed");
        assert_eq!(
            host.borrow().storage.get("lastEvent"),
            Some(&json!("homework.changed:7"))
        );
    }

    #[test]
    fn interrupts_infinite_loop_in_backend_handler() {
        let backend = QuickJsBackend {
            memory_limit: DEFAULT_BACKEND_MEMORY_LIMIT_BYTES,
            timeout: Duration::from_millis(80),
        };
        let host = Rc::new(RefCell::new(MockHost::new(&[])));
        let script = r#"
            defineExtraPlugin({
              onRequest() {
                while (true) {}
              }
            });
        "#;

        let err = backend
            .invoke(
                script,
                &BackendInvocation::Request {
                    method: "hang".to_owned(),
                    params: json!({}),
                },
                host,
            )
            .expect_err("infinite loop should be interrupted");
        assert!(
            err.to_lowercase().contains("interrupt"),
            "unexpected error: {err}"
        );
    }
}
