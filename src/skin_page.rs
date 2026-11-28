use crate::{
    canvas::{Canvas, SharedCanvas},
    ui,
};
use adw::prelude::*;
use anyhow::{Context, Result};
use cutecube_design::{
    pixel, read_file, save_file,
    skin::{self, View},
};
use gtk::{gdk, glib};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct SkinPage {
    pub root: gtk::Box,
    pub canvas: SharedCanvas,
    preview: gtk::DrawingArea,
    view: Cell<View>,
    name: gtk::Entry,
    status: gtk::Label,
    draft: PathBuf,
    model: gtk::DropDown,
    outer: gtk::Switch,
    show_outer: gtk::Switch,
    saving: RefCell<Option<glib::SourceId>>,
}

impl SkinPage {
    pub fn new(dir: &Path) -> Rc<Self> {
        let canvas = Canvas::new(skin::starter(false));
        let root = ui::column(10);
        ui::margins(&root, 16);
        let status = ui::title(
            "拖动模型旋转。切换到绘制后可直接在模型上编辑。",
            "dim-label",
        );
        status.set_wrap(true);
        let preview = gtk::DrawingArea::builder()
            .content_width(280)
            .content_height(270)
            .hexpand(true)
            .vexpand(true)
            .build();
        preview.add_css_class("canvas");
        let name = gtk::Entry::builder()
            .text("我的皮肤")
            .max_length(60)
            .width_chars(9)
            .hexpand(true)
            .build();
        name.set_placeholder_text(Some("皮肤名称"));
        let model = gtk::DropDown::from_strings(&["标准手臂", "纤细手臂"]);
        let outer = gtk::Switch::new();
        let show_outer = gtk::Switch::builder().active(true).build();
        let page = Rc::new(Self {
            root,
            canvas,
            preview,
            view: Cell::new(View::default()),
            name,
            status,
            draft: dir.join("skin.png"),
            model,
            outer,
            show_outer,
            saving: RefCell::new(None),
        });
        page.build();
        page.restore();
        page
    }

