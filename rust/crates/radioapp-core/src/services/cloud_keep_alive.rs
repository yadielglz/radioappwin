#[cfg(windows)]
use crate::services::log::log_warn;

/// Prevents Windows Cloud PCs (or Linux hosts) from sleeping or starving RadioApp during 24/7 operation.
#[derive(Debug, Default)]
pub struct CloudKeepAliveService {
    keep_awake_active: bool,
    high_priority_active: bool,
}

impl CloudKeepAliveService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_keep_awake_active(&self) -> bool {
        self.keep_awake_active
    }

    pub fn is_high_priority_active(&self) -> bool {
        self.high_priority_active
    }

    pub fn apply(&mut self, keep_system_awake: bool, elevate_priority: bool) {
        self.apply_keep_awake(keep_system_awake);
        self.apply_process_priority(elevate_priority);
    }

    pub fn apply_keep_awake(&mut self, enable: bool) {
        self.keep_awake_active = enable;
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Power::{
                SetThreadExecutionState, ES_AWAYMODE_REQUIRED, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
            };
            let flags = if enable {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_AWAYMODE_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            let res = unsafe { SetThreadExecutionState(flags) };
            if res == 0 {
                log_warn("CloudKeepAlive", "SetThreadExecutionState returned 0.");
            }
        }
    }

    pub fn apply_process_priority(&mut self, high_priority: bool) {
        self.high_priority_active = high_priority;
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS,
                NORMAL_PRIORITY_CLASS,
            };
            let class = if high_priority {
                ABOVE_NORMAL_PRIORITY_CLASS
            } else {
                NORMAL_PRIORITY_CLASS
            };
            let ok = unsafe { SetPriorityClass(GetCurrentProcess(), class) };
            if ok == 0 {
                log_warn("CloudKeepAlive", "SetPriorityClass skipped or denied.");
            }
        }
    }
}

impl Drop for CloudKeepAliveService {
    fn drop(&mut self) {
        self.apply_keep_awake(false);
    }
}
