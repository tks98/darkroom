//! Run the same import as the native app in an isolated process. Its stdout
//! carries stage logs and must never be connected to the MCP transport.
use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

fn response(value: Value) -> Value {
    json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    digest: String,
    mode: Option<String>,
    look: Option<String>,
    #[serde(default)]
    excluded: Vec<usize>,
    image_mode: Option<String>,
}

pub(super) struct Processing {
    input: Value,
    output: PathBuf,
    groups: Vec<Value>,
    scan: Option<Value>,
    recipe: Option<Value>,
    child: Option<Child>,
    progress: Arc<Mutex<Value>>,
    done: bool,
}

impl Drop for Processing {
    fn drop(&mut self) {
        self.cancel()
    }
}

impl Processing {
    pub fn new(source: &Path, output: &Path, darks: Option<&Path>) -> Result<Self> {
        let source = source.canonicalize()?;
        let darks = darks.map(Path::canonicalize).transpose()?;
        if output
            .components()
            .any(|c| c == std::path::Component::ParentDir)
            || fs::symlink_metadata(output).is_ok()
        {
            return Err(invalid("Choose a fresh output project"));
        }
        let output = crate::paths::resolve_path(output);
        if output.starts_with(&source) || darks.as_ref().is_some_and(|d| output.starts_with(d)) {
            return Err(invalid(
                "Output cannot be inside source or calibration folders",
            ));
        }
        let input = json!({"subs":source,"library":darks,"skip_dark":darks.is_none(),"agent":true,"separate":false});
        Ok(Self {
            input,
            output,
            groups: vec![],
            scan: None,
            recipe: None,
            child: None,
            progress: Default::default(),
            done: false,
        })
    }
    fn launch(request: &Value) -> Result<Child> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("import-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        if let Err(e) = child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        Ok(child)
    }
    fn cancel(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn inspect(&mut self, args: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Selection {
            group: Option<usize>,
            excluded: Option<Vec<usize>>,
        }
        let choice: Selection = decode(args)?;
        let mut request = self.input.clone();
        if let Some(mut excluded) = choice.excluded {
            let previous = self.scan.as_ref().filter(|scan| scan["groupDigest"].is_string())
                .ok_or_else(|| invalid("Inspect the light group before excluding frames"))?;
            if choice.group.is_some() {
                return Err(invalid("Review exclusions within the current group"));
            }
            excluded.sort_unstable();
            request["group_digest"] = previous["groupDigest"].clone();
            request["excluded"] = json!(excluded);
        } else {
            request["group"] = match choice.group {
                None => Value::Null,
                Some(n) => self
                    .groups
                    .get(n)
                    .ok_or_else(|| invalid("Choose an available group index"))?["id"]
                    .clone(),
            };
        }
        let output = Self::launch(&request)?.wait_with_output()?;
        if !output.status.success() {
            return Err(invalid("Inspection failed. Check the approved source, supported RGB formats or compatible Seestar lights."));
        }
        let mut info: Value = output
            .stdout
            .split(|&c| c == b'\n')
            .filter_map(|s| s.strip_prefix(b"@scan "))
            .find_map(|s| serde_json::from_slice(s).ok())
            .ok_or_else(|| invalid("Missing inspection"))?;
        if let Some(groups) = info["groups"].as_array() {
            self.scan = None;
            self.groups = groups.clone();
            let choices: Vec<_> = groups
                .iter()
                .enumerate()
                .map(|(n, g)| json!({"group":n,"count":g["count"],"info":g["info"]}))
                .collect();
            return Ok(response(json!({"groups":choices})));
        }
        self.input["group"] = info["group"].clone();
        if info["groupDigest"].is_string() {
            info["excluded"] = request.get("excluded").cloned().unwrap_or(json!([]));
            if request["group_digest"].is_string() {
                let previous = self.scan.as_ref().unwrap();
                info["darkChanged"] = json!(previous["dark"] != info["dark"] || previous["darkDelta"] != info["darkDelta"]);
            }
        }
        self.scan = Some(info.clone());
        let map = info.as_object_mut().unwrap();
        for key in [
            "previews", "frames", "dark", "library", "issue", "group", "groupDigest", "starNet", "target",
        ] {
            map.remove(key);
        }
        map.insert(
            "darkMatched".into(),
            json!(self.scan.as_ref().unwrap()["dark"].is_string()),
        );
        Ok(response(info))
    }

    fn start(&mut self, request: Value) -> Result<Value> {
        let mut child = Self::launch(&request)?;
        let stdout = child.stdout.take().unwrap();
        self.child = Some(child);
        self.recipe = Some(request);
        self.progress = Arc::new(Mutex::new(json!({"state":"running","stage":"prepare"})));
        let progress = self.progress.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Some(stage) = line.strip_prefix("@stage ") {
                    if [
                        "stack", "bge", "color", "denoise", "stretch", "finish", "deconv",
                        "starnet",
                    ]
                    .contains(&stage)
                    {
                        *progress.lock().unwrap() = json!({"state":"running","stage":stage});
                    }
                } else if let Some(record) = line.strip_prefix("@progress ") {
                    let fields: Vec<_> = record.split_whitespace().collect();
                    if let [unit, n, total] = fields.as_slice() {
                        if matches!(*unit, "tiles" | "frames" | "rows") {
                            let mut p = progress.lock().unwrap();
                            p["progress"] = json!({"unit":unit,"done":n.parse::<usize>().ok(),"total":total.parse::<usize>().ok()});
                        }
                    }
                }
            }
        });
        Ok(response(json!({"state":"running","stage":"prepare"})))
    }
    fn resumable(&self) -> bool {
        self.recipe.is_some() && self.output.join(".darkroom-import.json").is_file()
    }

    pub fn call(
        &mut self,
        name: &str,
        args: Value,
        cache: &mut Option<Session>,
        metrics_only: bool,
    ) -> Result<Value> {
        if self.done {
            if name == "darkroom_sky" && args == json!({}) {
                let map = crate::sky::map(&self.output, [0;4], false)
                    .map_err(|_| invalid("A confirmed sky solution and installed sky catalogue are required"))?;
                return Ok(response(map));
            }
            if name == "darkroom_processing" && args == json!({"action":"status"}) {
                return Ok(response(self.progress.lock().unwrap().clone()));
            }
            if name != "darkroom_export" || metrics_only {
                return Err(invalid("Project already finished"));
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Export {
                format: String,
                #[serde(default)]
                settings: Controls,
            }
            let exp: Export = decode(args)?;
            let session = cache
                .as_mut()
                .ok_or_else(|| invalid("Finish the active experiment first"))?;
            let image = session.edit.render(&exp.settings, None)?;
            let mut name = format!("edit-{:016x}", rand::random::<u64>());
            match exp.format.as_str() {
                "jpeg" => {
                    name += ".jpg";
                    crate::image_io::write_jpeg_rgb(&self.output.join(&name), &image, 95)?
                }
                "tiff" => {
                    name += ".tif";
                    crate::image_io::write_tiff_u16_rgb(&self.output.join(&name), &image)?
                }
                _ => return Err(invalid("Choose jpeg or tiff")),
            }
            return Ok(response(json!({"file":name,"settings":exp.settings})));
        }
        if name == "darkroom_processing" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Action {
                action: String,
            }
            let command: Action = decode(args)?;
            match command.action.as_str() {
                "cancel" if self.child.is_some() => {
                    self.cancel();
                    return Ok(response(
                        json!({"state":"cancelled","resumable":self.resumable()}),
                    ));
                }
                "resume" if self.child.is_none() && self.resumable() => {
                    let mut request = self.recipe.clone().unwrap();
                    request["resume"] = json!(true);
                    return self.start(request);
                }
                "status" => {}
                _ => return Err(invalid("Unavailable processing action")),
            }
            let child = self
                .child
                .as_mut()
                .ok_or_else(|| invalid("No running import"))?;
            let Some(status) = child.try_wait()? else {
                return Ok(response(self.progress.lock().unwrap().clone()));
            };
            self.child = None;
            if !status.success() {
                return Ok(response(
                    json!({"state":"failed","stage":self.progress.lock().unwrap()["stage"],"resumable":self.resumable(),"hint":"Check the local project logs, source files, model setup and available space."}),
                ));
            }
            let path = self.output.join("final.tif");
            let image = crate::image_io::read_tiff_rgb(&path)?;
            let revision = crate::models::sha256_file(&path)?;
            *cache = Some(Session {
                edit: Experiment::new(
                    image,
                    KEYS.into_iter().map(|k| (k.to_owned(), 0.)).collect(),
                    [0; 4],
                )?,
                revision: revision.clone(),
                metrics_only,
                proposal: None,
            });
            self.done = true;
            let result = json!({"state":"complete","revision":revision,"outputs":["final.tif","final.jpg"]});
            self.progress = Arc::new(Mutex::new(result.clone()));
            return Ok(response(result));
        }
        if self.child.is_some() {
            return Err(invalid("Poll the current import first"));
        }
        if name == "darkroom_inspect_source" {
            return self.inspect(args);
        }
        let scan = self
            .scan
            .as_ref()
            .ok_or_else(|| invalid("Inspect the source first"))?;
        if name == "darkroom_frames" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Page {
                #[serde(default)]
                offset: usize,
            }
            let page: Page = decode(args)?;
            let rows:Vec<_>=scan["frames"].as_array().ok_or_else(||invalid("No raw frames"))?.iter().enumerate().skip(page.offset).take(100)
                .map(|(i,v)|json!({"index":i,"stars":v["stars"],"width":v["fwhm"],"roundness":v["roundness"],"sky":v["bkg"],"flags":v["flags"]})).collect();
            return Ok(response(json!({"frames":rows,"count":scan["count"]})));
        }
        if name != "darkroom_process" {
            return Err(invalid("Finish processing before editing"));
        }
        let mut recipe: Recipe = decode(args)?;
        recipe.excluded.sort_unstable();
        if scan["digest"] != recipe.digest {
            return Err(invalid("Scan changed"));
        }
        if self.resumable() {
            return Err(invalid("Resume the existing project or start a new server with a fresh destination"));
        }
        let mut request = self.input.clone();
        let image = scan["imageFormat"].is_string();
        if image {
            if recipe.mode.is_some() || recipe.look.is_some() || !recipe.excluded.is_empty() {
                return Err(invalid("Stack settings require original lights"));
            }
            if !matches!(
                recipe.image_mode.as_deref(),
                Some("linear" | "stretch" | "display")
            ) || (scan["displayOnly"] == true && recipe.image_mode.as_deref() != Some("display"))
            {
                return Err(invalid("Choose an explicit image mode"));
            }
        } else if scan["excluded"] != json!(recipe.excluded) {
            return Err(invalid("Inspect the source with these exclusions first, then use the reviewed digest"));
        } else if recipe.image_mode.is_some()
            || recipe
                .excluded
                .iter()
                .any(|&i| i >= scan["count"].as_u64().unwrap_or(0) as usize)
            || !matches!(
                recipe.look.as_deref(),
                None | Some("galaxy" | "nebula" | "cluster")
            )
            || !matches!(
                recipe.mode.as_deref(),
                None | Some("recommended" | "detail" | "integration")
            )
        {
            return Err(invalid("Invalid raw processing recipe"));
        }
        request["work"] = json!(self.output);
        request["look"] = recipe
            .look
            .map(Value::String)
            .unwrap_or_else(|| scan["look"].clone());
        request["digest"] = json!(recipe.digest);
        request["excluded"] = json!(recipe.excluded);
        request["mode"] = json!(recipe.mode.as_deref().unwrap_or("recommended"));
        request["image_mode"] = json!(recipe.image_mode);
        request["recovery_id"] = json!(format!("{:032x}", rand::random::<u128>()));
        self.start(request)
    }
}
