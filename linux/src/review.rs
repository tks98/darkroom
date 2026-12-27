//! Request full previews only when the user opens review. Decode one at a time.
use super::*;

pub fn show(ui: &Rc<Window>, cards: Vec<Value>) {
    if cards.is_empty() {
        ui.status.set_label("No exposures to review.");
        return;
    }
    let dialog = gtk::Window::builder()
        .transient_for(&ui.shell)
        .modal(true)
        .title("Review exposures")
        .default_width(460)
        .default_height(530)
        .build();
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    panel.set_margin_start(18);
    panel.set_margin_end(18);
    panel.set_margin_top(18);
    panel.set_margin_bottom(18);
    let preview = gtk::Picture::builder()
        .vexpand(true)
        .can_shrink(true)
        .build();
    panel.append(&preview);
    let info = gtk::Label::new(None);
    info.set_wrap(true);
    panel.append(&info);
    let count = cards.len();
    let index = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1., count.max(2) as f64, 1.);
    index.update_property(&[gtk::accessible::Property::Label("Exposure")]);
    index.set_round_digits(0);
    index.set_sensitive(count > 1);
    panel.append(&index);
    let include = gtk::CheckButton::new();
    panel.append(&include);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let all = gtk::Button::with_label("Include all");
    let warnings = gtk::Button::with_label("Exclude warnings");
    let apply = gtk::Button::with_label("Apply selection");
    for b in [&all, &warnings, &apply] {
        row.append(b);
    }
    panel.append(&row);
    let cards = Rc::new(cards);
    let excluded = Rc::new(RefCell::new(ui.excluded.borrow().clone()));
    let pos = Rc::new(std::cell::Cell::new(0usize));
    let refresh = {
        let (check, apply, excluded, pos) = (
            include.downgrade(),
            apply.downgrade(),
            excluded.clone(),
            pos.clone(),
        );
        Rc::new(move || {
            let (Some(check), Some(apply)) = (check.upgrade(), apply.upgrade()) else {
                return;
            };
            let i = pos.get();
            let n = excluded.borrow().len();
            let selected = !excluded.borrow().contains(&i);
            check.set_label(Some(&format!(
                "Include exposure {} of {count} · {} kept",
                i + 1,
                count - n
            )));
            apply.set_sensitive(n < count);
            check.set_active(selected);
        })
    };
    let draw = {
        let (cards, refresh, pos) = (cards.clone(), refresh.clone(), pos.clone());
        move |s: &gtk::Scale| {
            let i = (s.value().round() as usize).clamp(1, count) - 1;
            pos.set(i);
            let card = &cards[i];
            let bytes = glib::Bytes::from_owned(glib::base64_decode(
                card["jpeg"].as_str().unwrap_or_default(),
            ));
            let texture = gtk::gdk::Texture::from_bytes(&bytes).ok();
            preview.set_paintable(texture.as_ref());
            info.set_label(card["caption"].as_str().unwrap_or_default());
            refresh();
        }
    };
    draw(&index);
    index.connect_value_changed(draw);
    {
        let (excluded, refresh) = (excluded.clone(), refresh.clone());
        include.connect_toggled(move |button| {
            if button.is_active() {
                excluded.borrow_mut().remove(&pos.get());
            } else {
                excluded.borrow_mut().insert(pos.get());
            }
            refresh();
        });
    }
    {
        let (excluded, refresh) = (excluded.clone(), refresh.clone());
        all.connect_clicked(move |_| {
            excluded.borrow_mut().clear();
            refresh();
        });
    }
    {
        let excluded = excluded.clone();
        warnings.connect_clicked(move |_| {
            excluded.borrow_mut().extend(
                cards
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| (c["warning"] == true).then_some(i)),
            );
            refresh();
        });
    }
    let parent = ui.clone();
    let win = dialog.downgrade();
    apply.connect_clicked(move |_| {
        if let Some(window) = win.upgrade() {
            window.close();
        }
        let choice = excluded.borrow().clone();
        if choice == *parent.excluded.borrow() {
            return;
        }
        let request = match &*parent.mode.borrow() {
            Step::Review(path, scan, skip) => json!({
                "subs":path, "parent":scan["parent"], "group":scan["group"], "skip_dark":skip,
                "group_digest":scan["groupDigest"], "excluded":choice, "scan_detail":"calibration"
            }),
            _ => return,
        };
        parent.run("Checking master dark", move |tx| {
            let update = helper(&["--session"], Some(request), tx)?;
            if !update["digest"].is_string() {
                return Err("Missing calibration review. Scan the folder again.".into());
            }
            Ok(Step::Calibration(update, choice))
        });
    });
    dialog.set_child(Some(&panel));
    dialog.present();
}
