//! Request full previews only when the user opens review. Decode one at a time.
use super::*;
use std::collections::BTreeSet;

/// Ask Rust to verify the group and selection without regenerating thumbnails.
pub fn check_request(path: &Path, scan: &Value, skip: bool, excluded: &BTreeSet<usize>) -> Value {
    if scan["imageFormat"].is_string() {
        return json!({"subs":path});
    }
    json!({
        "subs":path, "parent":scan["parent"], "group":scan["group"], "skip_dark":skip,
        "group_digest":scan["groupDigest"], "excluded":excluded, "scan_detail":"calibration"
    })
}

pub fn check_digest(expected: &Value, fresh: &Value) -> Result<()> {
    if !expected.is_string() || fresh["digest"] != *expected {
        return Err(
            "The source or calibration changed. Open it again to review the new selection.".into(),
        );
    }
    Ok(())
}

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
    index.update_relation(&[gtk::accessible::Relation::DescribedBy(&[info.upcast_ref()])]);
    index.set_round_digits(0);
    index.set_draw_value(true);
    index.set_digits(0);
    index.set_sensitive(count > 1);
    panel.append(&index);
    let include = gtk::CheckButton::new();
    // With a single exposure the scale is disabled and focus goes straight here.
    include.update_relation(&[gtk::accessible::Relation::DescribedBy(&[info.upcast_ref()])]);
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
            s.update_property(&[gtk::accessible::Property::ValueText(&format!(
                "{} of {count}",
                i + 1
            ))]);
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
            Step::Review(path, scan, skip) => check_request(path, scan, *skip, &choice),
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
    let keys = gtk::EventControllerKey::new();
    let win = dialog.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(window) = win.upgrade() {
                window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    dialog.add_controller(keys);
    dialog.set_child(Some(&panel));
    dialog.present();
    if count > 1 {
        index.grab_focus();
    } else {
        include.grab_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_rechecks_the_kept_frames_and_dark_choice_without_processing() {
        let scan = json!({"parent":"previous","group":"a","groupDigest":"fixed"});
        let request = check_request(Path::new("night"), &scan, true, &BTreeSet::from([7, 1]));
        assert_eq!(
            request,
            json!({
                "subs":"night","parent":"previous","group":"a","group_digest":"fixed",
                "excluded":[1,7],"skip_dark":true,"scan_detail":"calibration"
            })
        );
        let image = json!({"imageFormat":"RGB"});
        assert_eq!(
            check_request(Path::new("one"), &image, false, &BTreeSet::new()),
            json!({"subs":"one"})
        );
    }

    #[test]
    fn changed_or_missing_review_identity_blocks_setup_completion() {
        let fresh = json!({"digest":"current"});
        assert!(check_digest(&json!("current"), &fresh).is_ok());
        assert!(check_digest(&json!("previous"), &fresh).is_err());
        assert!(check_digest(&Value::Null, &json!({})).is_err());
    }
}
