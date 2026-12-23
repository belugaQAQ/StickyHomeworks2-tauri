//! Extra 插件系统 P0 验证模块：确认 QuickJS (`rquickjs`) 在五端均可编译并受控执行。

use std::time::{Duration, Instant};

use rquickjs::{Context, Error, Function, Runtime};

#[allow(dead_code)]
pub(crate) const DEFAULT_MEMORY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
#[allow(dead_code)]
pub(crate) const DEFAULT_EXECUTION_TIMEOUT: Duration = Duration::from_millis(200);

/// 在隔离的 QuickJS 上下文中执行一段 JS 表达式，并附带内存上限、执行超时与受控宿主函数。
#[allow(dead_code)]
pub(crate) fn run_smoke_script(source: &str, memory_limit: usize, timeout: Duration) -> Result<String, String> {
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(memory_limit);

    let deadline = Instant::now() + timeout;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));

    let context = Context::full(&runtime).map_err(|error| error.to_string())?;
    context.with(|ctx| {
        let echo = Function::new(ctx.clone(), |input: String| format!("host:{input}"))
            .map_err(|error| error.to_string())?;
        ctx.globals()
            .set("__sh2_echo", echo)
            .map_err(|error| error.to_string())?;

        match ctx.eval::<String, _>(source) {
            Ok(value) => Ok(value),
            Err(Error::Exception) => {
                let caught = ctx.catch();
                Err(caught
                    .as_exception()
                    .and_then(|exception| exception.message())
                    .unwrap_or_else(|| format!("{caught:?}")))
            }
            Err(error) => Err(error.to_string()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_js_and_calls_controlled_host_function() {
        let result = run_smoke_script(
            r#"__sh2_echo("extra-p0-" + (20 + 22))"#,
            DEFAULT_MEMORY_LIMIT_BYTES,
            DEFAULT_EXECUTION_TIMEOUT,
        )
        .expect("smoke script should succeed");

        assert_eq!(result, "host:extra-p0-42");
    }

    #[test]
    fn interrupts_infinite_loop() {
        let error = run_smoke_script(
            "while (true) {}",
            DEFAULT_MEMORY_LIMIT_BYTES,
            Duration::from_millis(80),
        )
        .expect_err("infinite loop should be interrupted");

        assert!(
            error.to_lowercase().contains("interrupt"),
            "unexpected error for interrupted script: {error}"
        );
    }

    #[test]
    fn enforces_memory_limit() {
        let error = run_smoke_script(
            "const arr = []; while (true) { arr.push('x'.repeat(1024 * 64)); }",
            2 * 1024 * 1024,
            Duration::from_secs(2),
        )
        .expect_err("memory limit should stop unbounded allocation");

        assert!(!error.is_empty(), "expected an out-of-memory error");
    }

    #[test]
    fn does_not_expose_webview_or_node_globals() {
        let result = run_smoke_script(
            r#"JSON.stringify([typeof window, typeof document, typeof process, typeof require, typeof __TAURI_INTERNALS__])"#,
            DEFAULT_MEMORY_LIMIT_BYTES,
            DEFAULT_EXECUTION_TIMEOUT,
        )
        .expect("global check should succeed");

        assert_eq!(
            result,
            r#"["undefined","undefined","undefined","undefined","undefined"]"#
        );
    }
}
