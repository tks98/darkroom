//! GTK handles pointer gestures and paints the overlay. The helper returns
//! cropped, registered previews and normalized sky coordinates.
use super::*;
use gtk::gdk_pixbuf::{Pixbuf, PixbufLoader};
const EDGES: [&str; 4] = ["trimLeft", "trimTop", "trimRight", "trimBottom"];

pub(super) struct Canvas {
    layer: gtk::DrawingArea,
    pub mode: gtk::DropDown,
    pub reference: gtk::DropDown,
    bars: gtk::Picture,
    aspect: Cell<f64>,
    divider: gtk::Scale,
    corner: Cell<Option<usize>>,
    other: RefCell<Option<Pixbuf>>,
    labels: RefCell<Value>,
    pub catalogue: gtk::Button,
    download: Cell<bool>,
}

impl Canvas {
    pub fn new(stage: &gtk::Overlay, tools: &gtk::Box) -> Self {
        let layer = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        stage.add_overlay(&layer);
        let mode = gtk::DropDown::from_strings(&[
            "Edit",
            "Compare",
            "Crop · drag corners",
            "Identify sky",
        ]);
        mode.update_property(&[gtk::accessible::Property::Label("Canvas tool")]);
        tools.append(&mode);
        let reference = gtk::DropDown::from_strings(&["Original"]);
        reference.update_property(&[gtk::accessible::Property::Label("Compare against")]);
        reference.set_visible(false);
        tools.append(&reference);
        let divider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 100., 1.);
        divider.set_value(50.);
        divider.set_draw_value(true);
        divider.set_digits(0);
        divider.set_format_value_func(|_, value| format!("Divider {value:.0}%"));
        divider.update_property(&[gtk::accessible::Property::Label(
            "Comparison divider, percent from left",
        )]);
        divider.set_visible(false);
        let overlay = layer.downgrade();
        divider.connect_value_changed(move |_| {
            if let Some(layer) = overlay.upgrade() {
                layer.queue_draw();
            }
        });
        tools.append(&divider);
        let catalogue = gtk::Button::with_label("Download sky catalogue (9 MB)");
        catalogue.set_visible(false);
        tools.append(&catalogue);
        let bars = gtk::Picture::builder()
            .height_request(72)
            .can_shrink(true)
            .content_fit(gtk::ContentFit::Fill)
            .build();
        bars.set_tooltip_text(Some(
            "Click either half to set the black or white point. Fine-tune under Levels.",
        ));
        bars.update_property(&[gtk::accessible::Property::Label("RGB histogram")]);
        tools.append(&bars);
        Self {
            layer,
            mode,
            reference,
            bars,
            aspect: Cell::new(1.),
            divider,
            corner: Cell::new(None),
            other: RefCell::new(None),
            labels: RefCell::new(Value::Null),
            catalogue,
            download: Cell::new(false),
        }
    }
    pub fn update(&self, result: &Value) -> Result<()> {
        let bars = glib::Bytes::from_owned(glib::base64_decode(
            result["histogram"].as_str().ok_or("Missing histogram")?,
        ));
        self.bars.set_paintable(Some(
            &gtk::gdk::Texture::from_bytes(&bars).map_err(|e| e.to_string())?,
        ));
        self.aspect
            .set(result["width"].as_f64().unwrap_or(1.) / result["height"].as_f64().unwrap_or(1.));
        self.labels.replace(result["sky"]["labels"].clone());
        let other = if let Some(data) = result["comparison"].as_str() {
            let loader = PixbufLoader::new();
            loader
                .write(&glib::base64_decode(data))
                .and_then(|_| loader.close())
                .map_err(|e| e.to_string())?;
            loader.pixbuf()
        } else {
            None
        };
        self.other.replace(other);
        self.layer.queue_draw();
        Ok(())
    }
    fn rect(&self) -> [f64; 4] {
        let (w, h) = (self.layer.width() as f64, self.layer.height() as f64);
        let a = self.aspect.get();
        let width = w.min(h * a);
        let height = width / a;
        [(w - width) / 2., (h - height) / 2., width, height]
    }
}
impl Editor {
    fn control(&self, key: &str) -> &gtk::Scale {
        &self
            .controls
            .iter()
            .find(|(k, _, _)| k == key)
            .expect("Missing schema 1 control")
            .1
    }
    fn trim(&self) -> [f64; 4] {
        EDGES.map(|k| self.control(k).value() / 100.)
    }
    pub fn canvas_request(&self, data: &mut Value) {
        let mode = self.canvas.mode.selected();
        data["canvas"] = json!(match mode {
            1 => "compare",
            2 => "crop",
            3 => "sky",
            _ => "",
        });
        let i = self.canvas.reference.selected();
        if mode == 1 && i > 0 && i != gtk::INVALID_LIST_POSITION {
            data["reference"] = self.versions.borrow()[(i - 1) as usize]["edits"].clone();
        }
        data["download"] = json!(self.canvas.download.replace(false) && mode == 3);
    }
    pub fn setup_canvas(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.canvas.mode.connect_selected_notify(move |mode| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.canvas.reference.set_visible(mode.selected() == 1);
            ui.canvas.divider.set_visible(mode.selected() == 1);
            if ui.changing.get() {
                return;
            }
            ui.changing.set(true);
            ui.before.set_active(false);
            ui.view.set_selected(0);
            ui.changing.set(false);
            ui.preview();
        });
        let weak = Rc::downgrade(self);
        self.canvas.reference.connect_selected_notify(move |_| {
            if let Some(ui) = weak.upgrade() {
                if ui.canvas.mode.selected() == 1 {
                    ui.preview();
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.canvas.catalogue.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.canvas.download.set(true);
                ui.preview();
            }
        });
        let weak = Rc::downgrade(self);
        let click = gtk::GestureClick::new();
        click.connect_pressed(move |_, _, x, _| {
            if let Some(ui) = weak.upgrade().filter(|ui| ui.can_interact()) {
                let u = (x / ui.canvas.bars.width().max(1) as f64).clamp(0., 1.);
                ui.control(if u < 0.5 { "levelBlack" } else { "levelWhite" })
                    .set_value((u.min(1. - u) / 0.49).min(1.));
            }
        });
        self.canvas.bars.add_controller(click);
        let weak = Rc::downgrade(self);
        self.canvas.layer.set_draw_func(move |_, ctx, _, _| {
            let Some(ui) = weak.upgrade().filter(|ui| ui.valid.get()) else {
                return;
            };
            let c = &ui.canvas;
            let [x, y, w, h] = c.rect();
            if w < 4. || h < 4. {
                return;
            }
            ctx.set_source_rgb(1., 1., 1.);
            ctx.set_line_width(1.5);
            match c.mode.selected() {
                1 => {
                    if let Some(image) = c.other.borrow().as_ref() {
                        let dx = w * c.divider.value() / 100.;
                        let _ = ctx.save();
                        ctx.rectangle(x, y, dx, h);
                        ctx.clip();
                        ctx.translate(x, y);
                        ctx.scale(w / image.width() as f64, h / image.height() as f64);
                        ctx.set_source_pixbuf(image, 0., 0.);
                        let _ = ctx.paint();
                        let _ = ctx.restore();
                        ctx.rectangle(x + dx - 1., y, 2., h);
                        let _ = ctx.fill();
                    }
                }
                2 => {
                    let [l, t, r, b] = ui.trim();
                    let (left, top, right, bottom) = (
                        x + w * l + 1.,
                        y + h * t + 1.,
                        x + w * (1. - r) - 1.,
                        y + h * (1. - b) - 1.,
                    );
                    ctx.rectangle(left, top, right - left, bottom - top);
                    let _ = ctx.stroke();
                    for a in [left, right - 9.] {
                        for b in [top, bottom - 9.] {
                            ctx.rectangle(a, b, 9., 9.);
                            let _ = ctx.fill();
                        }
                    }
                }
                3 => {
                    for label in c.labels.borrow().as_array().into_iter().flatten() {
                        let px = x + w * label["x"].as_f64().unwrap_or_default();
                        let py = y + h * label["y"].as_f64().unwrap_or_default();
                        let text = label["name"].as_str().unwrap_or_default();
                        ctx.set_font_size(13.);
                        let tw = ctx.text_extents(text).map(|e| e.width()).unwrap_or(80.);
                        let a = (px + 5.).min(x + w - tw - 6.).max(x);
                        let b = (py - 6.).max(y + 16.);
                        ctx.arc(px, py, 3., 0., std::f64::consts::TAU);
                        let _ = ctx.stroke();
                        ctx.set_source_rgba(0., 0., 0., 0.7);
                        ctx.rectangle(a, b - 14., tw + 6., 18.);
                        let _ = ctx.fill();
                        ctx.set_source_rgb(1., 1., 1.);
                        ctx.move_to(a + 3., b);
                        let _ = ctx.show_text(text);
                    }
                }
                _ => (),
            }
        });
        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, a, b| {
            let Some(ui) = weak.upgrade().filter(|ui| ui.can_interact()) else {
                return;
            };
            let [x, y, w, h] = ui.canvas.rect();
            if !(x..=x + w).contains(&a) || !(y..=y + h).contains(&b) {
                return;
            }
            let [l, t, r, bot] = ui.trim();
            ui.canvas.corner.set(Some(
                usize::from(a > x + w * (l + 1. - r) / 2.)
                    + 2 * usize::from(b > y + h * (t + 1. - bot) / 2.),
            ));
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |g, dx, dy| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let (Some((a, b)), Some(corner)) = (g.start_point(), ui.canvas.corner.get()) else {
                return;
            };
            let [x, y, w, h] = ui.canvas.rect();
            let (u, v) = ((a + dx - x) / w, (b + dy - y) / h);
            if ui.canvas.mode.selected() == 1 {
                ui.canvas.divider.set_value(u.clamp(0., 1.) * 100.);
                return;
            }
            if ui.canvas.mode.selected() == 2 {
                let (i, j) = ((corner & 1) * 2, 1 + (corner & 2));
                let t = ui.trim();
                ui.changing.set(true);
                ui.control(EDGES[i]).set_value(
                    100. * (if i == 0 { u } else { 1. - u }).clamp(0., (0.99 - t[2 - i]).max(0.)),
                );
                ui.control(EDGES[j]).set_value(
                    100. * (if j == 1 { v } else { 1. - v }).clamp(0., (0.99 - t[4 - j]).max(0.)),
                );
                ui.changing.set(false);
            }
            ui.canvas.layer.queue_draw();
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(ui) = weak.upgrade() {
                if ui.canvas.corner.take().is_some() && ui.canvas.mode.selected() == 2 {
                    ui.preview();
                }
            }
        });
        self.canvas.layer.add_controller(drag);
    }
}
