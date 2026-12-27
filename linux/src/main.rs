//! Darkroom for Linux. Processing stays in the workspace executable.
mod editor;
mod library;
mod review;
use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, String>;

// Keep ownership of the child while it can be stopped. Never signal a saved PID.
type Job = Arc<Mutex<std::process::Child>>;
enum Event {
    Started(Job),
    Stage(String),
    Progress(u64, u64),
}

struct LibraryRow {
    modified: std::time::SystemTime,
    project: library::Entry,
    status: &'static str,
    action: &'static str,
}

enum Step {
    Check,
    Setup(Vec<String>, String),
    Groups(PathBuf, Vec<Value>),
    DarkIssue(PathBuf, String, Option<PathBuf>, Option<String>),
    Review(PathBuf, Value, bool),
    Photo(PathBuf, gtk::gdk::Texture, bool, Option<PathBuf>),
    Frames(Vec<Value>),
    Calibration(Value, std::collections::BTreeSet<usize>),
    Library(Vec<LibraryRow>),
    InvalidPhoto(String),
    Saved(PathBuf),
}

fn progress_label(done: u64, total: u64) -> String {
    if total == 0 {
        return String::new();
    }
    format!(" · {}%", done.min(total).saturating_mul(100) / total)
}

fn stage_label(stage: &str) -> String {
    match stage {
        "stack" => "Aligning and stacking",
        "bge" => "Correcting background",
        "color" => "Calibrating colour",
        "denoise" => "Reducing noise",
        "stretch" => "Revealing detail",
        "finish" => "Finishing photograph",
        s if s.parse::<u8>().is_ok() => return format!("Downloading · {s}%"),
        s => s,
    }
    .to_owned()
}

fn helper(args: &[&str], input: Option<Value>, tx: &Sender<Event>) -> Result<Value> {
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("workspace");
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start workspace. {e}"))?;
    let errors = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        BufReader::new(errors)
            .lines()
            .map_while(std::result::Result::ok)
            .filter(|s| !s.is_empty())
            .last()
    });
    let mut stdin = child.stdin.take().unwrap();
    let send = input.map(|v| stdin.write_all(v.to_string().as_bytes()));
    drop(stdin);
    let output = child.stdout.take().unwrap();
    let job = Arc::new(Mutex::new(child));
    if args == ["--session"] {
        let _ = tx.send(Event::Started(job.clone()));
    }
    let mut scan = None;
    for line in BufReader::new(output)
        .lines()
        .map_while(std::result::Result::ok)
    {
        if let Some(s) = line.strip_prefix("@scan ") {
            scan = Some(serde_json::from_str(s));
        } else if let Some(stage) = line.strip_prefix("@stage ") {
            let _ = tx.send(Event::Stage(stage_label(stage)));
        } else if let Some(record) = line.strip_prefix("@progress ") {
            let mut words = record.split_whitespace().skip(1);
            if let (Some(done), Some(total)) = (
                words.next().and_then(|v| v.parse().ok()),
                words.next().and_then(|v| v.parse().ok()),
            ) {
                let _ = tx.send(Event::Progress(done, total));
            }
        }
    }
    let status = job.lock().unwrap().wait().map_err(|e| e.to_string())?;
    let diagnostic = reader.join().ok().flatten();
    if status.code().is_none() {
        return Err("Processing stopped. Your original files are unchanged.".into());
    }
    if !status.success() {
        return Err(diagnostic.unwrap_or_else(|| {
            format!("Workspace stopped ({status}). Check memory and disk space.")
        }));
    }
    if let Some(Err(e)) = send {
        return Err(e.to_string());
    }
    Ok(scan
        .transpose()
        .map_err(|e| format!("Invalid workspace response. {e}"))?
        .unwrap_or(Value::Null))
}

fn setup_error(error: String) -> String {
    let diagnostic = error.to_ascii_lowercase();
    if [
        "dns failed",
        "failed to lookup address",
        "network is unreachable",
        "timed out",
        "connection refused",
        "temporary failure in name resolution",
    ]
    .iter()
    .any(|s| diagnostic.contains(s))
    {
        return "Couldn’t reach the download server. Check your internet connection, then choose Download files again.".into();
    }
    error
}

fn setup(tx: &Sender<Event>) -> Result<Step> {
    let state = helper(&["--setup", "check"], None, tx)?;
    if state["runtime"] != true {
        return Err("ONNX Runtime is unavailable.".into());
    }
    let mut missing = vec![];
    for item in state["files"].as_array().ok_or("No setup information")? {
        match item["state"].as_str() {
            Some("ready") => (),
            Some("missing") => {
                missing.push(item["id"].as_str().ok_or("Missing file ID")?.to_owned())
            }
            _ => return Err(format!("Check the processing file at {}", item["path"])),
        }
    }
    let device = state["gpu"].as_str().unwrap_or("CPU");
    let provider = state["provider"].as_str().unwrap_or("CPU");
    Ok(Step::Setup(
        missing,
        format!("Stacking available · {device}\nInference available · {provider}"),
    ))
}