    fn build(self: &Rc<Self>) {
        let header = ui::row(6);
        header.append(&self.name);
        let me = self.clone();
        ui::button(&header, "新建", move || {
            ui::prompt(
                &me.root,
                "新建皮肤",
                "输入皮肤名称。",
                "我的皮肤",
                {
                    let me = me.clone();
                    move |name| {
                        me.name.set_text(&name);
                        me.canvas.replace(image::RgbaImage::new(64, 64));
                    }
                },
            )
        });
        let me = self.clone();
        ui::button(&header, "模板", move || {
            me.canvas.replace(skin::starter(me.view.get().slim))
        });
        let me = self.clone();
        ui::button(&header, "打开 PNG", move || {
            ui::choose(&me.root, "打开皮肤 PNG", None, &["*.png", "*.PNG"], {
                let me = me.clone();
                move |path| {
                    let result =
                        read_file(&path, 8 * 1024 * 1024).and_then(|bytes| skin::normalize(&bytes));
                    match result {
                        Ok(image) => {
                            me.name.set_text(&ui::short_name(&path));
                            me.canvas.replace(image);
                            me.status.set_text("已载入皮肤");
                        }
                        Err(error) => ui::report(&me.status, Err(error)),
                    }
                }
            })
        });
        let me = self.clone();
        ui::button(&header, "玩家皮肤", move || {
            ui::prompt(
                &me.root,
                "导入玩家皮肤",
                "输入 Minecraft Java 玩家名。",
                "",
                {
                    let me = me.clone();
                    move |name| {
                        let token = me.canvas.doc.borrow().image.clone();
                        let old_name = me.name.text();
                        me.status.set_text("正在获取公开皮肤…");
                        let page = me.clone();
                        ui::background(
                            {
                                let name = name.clone();
                                move || skin::player(name.trim())
                            },
                            move |result| match result {
                                Ok((image, slim))
                                    if page.canvas.doc.borrow().image == token
                                        && page.name.text() == old_name =>
                                {
                                    page.name.set_text(name.trim());
                                    page.model.set_selected(u32::from(slim));
                                    page.canvas.replace(image);
                                    page.status.set_text("已载入玩家皮肤");
                                }
                                Ok(_) => {
                                    page.status.set_text("画布已有新的编辑，请重新导入玩家皮肤")
                                }
                                Err(error) => ui::report(&page.status, Err(error)),
                            },
                        );
                    }
                },
            )
        });
        let c = self.canvas.clone();
        ui::button(&header, "撤销", move || c.undo());
        let c = self.canvas.clone();
        ui::button(&header, "重做", move || c.redo());
        let me = self.clone();
        let export = ui::button(&header, "导出 PNG", move || me.export(false));
        export.add_css_class("suggested-action");
        self.root.append(&header);

        let columns = gtk::Paned::new(gtk::Orientation::Horizontal);
        columns.set_vexpand(true);
        columns.set_wide_handle(true);
        columns.set_position(370);
        let left = ui::column(8);
        left.set_margin_end(8);
        let view_header = ui::row(6);
        view_header.append(&ui::title("3D 预览", "heading"));
        let mode = gtk::DropDown::from_strings(&["旋转", "绘制"]);
        view_header.append(&mode);
        let me = self.clone();
        ui::button(&view_header, "导出预览", move || me.export(true));
        if let Some(endpoint) = std::env::var_os("CUTECUBE_DESIGN_IMPORT") {
            let me = self.clone();
            let endpoint = endpoint.to_string_lossy().into_owned();
            ui::button(&view_header, "送到动画素材库", move || {
                me.send_to_cube(&endpoint)
            });
        }
        left.append(&view_header);
        left.append(&self.preview);
        let options = ui::row(8);
        options.append(&self.model);
        options.append(&ui::title("编辑外层", "dim-label"));
        options.append(&self.outer);
        options.append(&ui::title("显示外层", "dim-label"));
        options.append(&self.show_outer);
        left.append(&options);
        columns.set_start_child(Some(&left));

        let right = ui::column(8);
        right.set_margin_start(8);
        right.append(&ui::title("64 × 64 展开图", "heading"));
        right.append(&self.canvas.area);
        right.append(&Canvas::toolbar(&self.canvas, &self.status));
        let face = gtk::DropDown::from_strings(&[
            "选择身体部位",
            "头部",
            "身体",
            "右臂",
            "左臂",
            "右腿",
            "左腿",
        ]);
        let side = gtk::DropDown::from_strings(&["正面", "右侧", "顶面", "左侧", "背面", "底面"]);
        let face_bar = ui::row(6);
        face_bar.append(&face);
        face_bar.append(&side);
        let me = self.clone();
        ui::button(&face_bar, "选中整面", move || {
            let v = me.view.get();
            let part = face.selected();
            if (1..=6).contains(&part) {
                me.canvas.doc.borrow_mut().selection = skin::faces(v.slim, v.edit_outer)
                    .get((6 * (part - 1) + side.selected()) as usize)
                    .copied();
                me.canvas.refresh(false);
            } else {
                me.status.set_text("请先选择身体部位");
            }
        });
        right.append(&face_bar);
        columns.set_end_child(Some(&right));
        self.root.append(&columns);
        self.root.append(&self.status);

        let me = Rc::downgrade(self);
        self.canvas.on_change(move || {
            if let Some(me) = me.upgrade() {
                me.queue_save();
            }
        });
        let preview = self.preview.clone();
        self.canvas.on_preview(move || preview.queue_draw());
        let me = Rc::downgrade(self);
        self.preview.set_draw_func(move |_, ctx, w, h| {
            if let Some(me) = me.upgrade() {
                let side = f64::from(w.min(h));
                let doc = me.canvas.doc.borrow();
                let image = me.view.get().render(&doc.image, 220, doc.selection);
                ui::paint_image(
                    ctx,
                    &image,
                    (f64::from(w) - side) / 2.,
                    (f64::from(h) - side) / 2.,
                    side / 220.,
                );
            }
        });
        let me = self.clone();
        self.model.connect_selected_notify(move |_| {
            me.sync_view();
            me.queue_save();
        });
        let me = self.clone();
        self.outer.connect_active_notify(move |switch| {
            if switch.is_active() {
                me.show_outer.set_active(true);
            }
            me.sync_view();
        });
        let me = self.clone();
        self.show_outer.connect_active_notify(move |switch| {
            if !switch.is_active() {
                me.outer.set_active(false);
            }
            me.sync_view();
        });
        let me = Rc::downgrade(self);
        self.name.connect_changed(move |_| {
            if let Some(me) = me.upgrade() {
                me.queue_save();
            }
        });
        let origin = Rc::new(Cell::new(None::<View>));
        let drag = {
            let drag = gtk::GestureDrag::new();
            let origin = origin.clone();
            let mode = mode.clone();
            let me = self.clone();
            drag.connect_drag_begin(move |_, x, y| {
                origin.set((mode.selected() == 0).then_some(me.view.get()));
                if mode.selected() != 0 {
                    me.canvas.start(me.point(x, y));
                }
            });
            drag
        };
        let me = self.clone();
        drag.connect_drag_update(move |drag, x, y| {
            if let Some(mut v) = origin.get() {
                v.yaw -= x as f32 * 0.016;
                v.pitch = (v.pitch + y as f32 * 0.016).clamp(-1.5, 1.5);
                me.view.set(v);
                me.preview.queue_draw();
            } else if let Some((a, b)) = drag.start_point() {
                me.canvas.extend(me.point(a + x, b + y));
            }
        });
        let canvas = self.canvas.clone();
        drag.connect_drag_end(move |_, _, _| canvas.finish());
        self.preview.add_controller(drag);
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let me = self.clone();
        scroll.connect_scroll(move |_, _, y| {
            let mut v = me.view.get();
            v.zoom = (v.zoom * 1.15_f32.powf(-y as f32)).clamp(0.45, 5.);
            me.view.set(v);
            me.preview.queue_draw();
            glib::Propagation::Stop
        });
        self.preview.add_controller(scroll);
        let me = self.clone();
        ui::shortcut(&self.root, gdk::Key::z, crate::PRIMARY, move || {
            me.canvas.undo()
        });
        let me = self.clone();
        ui::shortcut(
            &self.root,
            gdk::Key::z,
            crate::PRIMARY | gdk::ModifierType::SHIFT_MASK,
            move || me.canvas.redo(),
        );
        self.sync_view();
    }

