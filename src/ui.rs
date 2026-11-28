use adw::prelude::*;
use anyhow::{Result, anyhow};
use gtk::{Align, Orientation, cairo, gdk, glib};
use image::RgbaImage;
use std::{path::PathBuf, rc::Rc, time::Duration};

pub fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(Orientation::Horizontal, spacing)
}
pub fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(Orientation::Vertical, spacing)
}

pub fn margins(widget: &impl IsA<gtk::Widget>, space: i32) {
    widget.set_margin_top(space);
    widget.set_margin_bottom(space);
    widget.set_margin_start(space);
    widget.set_margin_end(space);
}

pub fn button(row: &gtk::Box, label: &str, callback: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.connect_clicked(move |_| callback());
    row.append(&button);
    button
}

pub fn title(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_halign(Align::Start);
    label.add_css_class(class);
    label
}

pub fn report(status: &gtk::Label, result: Result<&str>) {
    match result {
        Ok(message) => status.set_text(message),
        Err(error) => status.set_text(&format!("{error:#}")),
    }
}

pub fn window(widget: &impl IsA<gtk::Widget>) -> gtk::Window {
    widget.root().and_downcast().expect("已挂载的 GTK 窗口")
}

pub fn choose(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    save_name: Option<&str>,
    patterns: &[&str],
    callback: impl Fn(PathBuf) + 'static,
) {
    let action = if save_name.is_some() {
        gtk::FileChooserAction::Save
    } else {
        gtk::FileChooserAction::Open
    };
    let dialog = gtk::FileChooserNative::new(
        Some(title),
        Some(&window(parent)),
        action,
        Some("确定"),
        Some("取消"),
    );
    let filter = gtk::FileFilter::new();
    for pattern in patterns {
        filter.add_pattern(pattern);
    }
    dialog.add_filter(&filter);
    if let Some(name) = save_name {
        dialog.set_current_name(name);
    }
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(path) = dialog.file().and_then(|file| file.path()) {
                callback(path);
            }
        }
        dialog.destroy();
    });
    dialog.show();
}

pub fn prompt(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    help: &str,
    value: &str,
    callback: impl Fn(String) + 'static,
) {
    let dialog = adw::MessageDialog::builder()
        .heading(title)
        .body(help)
        .transient_for(&window(parent))
        .modal(true)
        .build();
    let entry = gtk::Entry::new();
    entry.set_text(value);
    entry.set_activates_default(true);
    dialog.set_extra_child(Some(&entry));
    dialog.add_responses(&[("cancel", "取消"), ("ok", "确定")]);
    dialog.set_close_response("cancel");
    dialog.set_default_response(Some("ok"));
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dialog.connect_response(Some("ok"), move |_, _| callback(entry.text().to_string()));
    dialog.present();
}

pub fn background<T: Send + 'static>(
    task: impl FnOnce() -> Result<T> + Send + 'static,
    done: impl FnOnce(Result<T>) + 'static,
) {
    let mut task = Some(std::thread::spawn(task));
    let mut done = Some(done);
    glib::timeout_add_local(Duration::from_millis(40), move || {
        if !task.as_ref().unwrap().is_finished() {
            return glib::ControlFlow::Continue;
        }
        let result = task
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err(anyhow!("后台操作异常结束")));
        done.take().unwrap()(result);
        glib::ControlFlow::Break
    });
}

pub fn paint_image(ctx: &cairo::Context, image: &RgbaImage, x: f64, y: f64, scale: f64) {
    let mut surface = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        image.width() as i32,
        image.height() as i32,
    )
    .unwrap();
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data().unwrap();
        for (x, y, pixel) in image.enumerate_pixels() {
            let [r, g, b, a] = pixel.0;
            let pre = |c: u8| (u32::from(c) * u32::from(a) + 127) / 255;
            let v = (u32::from(a) << 24) | (pre(r) << 16) | (pre(g) << 8) | pre(b);
            let start = y as usize * stride + x as usize * 4;
            data[start..start + 4].copy_from_slice(&v.to_ne_bytes());
        }
    }
    let _ = ctx.save();
    ctx.translate(x, y);
    ctx.scale(scale, scale);
    if ctx.set_source_surface(&surface, 0., 0.).is_ok() {
        ctx.source().set_filter(cairo::Filter::Nearest);
        let _ = ctx.paint();
    }
    let _ = ctx.restore();
}

pub fn checker(ctx: &cairo::Context, x: f64, y: f64, w: f64, h: f64, cell: f64) {
    let _ = ctx.save();
    ctx.rectangle(x, y, w, h);
    ctx.clip();
    ctx.set_source_rgb(0.49, 0.50, 0.53);
    let _ = ctx.paint();
    ctx.set_source_rgb(0.61, 0.62, 0.64);
    for row in 0..(h / cell).ceil() as usize {
        for col in (row % 2..(w / cell).ceil() as usize).step_by(2) {
            ctx.rectangle(x + col as f64 * cell, y + row as f64 * cell, cell, cell);
        }
    }
    let _ = ctx.fill();
    let _ = ctx.restore();
}

pub fn short_name(path: &std::path::Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub type PixelMask = Rc<dyn Fn((u32, u32)) -> bool>;

pub fn shortcut(
    widget: &impl IsA<gtk::Widget>,
    key: gdk::Key,
    modifiers: gdk::ModifierType,
    callback: impl Fn() + 'static,
) {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Managed);
    let shortcut = gtk::Shortcut::new(
        Some(gtk::KeyvalTrigger::new(key, modifiers)),
        Some(gtk::CallbackAction::new(move |_, _| {
            callback();
            glib::Propagation::Stop
        })),
    );
    controller.add_shortcut(shortcut);
    widget.add_controller(controller);
}
