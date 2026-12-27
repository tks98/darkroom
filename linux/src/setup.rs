//! One cancellation request covers every file and the final setup check.
use std::process::ChildStdin;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    stopped: bool,
    stdin: Option<ChildStdin>,
}

#[derive(Clone, Default)]
pub struct SetupJob(Arc<Mutex<State>>);

impl SetupJob {
    pub fn stop(&self) {
        let mut state = self.0.lock().unwrap();
        state.stopped = true;
        // EOF asks the helper to clean its own partial and bounds stalled reads.
        state.stdin.take();
    }

    pub fn stopped(&self) -> bool {
        self.0.lock().unwrap().stopped
    }

    pub fn attach(&self, stdin: ChildStdin) {
        let mut state = self.0.lock().unwrap();
        // A stop can race helper startup. Drop the new pipe too in that case.
        if !state.stopped {
            state.stdin = Some(stdin);
        }
    }
}

pub fn needs_setup(ready: bool, mode: Option<&str>) -> bool {
    !ready && !matches!(mode, Some("display" | "stretch"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn stop_closes_current_and_late_setup_pipes() {
        let batch = SetupJob::default();
        for _ in 0..2 {
            let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
            batch.attach(child.stdin.take().unwrap());
            if !batch.stopped() {
                batch.clone().stop();
            }
            for _ in 0..100 {
                if child.try_wait().unwrap().is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if child.try_wait().unwrap().is_none() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("setup helper did not receive EOF");
            }
            assert!(batch.stopped());
        }
    }

    #[test]
    fn only_full_processing_needs_setup_on_review_and_resume() {
        for mode in [None, Some("linear"), Some("recommended")] {
            assert!(needs_setup(false, mode));
            assert!(!needs_setup(true, mode));
        }
        for mode in ["display", "stretch"] {
            assert!(!needs_setup(false, Some(mode)));
        }
    }
}
