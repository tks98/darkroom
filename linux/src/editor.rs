//! Native presentation of the workspace editor contract. Keep one render in
//! flight and replace queued changes with the most recent draft.
use super::*;
mod canvas;
use std::cell::Cell;
use std::time::{Duration, Instant};

// Only disposable preview/guide helpers can be stopped this way. Never
// interrupt a version write or export. Cancellation may race child startup.
#[derive(Default)]
pub(super) struct RenderJob(Mutex<RenderState>);

#[derive(Default)]
enum RenderState {
    #[default]
    Starting,
    Running(Job),
    Cancelled,
}

impl RenderJob {
    pub(super) fn attach(&self, job: Job) {
        let mut state = self.0.lock().unwrap();
        if matches!(*state, RenderState::Cancelled) {
            let _ = job.lock().unwrap().kill();
        } else {
            *state = RenderState::Running(job);
        }
    }

    fn cancel(&self) {
        let state = std::mem::replace(&mut *self.0.lock().unwrap(), RenderState::Cancelled);
        if let RenderState::Running(job) = state {
            // The worker owns the lock only during the final wait after EOF.
            if let Ok(mut child) = job.try_lock() {
                let _ = child.kill();
            }
        }
    }
}

async fn request(data: Value) -> Result<Value> {
    gio::spawn_blocking(move || helper(&["--editor"], Some(data), &mpsc::channel().0))
        .await
        .map_err(|_| "Editor worker stopped.".to_owned())?
}

struct Editor {
    window: gtk::Window,
    picture: gtk::Picture,
    canvas: canvas::Canvas,
    status: gtk::Label,
    tools: gtk::Box,
    before: gtk::ToggleButton,
    saved: gtk::DropDown,
    view: gtk::DropDown,
    gallery: gtk::Box,
    writing: Cell<bool>,
    history: RefCell<Value>,
    undo: gtk::Button,
    redo: gtk::Button,
    close: gtk::Button,
    valid: Cell<bool>,
    name: gtk::Entry,
    versions: RefCell<Value>,
    controls: Vec<(String, gtk::Scale, f64)>,
    work: PathBuf,
    revision: String,
    generation: Cell<u64>,
    pending: Cell<bool>,
    deadline: Cell<Instant>,
    active: RefCell<Option<Arc<RenderJob>>>,
    failed: Cell<bool>,
    can_undo: Cell<bool>,
    can_redo: Cell<bool>,
    commands: [gtk::Button; 3],
    save: gtk::Button,
    exports: gtk::Box,
    changing: Cell<bool>,
    closed: Cell<bool>,
}

fn writable_preview(ready: bool, original: bool, mask: u32, canvas: u32) -> bool {
    ready && !original && mask == 0 && canvas == 0
}

impl Editor {
    fn can_interact(&self) -> bool {
        self.valid.get() && !self.pending.get() && !self.writing.get() && !self.closed.get()
    }

    fn can_write(&self) -> bool {
        writable_preview(
            self.can_interact(),
            self.before.is_active(),
            self.view.selected(),
            self.canvas.mode.selected(),
        )
    }

    fn update_commands(&self) {
        let ready = !self.pending.get() && !self.writing.get();
        self.close.set_sensitive(!self.writing.get());
        self.undo
            .set_sensitive(ready && (self.can_undo.get() || self.failed.get()));
        self.redo
            .set_sensitive(ready && self.can_redo.get() && !self.failed.get());
        self.saved.set_sensitive(
            ready
                && self
                    .versions
                    .borrow()
                    .as_array()
                    .is_some_and(|vs| !vs.is_empty()),
        );
        for button in &self.commands {
            button.set_sensitive(ready);
        }
        let writable = self.can_write();
        self.save.set_sensitive(writable);
        self.exports.set_sensitive(writable);
    }

    fn cancel_active(&self) {
        if let Some(job) = self.active.borrow_mut().take() {
            job.cancel();
        }
    }

    async fn read_preview(&self, data: Value) -> Result<Value> {
        if self.closed.get() {
            return Err("Editor closed.".into());
        }
        let job = Arc::new(RenderJob::default());
        self.active.replace(Some(job.clone()));
        let result = gio::spawn_blocking(move || {
            run_helper(
                &["--editor"],
                Some(data),
                &mpsc::channel().0,
                None,
                Some(&job),
            )
        })
        .await;
        self.active.take();
        result.map_err(|_| "Editor worker stopped.".to_owned())?
    }