fn review(
    source: PathBuf,
    skip_dark: bool,
    parent: Option<PathBuf>,
    group: Option<String>,
    tx: &Sender<Event>,
) -> Result<Step> {
    let path = source
        .to_str()
        .ok_or("Choose a folder with a UTF-8 path.")?;
    let mut scan = helper(
        &["--session"],
        Some(
            json!({"subs":path,"group":group,"parent":parent,"skip_dark":skip_dark,"scan_detail":"samples"}),
        ),
        tx,
    )?;
    if let Some(parent) = parent {
        scan["parent"] = json!(parent);
        if scan["priorLook"].is_string() {
            scan["look"] = scan["priorLook"].clone();
        }
    }
    review_scan(source, scan, skip_dark)
}

fn review_scan(source: PathBuf, scan: Value, skip_dark: bool) -> Result<Step> {
    if let Some(groups) = scan["groups"].as_array() {
        if groups.is_empty() || groups.iter().any(|g| !g["id"].is_string()) {
            return Err("No compatible exposure groups found.".into());
        }
        return Ok(Step::Groups(source, groups.clone()));
    }
    if !scan["digest"].is_string() || !scan["look"].is_string() {
        return Err("No compatible session found.".into());
    }
    if let Some(msg) = scan["issue"].as_str() {
        if skip_dark || !scan["dark"].is_null() {
            return Err(msg.into());
        }
        return Ok(Step::DarkIssue(
            source,
            msg.into(),
            scan["parent"].as_str().map(PathBuf::from),
            scan["group"].as_str().map(String::from),
        ));
    }
    Ok(Step::Review(source, scan, skip_dark))
}

fn process(entry: library::Entry, resume: bool, tx: &Sender<Event>) -> Result<Step> {
    let request = if resume {
        entry.resume_request()?
    } else {
        entry.request.clone()
    };
    if let Err(error) = helper(&["--session"], Some(request), tx) {
        if !resume {
            entry.forget_unstarted();
        }
        return Err(error);
    }
    let finished = photo(entry.work.clone(), tx)?;
    entry.save(true)?;
    Ok(finished)
}

fn validate_finals(work: &Path, tx: &Sender<Event>) -> Result<bool> {
    let work = work.to_str().ok_or("Choose a folder with a UTF-8 path.")?;
    let response = helper(&["--validate-finals"], Some(json!({"work":work})), tx)?;
    check_validation(&response)?;
    Ok(response["canAdd"] == true)
}

fn check_validation(response: &Value) -> Result<()> {
    if response["valid"] != true {
        return Err(
            "Could not verify the finished JPEG and TIFF. Choose a finished project.".into(),
        );
    }
    Ok(())
}

fn photo(work: PathBuf, tx: &Sender<Event>) -> Result<Step> {
    let can_add = validate_finals(&work, tx)?;
    // GDK textures are immutable. Decode on the worker, then hand GTK a ready paintable.
    let texture = gtk::gdk::Texture::from_filename(work.join("final.jpg"))
        .map_err(|e| format!("Could not display the finished photograph. {e}"))?;
    let previous = library::list(&library::root())
        .unwrap_or_default()
        .into_iter()
        .find(|(_, e)| e.work == work)
        .and_then(|(_, e)| e.request["parent"].as_str().map(PathBuf::from));
    Ok(Step::Photo(work, texture, can_add, previous))
}

fn export(from: &Path, to: PathBuf, tx: &Sender<Event>) -> Result<Step> {
    let work = from.parent().ok_or("Missing project folder.")?;
    let verified = verified_input(from, || validate_finals(work, tx).map(|_| ()));
    match verified {
        Ok(input) => copy_export(input, to),
        Err(error) => Ok(Step::InvalidPhoto(error)),
    }
}

// Pin the source across validation and copying. A concurrent finish replaces
// outputs by rename, so reopening the path could export a different image.
fn verified_input(from: &Path, validate: impl FnOnce() -> Result<()>) -> Result<std::fs::File> {
    use std::os::unix::fs::MetadataExt;
    let signature = |m: std::fs::Metadata| (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec());
    let changed = || "The photograph changed. Reopen the project before exporting.".to_string();
    let before = std::fs::symlink_metadata(from).map_err(|_| changed())?;
    if !before.is_file() {
        return Err(changed());
    }
    let input = std::fs::File::open(from).map_err(|_| changed())?;
    validate()?;
    let after = std::fs::symlink_metadata(from).map_err(|_| changed())?;
    let expected = signature(before);
    if signature(after) != expected
        || signature(input.metadata().map_err(|_| changed())?) != expected
    {
        return Err(changed());
    }
    Ok(input)
}

fn copy_export(mut input: std::fs::File, to: PathBuf) -> Result<Step> {
    let mut out =
        std::fs::File::create_new(&to).map_err(|e| format!("Choose a new filename. {e}"))?;
    if let Err(e) = std::io::copy(&mut input, &mut out).and_then(|_| out.sync_all()) {
        drop(out);
        let _ = std::fs::remove_file(&to);
        return Err(e.to_string());
    }
    Ok(Step::Saved(to))
}

fn sample_indices(count: usize) -> Vec<usize> {
    match count {
        0..=3 => (0..count).collect(),
        _ => vec![0, count / 2, count - 1],
    }
}

