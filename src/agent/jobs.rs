//! A single background comparison per MCP connection. Pause between renders,
//! keeping the reference mask and completed previews. No project files change.
use super::*;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

#[derive(Default)]
struct State {
    paused: bool,
    cancelled: bool,
    completed: usize,
}
#[derive(Default)]
pub(super) struct Progress {
    state: Mutex<State>,
    wake: Condvar,
}
impl Progress {
    pub fn checkpoint(&self, completed: usize) -> Result<()> {
        let mut s = self.state.lock().unwrap();
        s.completed = completed;
        while s.paused && !s.cancelled {
            s = self.wake.wait(s).unwrap()
        }
        if s.cancelled {
            Err(invalid("Experiment cancelled"))
        } else {
            Ok(())
        }
    }
}

pub(super) struct Job {
    pub project: Option<String>,
    pub revision: String,
    token: String,
    total: usize,
    progress: Arc<Progress>,
    worker: JoinHandle<(Session, Result<Value>)>,
}

fn status(token: &str, state: &str, completed: usize, total: usize) -> Value {
    let info = json!({"job":token,"state":state,"completed":completed,"total":total});
    json!({"structuredContent":info,"content":[{"type":"text","text":info.to_string()}]})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    job: String,
    action: String,
}

impl Job {
    pub fn start(mut session: Session, project: Option<String>, args: Value) -> Self {
        let total = args["variants"].as_array().map_or(0, Vec::len) + 1;
        let progress = Arc::new(Progress::default());
        let monitor = progress.clone();
        let revision = session.revision.clone();
        let worker = std::thread::spawn(move || {
            let response = session.run("darkroom_experiment", args, Some(&monitor));
            (session, response)
        });
        Self {
            project,
            revision,
            total,
            token: format!("{:032x}", rand::random::<u128>()),
            progress,
            worker,
        }
    }
    pub fn started(&self) -> Value {
        status(&self.token, "running", 0, self.total)
    }
    pub fn stop(&self) {
        self.progress.state.lock().unwrap().cancelled = true;
        self.progress.wake.notify_all();
    }
    pub fn update(
        slot: &mut Option<Self>,
        cached: &mut Option<Session>,
        args: Value,
    ) -> Result<Value> {
        let cmd: Command = decode(args)?;
        let job = slot.as_ref().ok_or_else(|| invalid("No current job"))?;
        if cmd.job != job.token {
            return Err(invalid("Unknown job"));
        }
        let mut state = job.progress.state.lock().unwrap();
        match cmd.action.as_str() {
            "pause" => state.paused = true,
            "resume" => {
                state.paused = false;
                job.progress.wake.notify_all()
            }
            "cancel" => {
                state.cancelled = true;
                job.progress.wake.notify_all()
            }
            "status" => {}
            _ => return Err(invalid("Unknown job action")),
        }
        if !state.cancelled && !job.worker.is_finished() {
            return Ok(status(
                &job.token,
                if state.paused { "paused" } else { "running" },
                state.completed,
                job.total,
            ));
        }
        let cancelled = state.cancelled;
        drop(state);
        let job = slot.take().unwrap();
        let (session, result) = job
            .worker
            .join()
            .map_err(|_| invalid("Experiment failed"))?;
        *cached = Some(session);
        if cancelled {
            return Ok(status(
                &job.token,
                "cancelled",
                job.progress.state.lock().unwrap().completed,
                job.total,
            ));
        }
        let mut result = result?;
        let info = &mut result["structuredContent"];
        info["state"] = json!("complete");
        info["completed"] = json!(job.total);
        info["total"] = json!(job.total);
        info["job"] = json!(job.token);
        let text = info.to_string();
        result["content"][0]["text"] = json!(text);
        Ok(result)
    }
}