    fn data(&self, op: &str) -> Value {
        let original = op == "preview" && self.before.is_active();
        let edits: serde_json::Map<_, _> = self
            .controls
            .iter()
            .map(|(key, slider, _)| (key.clone(), json!(slider.value())))
            .collect();
        let mask = if op == "preview" {
            self.view.selected()
        } else {
            0
        };
        json!({"op":op,"work":self.work,"revision":self.revision,"edits":edits,"before":original,"mask":mask})
    }

    fn unsaved(&self) -> bool {
        let matches = |edits: &Value| {
            self.controls
                .iter()
                .all(|(k, slider, initial)| slider.value() == edits[k].as_f64().unwrap_or(*initial))
        };
        !matches(&Value::Null)
            && !self
                .versions
                .borrow()
                .as_array()
                .into_iter()
                .flatten()
                .any(|v| matches(&v["edits"]))
    }

    fn set_versions(&self, data: &Value) {
        self.changing.set(true);
        self.versions.replace(data["versions"].clone());
        let names = gtk::StringList::new(&["Select a version…"]);
        for item in data["versions"].as_array().into_iter().flatten() {
            names.append(item["name"].as_str().unwrap_or("Version"));
        }
        let refs = gtk::StringList::new(&["Original"]);
        for v in data["versions"].as_array().into_iter().flatten() {
            refs.append(v["name"].as_str().unwrap_or_default());
        }
        self.canvas.reference.set_model(Some(&refs));
        self.canvas.reference.set_selected(0);
        self.saved.set_model(Some(&names));
        self.saved.set_selected(0);
        self.update_commands();
        self.changing.set(false);
    }