// Reuse the small monochrome JPEGs already produced during inspection.
fn samples(scan: &Value) -> Option<gtk::Box> {
    let previews = scan["previews"].as_array()?;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_halign(gtk::Align::Center);
    for i in sample_indices(previews.len()) {
        let Some(encoded) = previews[i].as_str() else {
            continue;
        };
        let bytes = glib::Bytes::from_owned(glib::base64_decode(encoded));
        let Ok(texture) = gtk::gdk::Texture::from_bytes(&bytes) else {
            continue;
        };
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let image = gtk::Picture::for_paintable(&texture);
        image.set_size_request(90, 140);
        let caption = format!("Frame {}", i + 1);
        image.set_alternative_text(Some(&caption));
        column.append(&image);
        let label = gtk::Label::new(Some(&caption));
        label.add_css_class("caption");
        column.append(&label);
        row.append(&column);
    }
    row.first_child().map(|_| row)
}

struct Window {
    shell: adw::ApplicationWindow,
    actions: gtk::Box,
    mode: RefCell<Step>,
    title: gtk::Label,
    details: gtk::Label,
    status: gtk::Label,
    busy: gtk::Spinner,
    progress: gtk::ProgressBar,
    folder: gtk::Button,
    cancel: gtk::Button,
    child: RefCell<Option<Job>>,
    picture: gtk::Picture,
    empty: adw::StatusPage,
    primary: gtk::Button,
    jpeg: gtk::Button,
    tiff: gtk::Button,
    new: gtk::Button,
    edit: gtk::Button,
    add: gtk::Button,
    prior: gtk::Button,
    frames: gtk::Button,
    excluded: RefCell<std::collections::BTreeSet<usize>>,
    recipe: gtk::DropDown,
    look: gtk::DropDown,
}

impl Window {
    // Give keyboard and screen-reader users a stable result after a background
    // action. Never move focus or read the timer on each progress tick.
    fn result_message(&self, text: &str) {
        self.status.set_label(text);
        self.status.set_selectable(true);
        self.status.grab_focus();
    }

    fn job_error(&self, text: &str) {
        self.status.set_label(text);
        gtk::AlertDialog::builder()
            .message(text)
            .modal(true)
            .build()
            .show(Some(&self.shell));
    }

