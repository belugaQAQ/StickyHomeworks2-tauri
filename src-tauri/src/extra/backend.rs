//! Extra 后端抽象层与崩溃退避管理。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::host_api::HostApiHandler;

const BACKOFF_STEPS_SECONDS: [u64; 3] = [10, 30, 60];

#[derive(Clone, Debug)]
pub(crate) enum BackendInvocation {
    Request { method: String, params: Value },
    Event { event: String, payload: Value },
}

pub(crate) trait ExtraBackend {
    fn invoke(
        &self,
        source: &str,
        invocation: &BackendInvocation,
        host: Rc<RefCell<dyn HostApiHandler>>,
    ) -> Result<Value, String>;
}

#[derive(Default)]
struct PluginFailureState {
    failure_count: u32,
    retry_not_before: Option<Instant>,
    last_error: Option<String>,
}

/// 复用 Glycoprotein 退避思路，避免损坏的扩展后端高频反复崩溃。
#[derive(Default)]
pub(crate) struct BackendBackoffTracker {
    states: HashMap<String, PluginFailureState>,
}

impl BackendBackoffTracker {
    pub(crate) fn check_allowed(&self, plugin_id: &str) -> Result<(), String> {
        let Some(state) = self.states.get(plugin_id) else {
            return Ok(());
        };
        if let Some(deadline) = state.retry_not_before {
            let now = Instant::now();
            if now < deadline {
                let remaining = deadline.saturating_duration_since(now).as_secs().max(1);
                let detail = state.last_error.as_deref().unwrap_or("上次执行失败");
                return Err(format!("扩展后端处于崩溃退避中（{remaining} 秒后重试）：{detail}"));
            }
        }
        Ok(())
    }

    pub(crate) fn record_success(&mut self, plugin_id: &str) {
        self.states.remove(plugin_id);
    }

    pub(crate) fn record_failure(&mut self, plugin_id: &str, error: &str) -> u64 {
        let state = self.states.entry(plugin_id.to_owned()).or_default();
        state.failure_count = state.failure_count.saturating_add(1);
        let idx = usize::try_from(state.failure_count.saturating_sub(1))
            .unwrap_or(BACKOFF_STEPS_SECONDS.len() - 1)
            .min(BACKOFF_STEPS_SECONDS.len() - 1);
        let seconds = BACKOFF_STEPS_SECONDS[idx];
        state.retry_not_before = Some(Instant::now() + Duration::from_secs(seconds));
        state.last_error = Some(error.to_owned());
        seconds
    }

    pub(crate) fn reset(&mut self, plugin_id: &str) {
        self.states.remove(plugin_id);
    }
}

#[cfg(test)]
mod tests {
    use super::BackendBackoffTracker;

    #[test]
    fn backs_off_and_clears_on_success() {
        let mut tracker = BackendBackoffTracker::default();
        assert!(tracker.check_allowed("com.example.a").is_ok());

        let s1 = tracker.record_failure("com.example.a", "boom");
        assert_eq!(s1, 10);
        assert!(tracker.check_allowed("com.example.a").is_err());

        let s2 = tracker.record_failure("com.example.a", "boom again");
        assert_eq!(s2, 30);

        let s3 = tracker.record_failure("com.example.a", "boom 3");
        assert_eq!(s3, 60);

        tracker.record_success("com.example.a");
        assert!(tracker.check_allowed("com.example.a").is_ok());
    }
}