    fn choices(self: &Rc<Self>, guide: bool, presets: Rc<serde_json::Map<String, Value>>) {
        if self.pending.get() {
            return;
        }
        self.pending.set(true);
        self.update_commands();
        self.tools.set_sensitive(false);
        self.status.set_label(if guide {
            "Checking the photograph…"
        } else {
            "Preparing look previews…"
        });
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let result = ui
                .read_preview(ui.data(if guide { "guide" } else { "looks" }))
                .await;
            if ui.closed.get() {
                return;
            }
            ui.pending.set(false);
            ui.update_commands();
            ui.tools.set_sensitive(true);
            let response = match result {
                Ok(v) => v,
                Err(e) => {
                    ui.status.set_label(&e);
                    return;
                }
            };
            while let Some(child) = ui.gallery.first_child() {
                ui.gallery.remove(&child);
            }
            if guide {
                let suggestions = response["suggestions"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                ui.status.set_label(if suggestions.is_empty() {
                    "No further selective adjustments suggested."
                } else {
                    "Select a suggestion to preview it."
                });
                for item in suggestions {
                    let button =
                        gtk::Button::with_label(item["label"].as_str().unwrap_or_default());
                    let weak = Rc::downgrade(&ui);
                    let edits = item["edits"].clone();
                    button.connect_clicked(move |_| {
                        if let Some(ui) = weak.upgrade() {
                            ui.apply(&edits, false);
                        }
                    });
                    ui.gallery.append(&button);
                }
                ui.gallery.set_visible(true);
                return;
            }
            for (key, edits) in presets.iter() {
                let Some(jpeg) = response["thumbnails"][key].as_str() else {
                    continue;
                };
                let Ok(texture) = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(
                    glib::base64_decode(jpeg),
                )) else {
                    continue;
                };
                let button = gtk::Button::new();
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                let picture = gtk::Picture::for_paintable(&texture);
                picture.set_size_request(92, 65);
                picture.set_can_shrink(true);
                row.append(&picture);
                row.append(&gtk::Label::new(Some(key)));
                button.set_child(Some(&row));
                let weak = Rc::downgrade(&ui);
                let edits = edits.clone();
                button.connect_clicked(move |_| {
                    if let Some(ui) = weak.upgrade() {
                        ui.apply(&edits, false);
                    }
                });
                ui.gallery.append(&button);
            }
            ui.gallery.set_visible(true);
            ui.status.set_label("Choose a look to preview it.");
        });
    }

    fn apply(self: &Rc<Self>, edits: &Value, reset: bool) {
        self.populate(edits, reset);
        self.preview();
    }

    fn populate(&self, edits: &Value, reset: bool) {
        self.changing.set(true);
        for (key, slider, initial) in &self.controls {
            if let Some(x) = edits[key].as_f64().or(reset.then_some(*initial)) {
                slider.set_value(x);
            }
        }
        self.canvas.mode.set_selected(0);
        self.view.set_selected(0);
        self.before.set_active(false);
        self.changing.set(false);
    }

    fn preview(self: &Rc<Self>) {
        self.render(0, false);
    }
    fn render(self: &Rc<Self>, step: i8, slider: bool) {
        if self.changing.get() || self.closed.get() || !self.tools.is_sensitive() {
            return;
        }
        if step != 0 && self.pending.get() {
            return;
        }
        if step != 0 {
            self.populate(&Value::Null, false);
        }

        self.gallery.set_visible(false);
        self.valid.set(false);
        self.canvas.catalogue.set_visible(false);
        if step != 0 {
            self.tools.set_sensitive(false);
        }
        self.generation.set(self.generation.get() + 1);
        let delay = if slider {
            Duration::from_millis(90)
        } else {
            Duration::ZERO
        };
        self.deadline.set(Instant::now() + delay);
        self.cancel_active();
        if self.pending.replace(true) {
            return;
        }
        self.update_commands();
        self.status.set_label("Updating preview…");
        let ui = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let ticket = ui.generation.get();
                let remaining = ui.deadline.get().saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    glib::timeout_future(remaining).await;
                }
                if ui.closed.get() {
                    return;
                }
                if ticket != ui.generation.get() {
                    continue;
                }
                let mut data = ui.data("preview");
                data["history"] = ui.history.borrow().clone();
                data["step"] = json!(step);
                data["restore"] = json!(step == -1 && ui.failed.get());
                ui.canvas_request(&mut data);
                let result = ui.read_preview(data).await;
                if step != 0 {
                    ui.tools.set_sensitive(true);
                }
                if ui.closed.get() {
                    return;
                }
                if ticket != ui.generation.get() {
                    continue;
                }
                ui.pending.set(false);
                match result.and_then(|response| {
                    let jpeg = response["jpeg"].as_str().ok_or("Missing preview")?;
                    let bytes = glib::Bytes::from_owned(glib::base64_decode(jpeg));
                    let texture =
                        gtk::gdk::Texture::from_bytes(&bytes).map_err(|e| e.to_string())?;
                    if step != 0 {
                        ui.populate(&response["edits"], true);
                    }
                    ui.canvas.update(&response)?;
                    ui.history.replace(response["history"].clone());
                    ui.can_undo.set(response["canUndo"] == true);
                    ui.can_redo.set(response["canRedo"] == true);
                    ui.failed.set(false);
                    ui.valid.set(true);
                    Ok((
                        texture,
                        format!(
                            "{} · {} × {} px",
                            if ui.canvas.mode.selected() == 3 {
                                "Sky · D3-Celestial · Choose Edit to save"
                            } else if ui.canvas.mode.selected() == 2 {
                                "Choose Edit to finish crop"
                            } else if ui.canvas.mode.selected() == 1 {
                                "Compare · Choose Edit to save"
                            } else if ui.before.is_active() {
                                "Original · Show edits to save"
                            } else if ui.view.selected() != 0 {
                                "Mask preview · Show edits to save"
                            } else {
                                "Edited"
                            },
                            response["width"],
                            response["height"]
                        ),
                    ))
                }) {
                    Ok((texture, text)) => {
                        ui.picture.set_paintable(Some(&texture));
                        ui.status.set_label(&text);
                    }
                    Err(error) => {
                        ui.canvas
                            .catalogue
                            .set_visible(error.contains("catalogue required"));
                        ui.failed.set(true);
                        ui.status
                            .set_label(&format!("{error} Use Undo to retry the last accepted edit."));
                    }
                }
                ui.update_commands();
                break;
            }
        });
    }

    fn write(self: &Rc<Self>, export: Option<(PathBuf, &'static str)>) {
        if self.closed.get() || self.writing.get() {
            return;
        }
        if self.pending.get() {
            self.status.set_label("Wait for the preview before saving.");
            return;
        }
        if !self.valid.get() {
            self.status
                .set_label("Resolve the preview error before saving.");
            return;
        }
        if !self.can_write() {
            self.status
                .set_label("Return to the edited photograph before saving.");
            return;
        }
        let mut q = self.data(if export.is_some() { "export" } else { "save" });
        if let Some((path, format)) = &export {
            let Some(destination) = path.to_str() else {
                self.status
                    .set_label("Choose a filename with a UTF-8 path.");
                return;
            };
            q["format"] = json!(format);
            q["destination"] = json!(destination);
        }
        self.writing.set(true);
        self.status.set_selectable(false);
        self.update_commands();
        q["name"] = json!(self.name.text().as_str());
        self.tools.set_sensitive(false);
        self.status.set_label("Saving edits…");
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let result = request(q).await;
            ui.writing.set(false);
            ui.update_commands();
            if ui.closed.get() {
                return;
            }
            ui.tools.set_sensitive(true);
            match result {
                Err(error) => ui.status.set_label(&error),
                Ok(response) => {
                    if export.is_some() {
                        if let Some(file) = response["saved"].as_str() {
                            ui.status.set_label(&format!("Saved {file}"));
                        } else {
                            ui.status
                                .set_label("The processing engine did not confirm the export.");
                        }
                    } else {
                        ui.set_versions(&response);
                        ui.name.set_text("");
                        ui.status.set_label("Version saved.");
                    }
                }
            }
            // Saving disables the focused action. Read the final result once,
            // without moving focus for ordinary slider preview updates.
            ui.status.set_selectable(true);
            ui.status.grab_focus();
        });
    }
}