    fn run(
        self: &Rc<Self>,
        message: &str,
        task: impl FnOnce(&Sender<Event>) -> Result<Step> + Send + 'static,
    ) {
        if self.busy.is_spinning() {
            return;
        }
        self.status.set_selectable(false);
        let resuming = message == "Resuming photograph";
        let processing = resuming || message == "Processing";
        let old_title = self.empty.title();
        let old_heading = self.title.text();
        let old_details = self.details.text();
        let old_child = self.empty.child();
        let was_photo = self.picture.is_visible();
        let old_description = self.empty.description();
        if processing {
            if resuming {
                // The library can resume a different project from the one on screen.
                self.title.set_label(message);
                self.details.set_label(
                    "Using the saved settings. Completed steps will be reused where possible.",
                );
                self.actions.set_visible(false);
            }
            self.picture.set_visible(false);
            self.empty.set_visible(true);
            self.empty.set_child(None::<&gtk::Widget>);
            self.empty.set_title("Processing photograph");
            self.empty
                .set_description(Some("Your originals stay untouched."));
        }
        self.cancel.set_sensitive(true);
        self.status.set_label(message);
        self.actions.set_sensitive(false);
        self.busy.start();
        let (tx, rx) = mpsc::channel();
        let worker = gio::spawn_blocking(move || task(&tx));
        let ui = self.clone();
        let start = std::time::Instant::now();
        let mut phase = message.to_owned();
        let mut percent = String::new();
        // Only progress needs throttling. Finish immediately on the main context,
        // even if the entire job took less than one timer interval.
        let timer = glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
            for event in rx.try_iter() {
                match event {
                    Event::Started(child) => {
                        ui.child.replace(Some(child));
                        // The first stage starts after the durable project checkpoint.
                        ui.cancel.set_visible(!processing);
                    }
                    Event::Stage(s) => {
                        if processing {
                            ui.cancel.set_visible(true);
                            ui.empty.set_title(&s);
                        }
                        ui.progress.set_visible(false);
                        phase = s;
                        percent.clear();
                    }
                    Event::Progress(done, total) => {
                        ui.progress.set_visible(total > 0);
                        if total > 0 {
                            ui.progress
                                .set_fraction(done.min(total) as f64 / total as f64);
                        }
                        percent = progress_label(done, total);
                    }
                }
            }
            let s = start.elapsed().as_secs();
            ui.status
                .set_label(&format!("{phase}{percent}  ·  {}:{:02}", s / 60, s % 60));
            glib::ControlFlow::Continue
        });
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let result = worker.await;
            timer.remove();
            ui.busy.stop();
            ui.progress.set_visible(false);
            ui.child.replace(None);
            ui.cancel.set_visible(false);
            ui.actions.set_sensitive(true);
            if resuming {
                ui.details.set_label(&old_details);
                ui.actions.set_visible(true);
            }
            if processing {
                ui.title.set_label(&old_heading);
                ui.picture.set_visible(was_photo);
                ui.empty.set_visible(!was_photo);
                ui.empty.set_child(old_child.as_ref());
                ui.empty.set_title(&old_title);
                ui.empty.set_description(old_description.as_deref());
            }
            match result {
                Ok(Err(_)) if !ui.cancel.is_sensitive() => ui.result_message(if processing {
                    "Cancelled. Open Project library to resume. Your originals are unchanged."
                } else {
                    "Inspection cancelled. Your originals are unchanged."
                }),
                Ok(Ok(step)) => ui.display(step),
                Ok(Err(e)) => ui.job_error(&e),
                Err(_) => ui.job_error("The job stopped unexpectedly."),
            }
        });
    }

    fn calibration_details(&self, scan: &Value, skip_dark: bool) {
        let text = |k: &str| scan[k].as_str().unwrap_or_default();
        let dark = if skip_dark {
            "Processing without a master dark.".into()
        } else if let Some(name) = scan["dark"].as_str() {
            let mut description = format!("Master dark · {name}");
            if let Some(delta) = scan["darkDelta"].as_f64() {
                description.push_str(&format!("\nTemperature difference · {delta:.1} °C"));
                if delta > 5. {
                    description.push_str(" · Check the dark temperature.");
                }
            }
            description
        } else {
            "No matching dark found.".into()
        };
        self.details.set_label(&format!(
            "{}\n{} frames × {} s\n{} flagged\n\nRecommended look · {}\n{}\n\n{}",
            text("camera"),
            scan["count"],
            scan["exposure"],
            scan["flagged"],
            text("look"),
            text("reason"),
            dark
        ));
        if scan["parent"].is_string() {
            self.details.set_label(&format!(
                "{}\nAdding to {} previous frames. A new project will be created.",
                self.details.text(),
                scan["priorCount"]
            ));
        }
    }

    fn display(self: &Rc<Self>, step: Step) {
        if let Step::Calibration(update, excluded) = step {
            if let Step::Review(_, scan, skip) = &mut *self.mode.borrow_mut() {
                for key in ["digest", "dark", "darkDelta", "library", "issue"] {
                    scan[key] = update[key].clone();
                }
                self.frames
                    .set_label(&format!("Review frames · {} excluded", excluded.len()));
                self.excluded.replace(excluded);
                self.calibration_details(scan, *skip);
                self.status.set_label("");
            }
            return;
        }
        if let Step::Frames(cards) = step {
            self.status.set_label("");
            review::show(self, cards);
            return;
        }
        if let Step::Groups(source, groups) = step {
            self.status.set_label("");
            self.groups(source, groups);
            return;
        }
        if let Step::Library(entries) = step {
            self.status.set_label("");
            self.library(entries);
            return;
        }
        if let Step::Saved(file) = step {
            self.result_message(&format!("Saved {}", file.display()));
            return;
        }
        self.status.set_label("");
        let finished = matches!(&step, Step::Photo(..));
        self.new
            .set_visible(finished || matches!(step, Step::Review(..) | Step::DarkIssue(..)));
        self.jpeg.set_visible(finished);
        self.tiff.set_visible(finished);
        self.folder.set_visible(finished);
        self.edit.set_visible(finished);
        self.add.set_visible(false);
        self.prior.set_visible(false);
        self.frames.set_visible(false);
        self.frames.set_label("Review frames…");
        self.excluded.borrow_mut().clear();
        self.recipe.set_visible(false);
        self.look.set_visible(false);
        self.empty.set_child(None::<&gtk::Widget>);
        self.picture.set_visible(finished);
        self.empty.set_visible(!finished);
        self.primary.set_visible(!finished);
        match &step {
            Step::Check => self.primary.set_label("Check setup"),
            Step::Setup(files, hardware) => {
                self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
                self.empty.set_title(if files.is_empty() {
                    "Open a Seestar folder"
                } else {
                    "Set up Darkroom"
                });
                self.empty.set_description(Some(if files.is_empty() {
                    "Choose a Light folder with one target, filter and exposure length. Your originals stay untouched."
                }else{"Download the background and noise models and colour data once. Existing projects can still be opened."}));
                self.title.set_label(if files.is_empty() {
                    "Start a photograph"
                } else {
                    "Processing files"
                });
                let note = if files.is_empty() {
                    "Processing files are ready."
                } else {
                    "Download the missing models and colour profiles before opening a folder. Allow about 750 MB."
                };
                self.details.set_label(&format!("{note}\n\n{hardware}"));
                self.primary.set_label(if files.is_empty() {
                    "Choose exposures"
                } else {
                    "Download files"
                });
            }
            Step::DarkIssue(_, issue, ..) => {
                self.title.set_label("Dark library unavailable");
                self.details.set_label(issue);
                self.empty.set_title("No usable master dark");
                self.empty.set_description(Some("A master dark helps remove hot pixels and sensor noise. You can review the exposures without one, or choose New photograph after fixing the library."));
                self.primary.set_label("Continue without a dark");
            }
            Step::Review(_, scan, _) if scan["imageFormat"].is_string() => {
                self.title
                    .set_label(scan["target"].as_str().unwrap_or("Photograph"));
                self.empty.set_title("Import an RGB photograph");
                self.empty.set_description(Some(
                    "A new project will be created. Your original stays unchanged.",
                ));
                let hint = if scan["displayOnly"] == true {
                    "Ready for editing."
                } else {
                    "Choose linear for an unstretched stack. Full processing requires model setup."
                };
                self.details.set_label(&format!(
                    "{} · {} × {} px\n{}",
                    scan["imageFormat"].as_str().unwrap_or("RGB"),
                    scan["width"],
                    scan["height"],
                    hint
                ));
                self.primary.set_label("Process photograph");
            }
            Step::Review(_, scan, skip_dark) => {
                self.frames.set_visible(true);
                self.look.set_selected(match scan["look"].as_str() {
                    Some("nebula") => 1,
                    Some("cluster") => 2,
                    _ => 0,
                });
                self.look.set_visible(true);
                let text = |k: &str| scan[k].as_str().unwrap_or_default();
                self.title.set_label(text("target"));
                self.empty.set_title("Ready to process");
                let frames = samples(scan);
                self.empty.set_child(frames.as_ref());
                self.empty.set_description(Some(if frames.is_some() {
                    "Sample exposures in black and white. Colour appears during processing."
                } else {
                    "Check the exposure count and recommended look."
                }));
                self.calibration_details(scan, *skip_dark);
                self.primary.set_label("Process photograph");
            }
            Step::InvalidPhoto(error) => {
                self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
                self.title.set_label("Check the project files");
                self.details.set_label(error);
                self.empty.set_title("Export stopped");
                self.empty.set_description(Some(
                    "Restore the finished files and open the project again.",
                ));
                self.primary.set_visible(false);
                self.new.set_visible(true);
            }
            Step::Photo(_, texture, can_add, previous) => {
                self.prior.set_visible(previous.is_some());
                self.add.set_visible(*can_add);
                self.title.set_label("Finished photograph");
                self.details.set_label("Your project is saved. Choose JPEG for sharing or 16-bit TIFF for further editing.");
                self.picture.set_paintable(Some(texture));
            }
            Step::Frames(_)
            | Step::Calibration(..)
            | Step::Saved(_)
            | Step::Library(_)
            | Step::Groups(..) => {
                unreachable!()
            }
        }
        if let Step::Review(_, scan, _) = &step {
            let choices = gtk::StringList::new(&[]);
            let mut selected = 0;
            for item in scan["modes"].as_array().into_iter().flatten() {
                if item["id"] == scan["priorMode"] {
                    selected = choices.n_items();
                }
                choices.append(item["label"].as_str().unwrap_or_default());
            }
            self.recipe.set_model(Some(&choices));
            self.recipe.set_selected(selected);
            self.recipe.set_visible(choices.n_items() > 0);
        }
        self.mode.replace(step);
        if finished {
            self.jpeg.grab_focus();
        }
    }

    fn choose(self: &Rc<Self>, project: bool) {
        self.pick(project, None);
    }

    fn pick(self: &Rc<Self>, project: bool, parent: Option<PathBuf>) {
        let ui = self.clone();
        let picker = gtk::FileDialog::builder()
            .title(if parent.is_some() {
                "Choose additional exposures"
            } else if project {
                "Open finished project"
            } else {
                "Choose a Seestar Light folder"
            })
            .build();
        picker.select_folder(
            Some(&self.shell),
            None::<&gio::Cancellable>,
            move |result| {
                let Ok(file) = result else { return };
                let Some(path) = file.path() else {
                    ui.status.set_label("Choose a local folder.");
                    return;
                };
                if project {
                    ui.run("Checking photograph", move |tx| photo(path, tx));
                } else {
                    ui.run("Inspecting exposures", move |tx| {
                        review(path, false, parent, None, tx)
                    });
                }
            },
        );
    }

    fn primary(self: &Rc<Self>) {
        match &*self.mode.borrow() {
            Step::Check => self.run("Checking setup", setup),
            Step::Setup(files, _) if files.is_empty() => self.choose(false),
            Step::Setup(files, _) => {
                let pending = files.clone();
                self.run("Setting up", move |tx| {
                    for file in pending {
                        helper(&["--setup", &file], None, tx).map_err(setup_error)?;
                    }
                    setup(tx)
                });
            }
            Step::DarkIssue(path, _, parent, group) => {
                let group = group.clone();
                let parent = parent.clone();
                let source = path.clone();
                self.run("Inspecting exposures", move |tx| {
                    review(source, true, parent, group, tx)
                });
            }
            Step::Review(path, scan, skip_dark) => {
                let skip_dark = *skip_dark;
                let Some(pictures) = glib::user_special_dir(glib::UserDirectory::Pictures) else {
                    self.status
                        .set_label("Set your Pictures folder before processing.");
                    return;
                };
                let source = path.clone();
                let mut selection = scan.clone();
                let choice = &scan["modes"][self.recipe.selected() as usize]["id"];
                if !choice.is_string() {
                    self.status.set_label("Choose a processing mode.");
                    return;
                }
                if scan["imageFormat"].is_string() {
                    selection["imageMode"] = choice.clone();
                } else {
                    selection["excluded"] = json!(*self.excluded.borrow());
                    selection["mode"] = choice.clone();
                    selection["look"] = json!(match self.look.selected() {
                        1 => "nebula",
                        2 => "cluster",
                        _ => "galaxy",
                    });
                }
                self.run("Processing", move |tx| {
                    let entry = library::Entry::new(
                        source,
                        &selection,
                        skip_dark,
                        &pictures,
                        &library::root(),
                    )?;
                    process(entry, false, tx)
                });
            }
            _ => (),
        }
    }

    fn groups(self: &Rc<Self>, source: PathBuf, groups: Vec<Value>) {
        let dialog = gtk::Window::builder()
            .transient_for(&self.shell)
            .modal(true)
            .title("Choose an exposure group")
            .default_width(470)
            .default_height(400)
            .build();
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 8);
        for group in groups {
            let info = &group["info"];
            let text = |key: &str| info[key].as_str().unwrap_or("Unknown");
            let label = gtk::Label::new(Some(&format!(
                "{} · {} · {} s · {} frames\n{} · {} × {} · {} · Gain {}",
                text("target"),
                text("filter"),
                info["seconds"],
                group["count"],
                text("camera"),
                info["width"],
                info["height"],
                text("bayer"),
                info["gain"]
            )));
            label.set_wrap(true);
            label.set_xalign(0.);
            let button = gtk::Button::new();
            button.set_child(Some(&label));
            let win = dialog.downgrade();
            let ui = self.clone();
            let source = source.clone();
            let id = group["id"].as_str().unwrap().to_owned();
            button.connect_clicked(move |_| {
                if let Some(dialog) = win.upgrade() {
                    dialog.close();
                }
                let (path, group) = (source.clone(), id.clone());
                ui.run("Inspecting exposures", move |tx| {
                    review(path, false, None, Some(group), tx)
                });
            });
            rows.append(&button);
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&rows)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        dialog.set_child(Some(&scroll));
        dialog.present();
    }

    fn library(self: &Rc<Self>, entries: Vec<LibraryRow>) {
        let dialog = gtk::Window::builder()
            .transient_for(&self.shell)
            .modal(true)
            .title("Project library")
            .default_width(520)
            .default_height(420)
            .build();
        let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
        list.set_margin_top(18);
        list.set_margin_bottom(18);
        list.set_margin_start(18);
        list.set_margin_end(18);
        if entries.is_empty() {
            list.append(&adw::StatusPage::builder().title("No projects yet").description("Start a photograph to save it here. Use Open project for older photographs.").icon_name("folder-pictures-symbolic").build());
        }
        for LibraryRow {
            modified,
            project: entry,
            status,
            action,
        } in entries
        {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
            text.set_hexpand(true);
            let title = gtk::Label::builder()
                .label(&entry.label)
                .xalign(0.)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(32)
                .build();
            title.add_css_class("heading");
            text.append(&title);
            let name = modified
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok())
                .and_then(|dt| dt.format("%x  %H:%M:%S").ok())
                .map(|v| v.to_string())
                .unwrap_or_else(|| entry.work.display().to_string());
            let subtitle = gtk::Label::builder().label(&name).xalign(0.).build();
            subtitle.add_css_class("dim-label");
            text.append(&subtitle);
            row.set_tooltip_text(Some(&entry.work.display().to_string()));
            row.append(&text);
            let state = gtk::Label::new(Some(status));
            row.append(&state);
            let caption = gtk::Label::new(Some(action));
            let button = gtk::Button::builder().child(&caption).build();
            // GTK's stock button label takes precedence over the accessible
            // name. Include the project and date in the labelling relation.
            button.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
                caption.upcast_ref(),
                title.upcast_ref(),
                state.upcast_ref(),
                subtitle.upcast_ref(),
            ])]);
            button.set_valign(gtk::Align::Center);
            let ui = self.clone();
            let win = dialog.downgrade();
            let project = entry;
            button.connect_clicked(move |_| {
                if let Some(dialog) = win.upgrade() {
                    dialog.close();
                }
                let item = project.clone();
                if project.complete {
                    ui.run("Checking photograph", move |tx| {
                        photo(item.finished_work()?, tx)
                    });
                } else {
                    ui.run("Resuming photograph", move |tx| process(item, true, tx));
                }
            });
            row.append(&button);
            list.append(&row);
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        dialog.set_child(Some(&scroll));
        dialog.present();
    }

    fn show_folder(self: &Rc<Self>) {
        let Step::Photo(dir, ..) = &*self.mode.borrow() else {
            return;
        };
        let status = self.status.clone();
        gtk::FileLauncher::new(Some(&gio::File::for_path(dir.join("final.jpg"))))
            .open_containing_folder(
                Some(&self.shell),
                None::<&gio::Cancellable>,
                move |result| {
                    if let Err(e) = result {
                        status.set_label(&format!("Could not open the project folder. {e}"));
                    }
                },
            );
    }

    fn save(self: &Rc<Self>, extension: &str) {
        let Step::Photo(dir, ..) = &*self.mode.borrow() else {
            return;
        };
        let from = dir.join(format!("final.{extension}"));
        let ui = self.clone();
        let picker = gtk::FileDialog::builder()
            .title("Export photograph")
            .initial_name(format!("Darkroom.{extension}"))
            .build();
        picker.save(
            Some(&self.shell),
            None::<&gio::Cancellable>,
            move |result| {
                let Ok(file) = result else { return };
                let Some(path) = file.path() else {
                    ui.status.set_label("Choose a local file.");
                    return;
                };
                ui.run("Exporting", move |tx| export(&from, path, tx));
            },
        );
    }
}

