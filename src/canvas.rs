use crate::ui::{self, PixelMask};
use cutecube_design::pixel::{Document, Rect, Tool};
use gtk::{cairo, gdk, glib, prelude::*};
use image::{Rgba, RgbaImage};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub type SharedCanvas = Rc<Canvas>;
type Point = (u32, u32);

pub struct Canvas {
    pub area: gtk::DrawingArea,
    pub doc: RefCell<Document>,
    tool: Cell<Tool>,
    color: gtk::ColorButton,
    mask: RefCell<PixelMask>,
    change: RefCell<Box<dyn Fn()>>,
    preview: RefCell<Box<dyn Fn()>>,
    previous: Cell<Option<Point>>,
    anchor: Cell<Option<Point>>,
    zoom: Cell<f64>,
    pan: Cell<(f64, f64)>,
}

impl Canvas {
    pub fn new(image: RgbaImage) -> SharedCanvas {
        let area = gtk::DrawingArea::builder()
            .content_width(280)
            .content_height(280)
            .hexpand(true)
            .vexpand(true)
            .build();
        area.add_css_class("canvas");
        let color = gtk::ColorButton::with_rgba(&gdk::RGBA::new(0.23, 0.57, 0.91, 1.));
        color.set_use_alpha(true);
        color.set_title("画笔颜色与透明度");
        let editor = Rc::new(Self {
            area,
            doc: RefCell::new(Document::new(image)),
            color,
            tool: Cell::new(Tool::Brush),
            mask: RefCell::new(Rc::new(|_| true)),
            change: RefCell::new(Box::new(|| {})),
            preview: RefCell::new(Box::new(|| {})),
            previous: Cell::new(None),
            anchor: Cell::new(None),
            zoom: Cell::new(1.),
            pan: Cell::new((0., 0.)),
        });
        Self::connect(&editor);
        editor
    }