    fn sync_view(&self) {
        let mut view = self.view.get();
        view.slim = self.model.selected() == 1;
        view.edit_outer = self.outer.is_active();
        view.show_outer = self.show_outer.is_active();
        let faces = skin::faces(view.slim, view.edit_outer);
        self.view.set(view);
        self.canvas.mask(Rc::new(move |point| {
            faces.iter().any(|r| r.contains(point))
        }));
    }

    fn point(&self, x: f64, y: f64) -> Option<(u32, u32)> {
        let w = self.preview.width() as f32;
        let h = self.preview.height() as f32;
        let view = self.view.get();
        let scale = 37. / w.min(h) / view.zoom;
        view.pick((x as f32 - w / 2.) * scale, (y as f32 - h / 2.) * scale)
    }

    fn export(self: &Rc<Self>, preview: bool) {
        let name = format!(
            "{}{}.png",
            self.name.text(),
            if preview { "-3D" } else { "" }
        );
        let me = self.clone();
        ui::choose(
            &self.root,
            "导出 PNG",
            Some(&name),
            &["*.png"],
            move |path| {
                let doc = me.canvas.doc.borrow();
                let image = if preview {
                    let mut view = me.view.get();
                    view.edit_outer = false;
                    view.render(&doc.image, 768, None)
                } else {
                    doc.image.clone()
                };
                let result = pixel::encode(&image).and_then(|bytes| save_file(&path, &bytes));
                ui::report(&me.status, result.map(|_| "已导出 PNG"));
            },
        );
    }

    fn send_to_cube(&self, endpoint: &str) {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let image = self.canvas.doc.borrow().image.clone();
        let slim = self.view.get().slim;
        let name = self.name.text().to_string();
        let endpoint = endpoint.to_owned();
        self.status.set_text("正在保存到动画素材库…");
        let status = self.status.clone();
        ui::background(
            move || {
                let body = serde_json::json!({
                    "name":name,"skinModel":if slim {"alex"} else {"steve"},
                    "dataUrl":format!("data:image/png;base64,{}",STANDARD.encode(pixel::encode(&image)?))
                });
                let origin = endpoint
                    .strip_suffix("/api/mc-tools/skin-import")
                    .context("无法连接 CuteCube")?;
                let response = ureq::AgentBuilder::new()
                    .redirects(0)
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .post(&endpoint)
                    .set("Origin", origin)
                    .set("Content-Type", "application/json")
                    .send_string(&body.to_string())?;
                anyhow::ensure!(response.status() == 200, "CuteCube 未保存皮肤");
                Ok(())
            },
            move |result| {
                ui::report(
                    &status,
                    result.map(|_| "已保存。请在 CuteCube 动画素材库刷新后选择。"),
                )
            },
        );
    }

    fn restore(&self) {
        if let Ok(bytes) =
            read_file(&self.draft, 8 * 1024 * 1024).and_then(|bytes| skin::normalize(&bytes))
        {
            let meta = std::fs::read(self.draft.with_extension("json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
            if let Some(meta) = meta {
                if let Some(name) = meta["name"].as_str() {
                    self.name.set_text(name);
                }
                self.model.set_selected(u32::from(meta["slim"] == true));
            }
            self.canvas.load(bytes);
            self.status.set_text("已恢复上次的皮肤草稿");
        }
    }

    fn queue_save(self: &Rc<Self>) {
        if let Some(id) = self.saving.borrow_mut().take() {
            id.remove();
        }
        let me = Rc::downgrade(self);
        *self.saving.borrow_mut() = Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(300),
            move || {
                if let Some(me) = me.upgrade() {
                    me.saving.borrow_mut().take();
                    if let Err(error) = me.save() {
                        ui::report(&me.status, Err(error));
                    }
                }
            },
        ));
    }

    pub fn flush(&self) {
        if let Some(id) = self.saving.borrow_mut().take() {
            id.remove();
            if let Err(error) = self.save() {
                ui::report(&self.status, Err(error));
            }
        }
    }

    fn save(&self) -> Result<()> {
        save_file(
            &self.draft,
            &pixel::encode(&self.canvas.doc.borrow().image)?,
        )?;
        let metadata =
            serde_json::json!({"name":self.name.text().as_str(),"slim":self.view.get().slim});
        save_file(
            &self.draft.with_extension("json"),
            &serde_json::to_vec(&metadata)?,
        )
    }
}