fn build(app: &adw::Application, initial: Option<PathBuf>) {
    let shell = adw::ApplicationWindow::builder()
        .application(app)
        .title("Darkroom · Beta 2")
        .default_width(1040)
        .default_height(720)
        .build();
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::PreferDark);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bar = adw::HeaderBar::new();
    content.append(&bar);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content.append(&body);
    let canvas = gtk::Box::new(gtk::Orientation::Vertical, 0);
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);
    let empty = adw::StatusPage::builder()
        .icon_name("image-x-generic-symbolic")
        .title("Open a Seestar folder")
        .description("Choose one target and exposure length. Your originals stay untouched.")
        .vexpand(true)
        .build();
    if let Ok(icon) =
        gtk::gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!("../darkroom.png")))
    {
        empty.set_paintable(Some(&icon));
    }
    canvas.append(&empty);
    let picture = gtk::Picture::builder().vexpand(true).visible(false).build();
    canvas.append(&picture);
    body.append(&canvas);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    let side = gtk::Box::new(gtk::Orientation::Vertical, 16);
    side.set_margin_start(20);
    side.set_margin_end(20);
    side.set_margin_top(24);
    side.set_margin_bottom(20);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(320)
        .child(&side)
        .build();
    body.append(&scroll);
    let label = || {
        gtk::Label::builder()
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(30)
            .xalign(0.)
            .build()
    };
    let title = label();
    title.add_css_class("title-2");
    let details = label();
    let status = label();
    let busy = gtk::Spinner::new();
    let progress = gtk::ProgressBar::new();
    progress.set_visible(false);
    let folder = gtk::Button::with_label("Show project folder");
    folder.set_visible(false);
    let actions = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let primary = gtk::Button::with_label("Check setup");
    primary.add_css_class("suggested-action");
    let jpeg = gtk::Button::with_label("Export JPEG");
    jpeg.update_property(&[gtk::accessible::Property::Description(
        "Finished photograph. Your project is saved.",
    )]);
    jpeg.add_css_class("suggested-action");
    let tiff = gtk::Button::with_label("Export 16-bit TIFF");
    jpeg.set_visible(false);
    tiff.set_visible(false);
    let new = gtk::Button::with_label("New photograph");
    new.set_visible(false);
    let library = gtk::Button::with_label("Project library");
    let open = gtk::Button::with_label("Open project");
    let single = gtk::Button::with_label("Open a single image");
    let recipe = gtk::DropDown::from_strings(&[]);
    recipe.update_property(&[gtk::accessible::Property::Label("Processing")]);
    let look = gtk::DropDown::from_strings(&["Galaxy", "Nebula", "Cluster"]);
    look.update_property(&[gtk::accessible::Property::Label("Look")]);
    for item in [&recipe, &look] {
        item.set_visible(false);
        actions.append(item);
    }
    let edit = gtk::Button::with_label("Edit and compare");
    let prior = gtk::Button::with_label("Open previous project");
    let frames = gtk::Button::with_label("Review frames…");
    prior.set_visible(false);
    frames.set_visible(false);
    let add = gtk::Button::with_label("Add another night");
    edit.set_visible(false);
    add.set_visible(false);
    for b in [
        &frames, &primary, &jpeg, &tiff, &edit, &add, &prior, &folder, &new, &single, &library,
        &open,
    ] {
        actions.append(b);
    }
    side.append(&title);
    side.append(&details);
    side.append(&actions);
    let cancel = gtk::Button::with_label("Cancel");
    cancel.set_visible(false);
    side.append(&cancel);
    side.append(&progress);
    side.append(&busy);
    side.append(&status);
    shell.set_content(Some(&content));
    let ui = Rc::new(Window {
        shell,
        actions,
        mode: RefCell::new(Step::Check),
        title,
        details,
        status,
        busy,
        progress,
        folder,
        child: RefCell::new(None),
        cancel,
        picture,
        empty,
        primary,
        jpeg,
        tiff,
        new: new.clone(),
        edit,
        add,
        prior,
        frames,
        excluded: RefCell::default(),
        recipe,
        look,
    });
    for (button, action) in [
        (&ui.primary, Window::primary as fn(&Rc<Window>)),
        (&new, |ui| ui.run("Checking setup", setup)),
        (&library, |ui| {
            ui.run("Loading projects", |_| {
                let entries = library::list(&library::root())?;
                // Check checkpoint availability on the worker, never on the GTK thread.
                Ok(Step::Library(
                    entries
                        .into_iter()
                        .map(|(modified, project)| {
                            let (status, action) = project.library_action();
                            LibraryRow {
                                modified,
                                project,
                                status,
                                action,
                            }
                        })
                        .collect(),
                ))
            })
        }),
        (&open, |ui| ui.choose(true)),
        (&single, |ui| {
            let dialog = gtk::FileDialog::builder()
                .title("Choose a colour FITS, TIFF, JPEG or PNG")
                .build();
            let parent = ui.shell.clone();
            let ui = ui.clone();
            dialog.open(Some(&parent), None::<&gio::Cancellable>, move |result| {
                if let Ok(file) = result {
                    if let Some(path) = file.path() {
                        ui.run("Inspecting photograph", move |tx| {
                            review(path, false, None, None, tx)
                        });
                    } else {
                        ui.status.set_label("Choose a local image.");
                    }
                }
            });
        }),
        (&ui.edit, |ui| {
            if let Step::Photo(work, ..) = &*ui.mode.borrow() {
                editor::open(ui, work.clone());
            }
        }),
        (&ui.frames, |ui| {
            let request = match &*ui.mode.borrow() {
                Step::Review(path, scan, skip) => {
                    json!({"subs":path,"parent":scan["parent"],"group":scan["group"],"digest":scan["digest"],"excluded":*ui.excluded.borrow(),"skip_dark":skip,"scan_detail":"review"})
                }
                _ => return,
            };
            ui.run("Preparing frame previews", move |tx| {
                let data = helper(&["--session"], Some(request), tx)?;
                Ok(Step::Frames(
                    data["cards"]
                        .as_array()
                        .ok_or("Missing exposure review")?
                        .clone(),
                ))
            });
        }),
        (&ui.prior, |ui| {
            if let Step::Photo(_, _, _, Some(previous)) = &*ui.mode.borrow() {
                let path = previous.clone();
                ui.run("Checking previous project", move |tx| photo(path, tx));
            }
        }),
        (&ui.add, |ui| {
            if let Step::Photo(work, ..) = &*ui.mode.borrow() {
                ui.pick(false, Some(work.clone()));
            }
        }),
        (&ui.folder, |ui| ui.show_folder()),
        (&ui.jpeg, |ui| ui.save("jpg")),
        (&ui.tiff, |ui| ui.save("tif")),
    ] {
        let weak = Rc::downgrade(&ui);
        button.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                action(&window)
            }
        });
    }
    let weak = Rc::downgrade(&ui);
    ui.cancel.connect_clicked(move |_| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if let Some(job) = ui.child.borrow().as_ref() {
            if let Ok(mut child) = job.try_lock() {
                if let Err(error) = child.kill() {
                    ui.status.set_label(&error.to_string());
                } else {
                    ui.cancel.set_sensitive(false);
                }
            }
        };
    });
    ui.shell.connect_close_request({
        let ui = ui.clone();
        move |_| {
            if ui.busy.is_spinning() {
                ui.status
                    .set_label("Wait for this task to finish before closing.");
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    ui.shell.present();
    if let Some(dir) = initial {
        ui.run("Checking photograph", move |tx| photo(dir, tx));
    } else {
        ui.run("Checking setup", setup);
    }
}

fn main() -> glib::ExitCode {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let app = adw::Application::builder()
        .application_id("io.github.tks98.DarkroomPreview")
        .build();
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            build(app, initial.clone());
        }
    });
    app.run_with_args(&["darkroom-linux"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_setup_gives_a_retry_without_masking_integrity_errors() {
        let message = setup_error(
            "download failed for https://example.org: Dns Failed: failed to lookup address".into(),
        );
        assert!(message.contains("Download files again"));
        assert!(!message.contains("https://"));
        for failure in [
            "SHA-256 mismatch",
            "No space left on device",
            "TLS certificate invalid",
        ] {
            assert_eq!(setup_error(failure.into()), failure);
        }
    }

    #[test]
    fn review_samples_never_repeat_or_exceed_the_scan() {
        for n in 0..=4 {
            assert_eq!(sample_indices(n).len(), n.min(3));
        }
        assert_eq!(sample_indices(2), vec![0, 1]);
        assert_eq!(sample_indices(1467), vec![0, 733, 1466]);
    }

    #[test]
    fn progress_is_per_stage() {
        assert_eq!(
            stage_label("stack") + &progress_label(128, 3823),
            "Aligning and stacking · 3%"
        );
        assert_eq!(progress_label(1, 0), "");
        assert_eq!(stage_label("58"), "Downloading · 58%");
    }

    #[test]
    fn group_and_prior_project_survive_a_calibration_retry() {
        let source = PathBuf::from("Light");
        let groups = json!({"groups":[{"id":"one"},{"id":"two"}]});
        assert!(
            matches!(review_scan(source.clone(),groups,false),Ok(Step::Groups(_,g)) if g.len()==2)
        );
        let choice = json!({"group":"two","digest":"claimed","parent":"earlier","look":"galaxy","issue":"unreadable"});
        assert!(
            matches!(review_scan(source,choice,false),Ok(Step::DarkIssue(_,_,Some(p),Some(g))) if p==Path::new("earlier") && g=="two")
        );
    }

    #[test]
    fn dark_issue_requires_a_fresh_review_after_opt_out() {
        let source = PathBuf::from("Light");
        let issue = json!({"look":"galaxy","digest":"initial","issue":"Empty library","dark":null});
        assert!(matches!(
            review_scan(source.clone(), issue.clone(), false),
            Ok(Step::DarkIssue(..))
        ));
        assert!(review_scan(source.clone(), issue, true).is_err());
        assert!(review_scan(source.clone(), json!({"groups":[]}), false).is_err());
        let clean = json!({"look":"galaxy","digest":"rescanned","dark":null});
        assert!(
            matches!(review_scan(source, clean, true), Ok(Step::Review(_, scan, true)) if scan["digest"] == "rescanned")
        );
    }

    #[test]
    fn only_explicit_validation_success_allows_finals() {
        for response in [
            Value::Null,
            json!({}),
            json!({"valid":false}),
            json!({"valid":"true"}),
        ] {
            assert!(check_validation(&response).is_err());
        }
        assert!(check_validation(&json!({"valid":true})).is_ok());
    }

    #[test]
    fn export_never_replaces_files() {
        let root = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        std::fs::create_dir(&root).unwrap();
        let jpg = root.join("final.jpg");
        let tif = root.join("final.tif");
        std::fs::write(&jpg, b"picture").unwrap();
        std::fs::write(&tif, b"tiff").unwrap();
        let file = root.join("Orion nebula – 1.jpg");
        assert!(copy_export(std::fs::File::open(&jpg).unwrap(), file.clone()).is_ok());
        assert!(copy_export(std::fs::File::open(&tif).unwrap(), file.clone()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"picture");
        assert!(verified_input(&jpg, || {
            std::fs::rename(&tif, &jpg).unwrap();
            Ok(())
        })
        .is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
