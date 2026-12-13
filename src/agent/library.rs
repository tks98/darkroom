//! Access only Mac-published snapshots. Never resolve agent-supplied paths.
//! One cached image across all projects, rechecking the grant on every call.
use super::*;

#[derive(Deserialize, PartialEq)]
struct Grant {
    title: String,
    revision: String,
}

pub(super) struct Router {
    pub library: Option<PathBuf>,
    pub metrics_only: bool,
    pub proposals: bool,
    pub processing: Option<processing::Processing>,
    cached: Option<Session>,
    pub mcp: bool,
    job: Option<jobs::Job>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn grant(root: &Path, id: &str) -> Result<Grant> {
    let denied = || invalid("Project unavailable. Refresh the shared project list.");
    if !valid_id(id) {
        return Err(denied());
    }
    let dir = root.join(id);
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Err(denied());
    }
    let bytes = read(&dir.join("access.json"), 4096).map_err(|_| denied())?;
    let access: Grant = serde_json::from_slice(&bytes).map_err(|_| denied())?;
    if !valid_id(&access.revision)
        || access.title.chars().count() > 80
        || access.title.chars().any(char::is_control)
    {
        return Err(denied());
    }
    Ok(access)
}

impl Router {
    pub fn new(options: Options, mcp: bool) -> Result<Self> {
        let metrics_only = options.metrics_only;
        let library = options.library.clone();
        let proposals = options.proposal.is_some() || options.allow_proposals;
        let processing = if let Some(source) = options.source.as_deref() {
            if !mcp { return Err(invalid("Source processing requires MCP")) }
            Some(processing::Processing::new(source, options.output.as_deref().unwrap(), options.darks.as_deref())?)
        } else { None };
        let cached = if library.is_none() && processing.is_none() {
            Some(Session::open(
                options
                    .session
                    .as_deref()
                    .ok_or_else(|| invalid("Select a session or library"))?,
                metrics_only,
                options.proposal,
            )?)
        } else {
            None
        };
        Ok(Self {
            library,
            metrics_only,
            proposals,
            processing,
            cached,
            mcp,
            job: None,
        })
    }

    fn dispatch(&mut self, name: &str, args: Value, project: Option<String>) -> Result<Value> {
        if self.mcp && name == "darkroom_start_experiment" {
            let job = jobs::Job::start(self.cached.take().unwrap(), project, args);
            let response = job.started();
            self.job = Some(job);
            return Ok(response);
        }
        self.cached
            .as_mut()
            .ok_or_else(|| invalid("Session unavailable"))?
            .run(name, args, None)
    }

    pub fn call(&mut self, name: &str, mut args: Value) -> Result<Value> {
        if let Some(job) = self.job.as_ref() {
            if let (Some(root), Some(project)) = (&self.library, &job.project) {
                if !grant(&root, project).is_ok_and(|g| g.revision == job.revision) {
                    job.stop();
                    self.job = None;
                    return Err(invalid(
                        "Project no longer available. Restart the comparison.",
                    ));
                }
            }
            if name == "darkroom_job" {
                return jobs::Job::update(&mut self.job, &mut self.cached, args);
            }
            return Err(invalid("Collect or cancel the current comparison first"));
        }
        if name == "darkroom_job" {
            return Err(invalid("No current job"));
        }
        if let Some(worker) = &mut self.processing {
            if matches!(name, "darkroom_inspect_source" | "darkroom_frames" | "darkroom_process" | "darkroom_processing" | "darkroom_export" | "darkroom_sky") {
                return worker.call(name, args, &mut self.cached, self.metrics_only)
            }
            if self.cached.is_none() { return Err(invalid("Finish processing before editing")) }
        }
        let Some(root) = self.library.clone() else {
            let response = self.dispatch(name, args, None);
            if let Some(session) = &self.cached {
                self.proposals = session.proposal.is_some()
            }
            return response;
        };
        if name == "darkroom_list_projects" && args == json!({}) {
            let mut projects = Vec::new();
            if root.try_exists()? {
                for entry in fs::read_dir(&root)?.flatten() {
                    let Some(id) = entry.file_name().to_str().map(String::from) else {
                        continue;
                    };
                    if let Ok(access) = grant(&root, &id) {
                        projects.push(
                            json!({"project":id,"title":access.title,"revision":access.revision}),
                        );
                    }
                }
            }
            projects.sort_by(|a, b| a["project"].as_str().cmp(&b["project"].as_str()));
            let listing = json!({"projects":projects});
            return Ok(
                json!({"content":[{"type":"text","text":listing.to_string()}],"structuredContent":listing}),
            );
        }
        let id = args
            .as_object_mut()
            .and_then(|m| m.remove("project"))
            .ok_or_else(|| invalid("Choose a shared project"))?;
        let id = id.as_str().ok_or_else(|| invalid("Invalid project ID"))?;
        let access = grant(&root, id)?;
        let dir = root.join(id);
        let dest = dir.join("proposal.json");
        let proposal = (self.proposals && !dest.try_exists()?).then_some(dest);
        if self
            .cached
            .as_ref()
            .is_none_or(|s| s.revision != access.revision)
        {
            self.cached = None;
            let next = Session::open(&dir, self.metrics_only, None)?;
            if next.revision != access.revision {
                return Err(invalid("Snapshot is being updated"));
            }
            self.cached = Some(next)
        }
        let session = self.cached.as_mut().unwrap();
        session.proposal = proposal;
        let result = self.dispatch(name, args, Some(id.to_owned()))?;
        if grant(&root, id)? != access {
            return Err(invalid("Project changed. Refresh the shared project list."));
        }
        Ok(result)
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.stop()
        }
    }
}