pub fn open(parent: &Rc<Window>, work: PathBuf) {
    let ui = parent.clone();
    ui.actions.set_sensitive(false);
    ui.status.set_label("Opening editor…");
    glib::spawn_future_local(async move {
        let state = request(json!({"op":"open","work":work})).await;
        ui.actions.set_sensitive(true);
        if !ui.shell.is_visible() {
            return;
        }
        ui.status.set_label("");
        if let Err(e) = state.and_then(|s| build(&ui, work, s)) {
            ui.job_error(&e);
        }
    });
}

fn build(parent: &Window, work: PathBuf, state: Value) -> Result<()> {
    if state["schema"] != 1 {
        return Err("Update the app and workspace helper together.".into());
    }
    let window = gtk::Window::builder()
        .title("Edit and compare")
        .transient_for(&parent.shell)
        .modal(true)
        .default_width(1000)
        .default_height(670)
        .build();
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let picture = gtk::Picture::new();
    picture.update_property(&[gtk::accessible::Property::Label("Photograph preview")]);
    picture.set_paintable(parent.picture.paintable().as_ref());
    picture.set_hexpand(true);
    picture.set_can_shrink(true);
    // Ignore the natural texture size when allocating the inspector. Changing
    // aspect ratio must not move the controls under the pointer.
    let canvas = gtk::Overlay::builder().hexpand(true).vexpand(true).build();
    canvas.add_overlay(&picture);
    body.append(&canvas);
    let tools = gtk::Box::new(gtk::Orientation::Vertical, 10);
    tools.set_margin_start(14);
    tools.set_margin_top(14);
    tools.set_margin_end(14);
    tools.set_margin_bottom(14);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&tools)
        .width_request(320)
        .hexpand(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    body.append(&scroll);
    window.set_child(Some(&body));
    let status = gtk::Label::new(Some(
        "Save a version to keep changes. The original stays unchanged.",
    ));
    status.set_wrap(true);
    status.set_xalign(0.);
    status.set_max_width_chars(32);
    status.set_lines(2);
    status.set_height_request(42);
    status.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    tools.append(&status);
    let navigation = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    let undo = gtk::Button::with_label("Undo");
    let redo = gtk::Button::with_label("Redo");
    let close = gtk::Button::with_label("Close");
    for button in [&undo, &redo, &close] {
        button.set_hexpand(true);
        navigation.append(button);
    }
    tools.append(&navigation);
    undo.set_sensitive(false);
    redo.set_sensitive(false);
    let weak_window = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = weak_window.upgrade() {
            window.close();
        }
    });
    // Keep Close accessible during a long gallery or history request.
    let settings = gtk::Box::new(gtk::Orientation::Vertical, 10);
    tools.append(&settings);
    let tools = settings;
    let before = gtk::ToggleButton::with_label("Show original");
    tools.append(&before);
    let canvas = canvas::Canvas::new(&canvas, &tools);
    let views: Vec<_> = state["views"]
        .as_array()
        .ok_or("Missing views")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let view = gtk::DropDown::from_strings(&views);
    view.update_property(&[gtk::accessible::Property::Label("Photograph or mask")]);
    tools.append(&view);
    let presets = Rc::new(state["presets"].as_object().ok_or("Missing looks")?.clone());
    let looks = gtk::Button::with_label("Choose a look…");
    looks.set_visible(!presets.is_empty());
    tools.append(&looks);
    let guide = gtk::Button::with_label("Suggest selective edits");
    tools.append(&guide);
    let gallery = gtk::Box::new(gtk::Orientation::Vertical, 4);
    tools.append(&gallery);
    let saved = gtk::DropDown::from_strings(&[]);
    saved.update_property(&[gtk::accessible::Property::Label("Saved versions")]);
    tools.append(&saved);
    let name = gtk::Entry::builder()
        .placeholder_text("Name this version")
        .max_length(80)
        .build();
    name.update_property(&[gtk::accessible::Property::Label("Version name")]);
    tools.append(&name);
    let save = gtk::Button::with_label("Save version");
    tools.append(&save);
    let exports = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tools.append(&exports);
    let reset = gtk::Button::with_label("Reset edits");
    tools.append(&reset);
    let mut controls = Vec::new();
    let mut groups = std::collections::HashMap::new();
    for c in state["controls"].as_array().ok_or("Missing controls")? {
        let section = c["section"].as_str().ok_or("Missing control group")?;
        let group = groups.entry(section).or_insert_with(|| {
            let group = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let expander = gtk::Expander::new(Some(section));
            expander.set_child(Some(&group));
            tools.append(&expander);
            group
        });
        let label = gtk::Label::new(c["label"].as_str());
        label.set_xalign(0.);
        group.append(&label);
        let step = c["step"].as_f64().ok_or("Missing step")?;
        let slider = gtk::Scale::with_range(
            gtk::Orientation::Horizontal,
            c["min"].as_f64().ok_or("Missing minimum")?,
            c["max"].as_f64().ok_or("Missing maximum")?,
            step,
        );
        slider.set_digits(if step == 1. { 0 } else { 2 });
        slider.set_round_digits(if step == 1. { 0 } else { -1 });
        slider.set_draw_value(true);
        slider.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        let initial = c["initial"].as_f64().ok_or("Missing initial setting")?;
        slider.set_value(initial);
        group.append(&slider);
        controls.push((
            c["key"].as_str().ok_or("Missing key")?.to_string(),
            slider,
            initial,
        ));
    }
    let ui = Rc::new(Editor {
        window: window.clone(),
        picture,
        canvas,
        status,
        tools,
        before,
        name,
        saved,
        view,
        gallery,
        writing: Cell::new(false),
        undo,
        redo,
        close,
        valid: Cell::new(true),
        history: RefCell::new(json!({"entries":[],"cursor":0})),
        versions: RefCell::new(Value::Null),
        work,
        controls,
        revision: state["revision"].as_str().ok_or("Missing revision")?.into(),
        generation: Cell::new(0),
        pending: Cell::new(false),
        deadline: Cell::new(Instant::now()),
        active: RefCell::new(None),
        failed: Cell::new(false),
        can_undo: Cell::new(false),
        can_redo: Cell::new(false),
        commands: [looks.clone(), guide.clone(), reset.clone()],
        save: save.clone(),
        exports: exports.clone(),
        changing: Cell::new(false),
        closed: Cell::new(false),
    });
    ui.set_versions(&state);
    ui.setup_canvas();
    ui.preview();
    for (button, step) in [(&ui.undo, -1), (&ui.redo, 1)] {
        let weak = Rc::downgrade(&ui);
        button.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.render(step, false);
            }
        });
    }
    let weak = Rc::downgrade(&ui);
    let suggestions = presets.clone();
    guide.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.choices(true, suggestions.clone());
        }
    });
    let weak = Rc::downgrade(&ui);
    looks.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.choices(false, presets.clone());
        }
    });
    let weak = Rc::downgrade(&ui);
    ui.saved.connect_selected_notify(move |combo| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let i = combo.selected();
        if ui.changing.get() || i == 0 || i == gtk::INVALID_LIST_POSITION {
            return;
        }
        ui.apply(&ui.versions.borrow()[(i - 1) as usize]["edits"], true);
        combo.set_selected(0);
    });
    let weak = Rc::downgrade(&ui);
    ui.view.connect_selected_notify(move |_| {
        if let Some(ui) = weak.upgrade().filter(|ui| !ui.changing.get()) {
            ui.changing.set(true);
            ui.canvas.mode.set_selected(0);
            ui.changing.set(false);
            ui.before.set_active(false);
            ui.preview();
        }
    });
    let weak = Rc::downgrade(&ui);
    ui.before.connect_toggled(move |_| {
        if let Some(ui) = weak.upgrade().filter(|ui| !ui.changing.get()) {
            if ui.before.is_active() {
                ui.changing.set(true);
                ui.canvas.mode.set_selected(0);
                ui.view.set_selected(0);
                ui.changing.set(false);
            }
            ui.preview();
        }
    });
    let weak = Rc::downgrade(&ui);
    reset.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.apply(&Value::Null, true);
        }
    });
    for (_, slider, _) in &ui.controls {
        let weak = Rc::downgrade(&ui);
        slider.connect_value_changed(move |_| {
            if let Some(ui) = weak.upgrade().filter(|ui| !ui.changing.get()) {
                ui.changing.set(true);
                ui.before.set_active(false);
                ui.changing.set(false);
                ui.render(0, true);
            }
        });
    }
    let weak = Rc::downgrade(&ui);
    save.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.write(None);
        }
    });
    for (label, ext) in [("Export JPEG", "jpg"), ("16-bit TIFF", "tif")] {
        let button = gtk::Button::with_label(label);
        exports.append(&button);
        let weak = Rc::downgrade(&ui);
        button.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade().filter(|ui| ui.can_write()) else {
                return;
            };
            let ticket = ui.generation.get();
            let picker = gtk::FileDialog::builder()
                .title("Export edited photograph")
                .initial_name(format!("Darkroom-edit.{ext}"))
                .build();
            let owner = ui.window.clone();
            picker.save(Some(&owner), None::<&gio::Cancellable>, move |result| {
                if let Ok(file) = result {
                    if ticket != ui.generation.get() {
                        ui.status.set_label("The preview changed. Choose Export again.");
                        return;
                    }
                    if let Some(path) = file.path() {
                        ui.write(Some((path, ext)));
                    } else {
                        ui.status.set_label("Choose a local file.");
                    }
                }
            });
        });
    }
    let owner = RefCell::new(Some(ui));
    window.connect_close_request(move |_| {
        if owner.borrow().as_ref().is_some_and(|ui| ui.writing.get()) {
            return glib::Propagation::Stop;
        }
        if let Some(ui) = owner.borrow().as_ref().filter(|ui|!ui.closed.get() && ui.unsaved()) {
            let confirm=gtk::AlertDialog::builder().message("Discard unsaved edits?")
                .detail("Save a version to reopen these edits later. Your original and saved versions will stay unchanged.")
                .buttons(["Keep editing","Discard edits"]).cancel_button(0).default_button(0).modal(true).build();
            let weak=Rc::downgrade(ui);
            confirm.choose(Some(&ui.window),None::<&gio::Cancellable>,move |result|{
                if let (Ok(1), Some(ui)) = (result, weak.upgrade()) {
                    // Let GTK tear down the confirmation before closing its parent.
                    glib::idle_add_local_once(move || {
                        ui.closed.set(true);
                        ui.window.close();
                    });
                }
            });
            return glib::Propagation::Stop;
        }
        if let Some(ui) = owner.borrow_mut().take() {
            ui.closed.set(true);
            ui.cancel_active();
        }
        glib::Propagation::Proceed
    });
    window.present();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn export_and_save_only_offer_the_ready_edited_photograph() {
        assert!(writable_preview(true, false, 0, 0));
        assert!(!writable_preview(false, false, 0, 0));
        assert!(!writable_preview(true, true, 0, 0));
        assert!(!writable_preview(true, false, 1, 0));
        for tool in 1..=3 {
            assert!(!writable_preview(true, false, 0, tool));
        }
    }

    #[test]
    fn cancelling_before_or_after_attach_stops_the_preview_child() {
        for cancel_first in [false, true] {
            let request = RenderJob::default();
            let job = Arc::new(Mutex::new(Command::new("sleep").arg("5").spawn().unwrap()));
            if cancel_first {
                request.cancel();
            }
            request.attach(job.clone());
            if !cancel_first {
                request.cancel();
            }
            request.cancel();
            let status = job.lock().unwrap().wait().unwrap();
            assert_eq!(status.signal(), Some(9));
        }
    }
}