    fn connect(editor: &SharedCanvas) {
        let weak = Rc::downgrade(editor);
        editor.area.set_draw_func(move |_, ctx, w, h| {
            if let Some(editor) = weak.upgrade() {
                editor.draw(ctx, w, h);
            }
        });
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let weak = Rc::downgrade(editor);
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(editor) = weak.upgrade() {
                editor.start(editor.point(x, y));
            }
        });
        let weak = Rc::downgrade(editor);
        drag.connect_drag_update(move |drag, x, y| {
            if let (Some(editor), Some((a, b))) = (weak.upgrade(), drag.start_point()) {
                editor.extend(editor.point(a + x, b + y));
            }
        });
        let weak = Rc::downgrade(editor);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(editor) = weak.upgrade() {
                editor.finish();
            }
        });
        editor.area.add_controller(drag);

        let pan_drag = gtk::GestureDrag::new();
        pan_drag.set_button(gdk::BUTTON_MIDDLE);
        let start = Rc::new(Cell::new((0., 0.)));
        let begin = start.clone();
        let weak = Rc::downgrade(editor);
        pan_drag.connect_drag_begin(move |_, _, _| {
            if let Some(editor) = weak.upgrade() {
                begin.set(editor.pan.get());
            }
        });
        let weak = Rc::downgrade(editor);
        pan_drag.connect_drag_update(move |_, x, y| {
            if let Some(editor) = weak.upgrade() {
                let (a, b) = start.get();
                editor.pan.set((a + x, b + y));
                editor.area.queue_draw();
            }
        });
        editor.area.add_controller(pan_drag);

        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = Rc::downgrade(editor);
        wheel.connect_scroll(move |_, _, y| {
            if let Some(editor) = weak.upgrade() {
                editor
                    .zoom
                    .set((editor.zoom.get() * 1.16_f64.powf(-y)).clamp(0.25, 16.));
                editor.area.queue_draw();
            }
            glib::Propagation::Stop
        });
        editor.area.add_controller(wheel);
    }

    pub fn toolbar(editor: &SharedCanvas, status: &gtk::Label) -> gtk::Box {
        let wrapper = ui::column(5);
        let tools = ui::row(5);
        let mut group: Option<gtk::ToggleButton> = None;
        for (label, tool) in [
            ("画笔", Tool::Brush),
            ("橡皮", Tool::Eraser),
            ("填充", Tool::Fill),
            ("吸管", Tool::Pick),
            ("框选", Tool::Select),
        ] {
            let button = gtk::ToggleButton::with_label(label);
            button.set_group(group.as_ref());
            if group.is_none() {
                button.set_active(true);
                group = Some(button.clone());
            }
            let editor = editor.clone();
            button.connect_toggled(move |button| {
                if button.is_active() {
                    editor.tool.set(tool);
                }
            });
            tools.append(&button);
        }
        tools.append(&editor.color);
        wrapper.append(&tools);

        let tools = ui::row(5);
        for (label, color, alpha) in [
            ("选区着色", true, false),
            ("设透明度", false, true),
            ("清除像素", false, false),
        ] {
            let editor = editor.clone();
            let status = status.clone();
            ui::button(&tools, label, move || {
                let rgba = editor.rgba().0;
                let result = editor.doc.borrow_mut().edit_selection(
                    color.then_some([rgba[0], rgba[1], rgba[2]]),
                    if color {
                        None
                    } else if alpha {
                        Some(rgba[3])
                    } else {
                        Some(0)
                    },
                    &**editor.mask.borrow(),
                );
                match result {
                    Ok(changed) => editor.refresh(changed),
                    Err(error) => status.set_text(&error.to_string()),
                }
            });
        }
        let this = editor.clone();
        ui::button(&tools, "取消选区", move || {
            this.doc.borrow_mut().selection = None;
            this.refresh(false);
        });
        let this = editor.clone();
        ui::button(&tools, "缩放复位", move || {
            this.zoom.set(1.);
            this.pan.set((0., 0.));
            this.area.queue_draw();
        });
        wrapper.append(&tools);
        wrapper
    }

    pub fn mask(&self, mask: PixelMask) {
        *self.mask.borrow_mut() = mask;
        self.refresh(false);
    }
    pub fn on_change(&self, callback: impl Fn() + 'static) {
        *self.change.borrow_mut() = Box::new(callback);
    }
    pub fn on_preview(&self, callback: impl Fn() + 'static) {
        *self.preview.borrow_mut() = Box::new(callback);
    }

    pub fn load(&self, image: RgbaImage) {
        *self.doc.borrow_mut() = Document::new(image);
        self.zoom.set(1.);
        self.pan.set((0., 0.));
        self.refresh(false);
    }

    pub fn replace(&self, image: RgbaImage) {
        self.doc.borrow_mut().replace(image);
        self.refresh(true);
    }
    pub fn undo(&self) {
        let changed = self.doc.borrow_mut().undo();
        self.refresh(changed);
    }
    pub fn redo(&self) {
        let changed = self.doc.borrow_mut().redo();
        self.refresh(changed);
    }

    pub fn refresh(&self, changed: bool) {
        self.area.queue_draw();
        (self.preview.borrow())();
        if changed {
            (self.change.borrow())();
        }
    }

    fn rgba(&self) -> Rgba<u8> {
        let c = self.color.rgba();
        Rgba([c.red(), c.green(), c.blue(), c.alpha()].map(|c| (c * 255.).round() as u8))
    }

    pub fn start(&self, point: Option<Point>) {
        self.previous.set(None);
        self.anchor.set(point);
        if matches!(self.tool.get(), Tool::Brush | Tool::Eraser | Tool::Fill) {
            self.doc.borrow_mut().begin();
        }
        self.extend(point);
    }

    pub fn extend(&self, point: Option<Point>) {
        let Some(point) = point else {
            self.previous.set(None);
            return;
        };
        let tool = self.tool.get();
        let mut doc = self.doc.borrow_mut();
        match tool {
            Tool::Pick => {
                let p = doc
                    .image
                    .get_pixel(point.0, point.1)
                    .0
                    .map(|c| f32::from(c) / 255.);
                self.color.set_rgba(&gdk::RGBA::new(p[0], p[1], p[2], p[3]));
            }
            Tool::Select => {
                if let Some(a) = self.anchor.get() {
                    doc.selection = Some(Rect::between(a, point));
                }
            }
            Tool::Fill if self.previous.get().is_some() => {}
            _ => doc.paint(
                self.previous.get().unwrap_or(point),
                point,
                tool,
                self.rgba(),
                &**self.mask.borrow(),
            ),
        }
        self.previous.set(Some(point));
        drop(doc);
        self.refresh(false);
    }

    pub fn finish(&self) {
        self.previous.set(None);
        self.anchor.set(None);
        let changed = self.doc.borrow_mut().end();
        self.refresh(changed);
    }

    fn bounds(&self, image: &RgbaImage, width: i32, height: i32) -> (f64, f64, f64) {
        let w = f64::from(image.width());
        let h = f64::from(image.height());
        let scale = ((f64::from(width) - 20.) / w)
            .min((f64::from(height) - 20.) / h)
            .max(0.01)
            * self.zoom.get();
        let (dx, dy) = self.pan.get();
        (
            (f64::from(width) - w * scale) / 2. + dx,
            (f64::from(height) - h * scale) / 2. + dy,
            scale,
        )
    }

    fn point(&self, x: f64, y: f64) -> Option<Point> {
        let doc = self.doc.borrow();
        let (a, b, scale) = self.bounds(&doc.image, self.area.width(), self.area.height());
        let u = (x - a) / scale;
        let v = (y - b) / scale;
        (u >= 0.
            && v >= 0.
            && u < f64::from(doc.image.width())
            && v < f64::from(doc.image.height()))
        .then_some((u as u32, v as u32))
    }

    fn draw(&self, ctx: &cairo::Context, width: i32, height: i32) {
        let doc = self.doc.borrow();
        let (x, y, scale) = self.bounds(&doc.image, width, height);
        ui::checker(
            ctx,
            x,
            y,
            f64::from(doc.image.width()) * scale,
            f64::from(doc.image.height()) * scale,
            scale.clamp(5., 14.),
        );
        ui::paint_image(ctx, &doc.image, x, y, scale);
        if let Some(r) = doc.selection {
            ctx.rectangle(
                x + f64::from(r.x) * scale,
                y + f64::from(r.y) * scale,
                f64::from(r.w) * scale,
                f64::from(r.h) * scale,
            );
            ctx.set_source_rgba(0.15, 0.55, 1., 0.35);
            let _ = ctx.fill_preserve();
            ctx.set_source_rgb(0.23, 0.60, 1.);
            ctx.set_line_width(2.);
            let _ = ctx.stroke();
        }
    }
}
