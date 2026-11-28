use crate::{
    canvas::{Canvas, SharedCanvas},
    ui,
};
use adw::prelude::*;
use anyhow::{Context, Result, ensure};
use cutecube_design::{
    pack::{self, BaseLibrary, Files, Pack},
    pixel, read_file, save_file,
};
use gtk::{gdk, glib};
use image::RgbaImage;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

struct Project {
    pack: Pack,
    active: Option<String>,
    undo: VecDeque<Pack>,
    redo: VecDeque<Pack>,
}

impl Project {
    fn new(pack: Pack) -> Self {
        Self {
            pack,
            active: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Pack)) -> bool {
        let before = self.pack.clone();
        edit(&mut self.pack);
        if before.metadata == self.pack.metadata && before.files == self.pack.files {
            return false;
        }
        self.undo.push_back(before);
        while self.undo.len() > 24 {
            self.undo.pop_front();
        }
        self.redo.clear();
        true
    }

    fn history(&mut self, undo: bool) -> bool {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(pack) = from.pop_back() {
            to.push_back(std::mem::replace(&mut self.pack, pack));
            true
        } else {
            false
        }
    }
}

pub struct PackPage {
    pub root: gtk::Box,
    pub canvas: SharedCanvas,
    project: RefCell<Project>,
    base: RefCell<BaseLibrary>,
    names: gtk::StringList,
    selected: gtk::SingleSelection,
    selected_path: gtk::Label,
    status: gtk::Label,
    search: gtk::SearchEntry,
    version: gtk::DropDown,
    category: gtk::DropDown,
    name: gtk::Entry,
    description: gtk::Entry,
    draft: PathBuf,
    updating: Cell<bool>,
    revision: Cell<u64>,
    saving: RefCell<Option<glib::SourceId>>,
    loading_base: Cell<u64>,
    busy: Cell<bool>,
}

impl PackPage {
    pub fn new(dir: &Path) -> Rc<Self> {
        let draft = dir.join("pack.zip");
        let saved = read_file(&draft, pack::MAX_ZIP)
            .and_then(|bytes| Pack::open(&bytes))
            .ok();
        let root = ui::column(9);
        ui::margins(&root, 16);
        let names = gtk::StringList::new(&[]);
        let selected = gtk::SingleSelection::new(Some(names.clone()));
        selected.set_autoselect(false);
        selected.set_can_unselect(true);
        let version = gtk::DropDown::from_strings(&["Java 1.21.11", "Java 26.2", "Java 26.3"]);
        version.set_selected(1);
        let name = gtk::Entry::builder()
            .text("我的材质包")
            .max_length(60)
            .hexpand(true)
            .width_chars(12)
            .build();
        name.set_placeholder_text(Some("材质包名称"));
        let description = gtk::Entry::builder().max_length(512).hexpand(true).build();
        description.set_placeholder_text(Some("材质包简介"));
        let page = Rc::new(Self {
            root,
            canvas: Canvas::new(RgbaImage::new(16, 16)),
            project: RefCell::new(Project::new(saved.unwrap_or_else(|| Pack::new((88, 0))))),
            base: RefCell::new(BaseLibrary::from_jar(Files::new())),
            names,
            selected,
            selected_path: ui::title("选择或添加一张贴图", "heading"),
            status: ui::title("打开现有 ZIP，或从原版材质开始。", "dim-label"),
            search: gtk::SearchEntry::builder()
                .placeholder_text("搜索材质名称或路径")
                .build(),
            version,
            category: gtk::DropDown::from_strings(&[
                "全部贴图",
                "方块",
                "物品",
                "生物",
                "粒子",
                "仅修改",
            ]),
            name,
            description,
            draft,
            updating: Cell::new(false),
            revision: Cell::new(0),
            saving: RefCell::new(None),
            loading_base: Cell::new(0),
            busy: Cell::new(false),
        });
        if let Ok(name) = std::fs::read_to_string(page.draft.with_extension("name")) {
            page.name.set_text(&name);
        }
        page.build();
        page.restore_description();
        page.rebuild(None);
        page
    }

    fn build(self: &Rc<Self>) {
        let top = ui::row(6);
        top.append(&self.name);
        let me = self.clone();
        ui::button(&top, "新建", move || {
            let format = me.choice().1;
            me.reset(Pack::new(format), "我的材质包");
        });
        let me = self.clone();
        ui::button(&top, "打开 ZIP", move || me.choose_pack(false));
        let me = self.clone();
        ui::button(&top, "合并 ZIP", move || me.choose_pack(true));
        let me = self.clone();
        ui::button(&top, "撤销", move || me.history(true));
        let me = self.clone();
        ui::button(&top, "重做", move || me.history(false));
        let me = self.clone();
        let export = ui::button(&top, "导出 ZIP", move || me.export());
        export.add_css_class("suggested-action");
        self.root.append(&top);

        let columns = gtk::Paned::new(gtk::Orientation::Horizontal);
        columns.set_position(310);
        columns.set_wide_handle(true);
        columns.set_vexpand(true);
        let left = ui::column(7);
        left.set_margin_end(8);
        left.append(&ui::title("贴图库", "heading"));
        left.append(&self.search);
        let left_tools = ui::row(6);
        left_tools.append(&self.category);
        let me = self.clone();
        ui::button(&left_tools, "添加贴图", move || me.add_texture());
        left.append(&left_tools);

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let label = ui::title("", "texture-label");
            ui::margins(&label, 5);
            label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            item.set_child(Some(&label));
        });
        let me = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let label = item.child().and_downcast::<gtk::Label>().unwrap();
            let name = item.item().and_downcast::<gtk::StringObject>().unwrap();
            let path = name.string();
            if let Some(page) = me.upgrade() {
                let base = page.base.borrow();
                label.set_text(
                    base.names
                        .get(path.as_str())
                        .map_or(path.as_str(), String::as_str),
                );
            }
            label.set_tooltip_text(Some(&path));
        });
        let list = gtk::ListView::new(Some(self.selected.clone()), Some(factory));
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_width(220)
            .vexpand(true)
            .child(&list)
            .build();
        scroll.add_css_class("card");
        left.append(&scroll);
        let version_tools = ui::row(5);
        version_tools.append(&self.version);
        let me = self.clone();
        ui::button(&version_tools, "下载原版", move || me.base_dialog(true));
        let me = self.clone();
        ui::button(&version_tools, "打开 JAR", move || me.base_dialog(false));
        left.append(&version_tools);
        columns.set_start_child(Some(&left));

        let right = ui::column(7);
        right.set_margin_start(8);
        self.selected_path
            .set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        right.append(&self.selected_path);
        right.append(&self.canvas.area);
        right.append(&Canvas::toolbar(&self.canvas, &self.status));
        let commands = ui::row(5);
        let me = self.clone();
        ui::button(&commands, "替换 PNG", move || me.change_png(false));
        let me = self.clone();
        ui::button(&commands, "导出 PNG", move || me.change_png(true));
        let me = self.clone();
        ui::button(&commands, "预览", move || me.preview());
        let me = self.clone();
        ui::button(&commands, "动画设置", move || me.animation());
        let me = self.clone();
        ui::button(&commands, "音效与音乐", move || me.audio());
        right.append(&commands);
        columns.set_end_child(Some(&right));
        self.root.append(&columns);

        let settings = ui::row(7);
        settings.append(&self.description);
        let me = self.clone();
        ui::button(&settings, "设为所选版本", move || {
            let format = me.choice().1;
            let shape = Pack::new(format).metadata;
            me.edit(|p| {
                p.metadata["pack"]["min_format"] = shape["pack"]["min_format"].clone();
                p.metadata["pack"]["max_format"] = shape["pack"]["max_format"].clone();
            });
            me.status.set_text("已更新材质包格式范围");
        });
        self.root.append(&settings);
        self.status.set_wrap(true);
        self.root.append(&self.status);

        let me = Rc::downgrade(self);
        self.selected.connect_selected_notify(move |selection| {
            if let Some(me) = me.upgrade() {
                if me.updating.get() {
                    return;
                }
                let name = selection
                    .selected_item()
                    .and_downcast::<gtk::StringObject>()
                    .map(|name| name.string().to_string());
                me.select(name);
            }
        });
        let me = self.clone();
        self.search
            .connect_search_changed(move |_| me.rebuild(me.active()));
        let me = self.clone();
        self.category
            .connect_selected_notify(move |_| me.rebuild(me.active()));
        let me = Rc::downgrade(self);
        self.canvas.on_change(move || {
            if let Some(me) = me.upgrade() {
                let Some(path) = me.active() else {
                    return;
                };
                let result = pixel::encode(&me.canvas.doc.borrow().image);
                match result {
                    Ok(data) => {
                        if me.edit(|p| {
                            p.files.insert(path, data.into());
                        }) {
                            me.status.set_text("贴图已修改 · 草稿自动保存");
                        }
                    }
                    Err(error) => ui::report(&me.status, Err(error)),
                }
            }
        });
        let me = self.clone();
        self.name.connect_changed(move |_| {
            if !me.updating.get() {
                me.queue_save();
            }
        });
        let me = self.clone();
        self.description.connect_changed(move |input| {
            if !me.updating.get() {
                me.edit(|p| {
                    p.metadata["pack"]["description"] =
                        serde_json::Value::String(input.text().into())
                });
            }
        });
        let me = self.clone();
        self.version.connect_selected_notify(move |_| {
            me.loading_base.set(me.loading_base.get().wrapping_add(1));
            *me.base.borrow_mut() = BaseLibrary::from_jar(Files::new());
            me.rebuild(me.active());
            me.try_cached_base();
        });
        let me = self.clone();
        ui::shortcut(&self.root, gdk::Key::z, crate::PRIMARY, move || {
            me.history(true)
        });
        let me = self.clone();
        ui::shortcut(
            &self.root,
            gdk::Key::z,
            crate::PRIMARY | gdk::ModifierType::SHIFT_MASK,
            move || me.history(false),
        );
        self.try_cached_base();
    }

    fn active(&self) -> Option<String> {
        self.project.borrow().active.clone()
    }

    fn choice(&self) -> (&'static str, (u8, u8)) {
        pack::VERSIONS[self.version.selected() as usize]
    }

    fn edit(self: &Rc<Self>, cb: impl FnOnce(&mut Pack)) -> bool {
        let changed = self.project.borrow_mut().edit(cb);
        if changed {
            self.revision.set(self.revision.get().wrapping_add(1));
            self.queue_save();
        }
        changed
    }

    fn rebuild(&self, active: Option<String>) {
        let p = self.project.borrow();
        let base = self.base.borrow();
        let search = self.search.text().to_lowercase();
        let wanted = self.category.selected();
        let categories = [
            "",
            "textures/block/",
            "textures/item/",
            "textures/entity/",
            "textures/particle/",
        ];
        let prefix = categories.get(wanted as usize).copied().unwrap_or("");
        let mut paths = BTreeSet::new();
        for entry in p.pack.files.keys().chain(base.files.keys()) {
            if pack::is_texture(entry)
                && (entry.contains(&search)
                    || base
                        .names
                        .get(entry)
                        .is_some_and(|label| label.to_lowercase().contains(&search)))
                && (wanted == 0
                    || (wanted == 5 && p.pack.files.contains_key(entry))
                    || (wanted < 5 && entry.contains(prefix)))
            {
                paths.insert(entry.clone());
            }
        }
        drop(base);
        drop(p);
        let items = paths.iter().map(String::as_str).collect::<Vec<_>>();
        self.updating.set(true);
        self.names.splice(0, self.names.n_items(), &items);
        let index = active
            .as_ref()
            .and_then(|path| items.iter().position(|entry| *entry == path))
            .map(|i| i as u32);
        self.selected
            .set_selected(index.unwrap_or(gtk::INVALID_LIST_POSITION));
        self.updating.set(false);
        self.select(active);
    }

    fn select(&self, path: Option<String>) {
        let result = path.as_ref().map(|path| {
            let p = self.project.borrow();
            let base = self.base.borrow();
            let bytes = p
                .pack
                .files
                .get(path)
                .or_else(|| base.files.get(path))
                .context("找不到这张贴图")?;
            pixel::decode(bytes)
        });
        match result {
            Some(Ok(image)) => {
                let path = path.unwrap();
                self.selected_path.set_text(&format!(
                    "{} × {} · {}",
                    image.width(),
                    image.height(),
                    path
                ));
                self.selected_path.set_tooltip_text(Some(&path));
                self.canvas.load(image);
                self.canvas.area.set_sensitive(true);
                self.project.borrow_mut().active = Some(path);
            }
            result => {
                self.project.borrow_mut().active = None;
                self.canvas.area.set_sensitive(false);
                self.canvas.load(RgbaImage::new(16, 16));
                self.selected_path.set_text("选择或添加一张贴图");
                self.selected_path.set_tooltip_text(None);
                if let Some(Err(error)) = result {
                    ui::report(&self.status, Err(error));
                }
            }
        }
    }

    fn restore_description(&self) {
        let p = self.project.borrow();
        let description = &p.pack.metadata["pack"]["description"];
        self.updating.set(true);
        self.description
            .set_text(description.as_str().unwrap_or_else(|| {
                description
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
            }));
        self.updating.set(false);
    }

    fn reset(self: &Rc<Self>, pack: Pack, name: &str) {
        self.edit(|current| *current = pack);
        self.name.set_text(name);
        self.restore_description();
        self.rebuild(None);
    }

    fn history(self: &Rc<Self>, undo: bool) {
        if self.project.borrow_mut().history(undo) {
            self.revision.set(self.revision.get().wrapping_add(1));
            let active = self.active().filter(|p| {
                self.project.borrow().pack.files.contains_key(p)
                    || self.base.borrow().files.contains_key(p)
            });
            self.restore_description();
            self.rebuild(active);
            self.queue_save();
            self.status.set_text(if undo { "已撤销" } else { "已重做" });
        }
    }

    fn queue_save(self: &Rc<Self>) {
        if let Some(id) = self.saving.borrow_mut().take() {
            id.remove();
        }
        let me = Rc::downgrade(self);
        *self.saving.borrow_mut() = Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(750),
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
        let bytes = self.project.borrow().pack.export()?;
        save_file(&self.draft, &bytes)?;
        save_file(
            &self.draft.with_extension("name"),
            self.name.text().as_bytes(),
        )?;
        Ok(())
    }

    fn choose_pack(self: &Rc<Self>, merge: bool) {
        if self.busy.get() {
            return;
        }
        let me = self.clone();
        ui::choose(
            &self.root,
            if merge {
                "选择合并来源"
            } else {
                "打开材质包 ZIP"
            },
            None,
            &["*.zip", "*.ZIP"],
            move |path| {
                if me.busy.replace(true) {
                    return;
                }
                let name = ui::short_name(&path);
                let page = me.clone();
                let revision = me.revision.get();
                me.status.set_text("正在读取 ZIP…");
                ui::background(
                    move || Pack::open(&read_file(&path, pack::MAX_ZIP)?),
                    move |result| {
                        page.busy.set(false);
                        match result {
                            Ok(pack) if merge => page.merge_dialog(pack),
                            Ok(pack) if revision == page.revision.get() => {
                                page.reset(pack, &name);
                                page.status.set_text("材质包已打开");
                            }
                            Ok(_) => page.status.set_text("材质包已有新的编辑，请重新打开文件"),
                            Err(error) => ui::report(&page.status, Err(error)),
                        }
                    },
                );
            },
        );
    }

    fn export(self: &Rc<Self>) {
        let name = format!("{}.zip", self.name.text());
        let me = self.clone();
        ui::choose(
            &self.root,
            "导出材质包 ZIP",
            Some(&name),
            &["*.zip"],
            move |path| {
                let pack = me.project.borrow().pack.clone();
                let status = me.status.clone();
                status.set_text("正在导出材质包…");
                ui::background(
                    move || save_file(&path, &pack.export()?),
                    move |result| ui::report(&status, result.map(|_| "已导出材质包 ZIP")),
                );
            },
        );
    }

    fn change_png(self: &Rc<Self>, save: bool) {
        let Some(active) = self.active() else {
            self.status.set_text("请先选择一张贴图");
            return;
        };
        let name = Path::new(&active)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let me = self.clone();
        ui::choose(
            &self.root,
            if save {
                "导出贴图 PNG"
            } else {
                "替换贴图 PNG"
            },
            save.then_some(&name),
            &["*.png", "*.PNG"],
            move |path| {
                if me.active().as_deref() != Some(&active) {
                    return;
                }
                if save {
                    let result = pixel::encode(&me.canvas.doc.borrow().image)
                        .and_then(|bytes| save_file(&path, &bytes));
                    ui::report(&me.status, result.map(|_| "已导出贴图"));
                } else {
                    match read_file(&path, pack::MAX_FILE).and_then(|data| pixel::decode(&data)) {
                        Ok(image) => {
                            me.canvas.replace(image);
                            me.rebuild(Some(active.clone()));
                        }
                        Err(error) => ui::report(&me.status, Err(error)),
                    }
                }
            },
        );
    }

    fn add_texture(self: &Rc<Self>) {
        let me = self.clone();
        ui::prompt(
            &self.root,
            "添加贴图",
            "填写完整资源路径。可在画布上绘制，或用 PNG 替换。",
            "assets/minecraft/textures/item/example.png",
            move |path| {
                let result = (|| -> Result<()> {
                    pack::validate_asset_name(&path, pack::is_texture)?;
                    if !me.project.borrow().pack.files.contains_key(&path)
                        && !me.base.borrow().files.contains_key(&path)
                    {
                        let bytes = pixel::encode(&RgbaImage::new(16, 16))?;
                        me.edit(|p| {
                            p.files.insert(path.clone(), bytes.into());
                        });
                    }
                    me.search.set_text("");
                    me.category.set_selected(0);
                    me.rebuild(Some(path));
                    Ok(())
                })();
                ui::report(&me.status, result.map(|_| "贴图已打开"));
            },
        );
    }

    fn load_base(self: &Rc<Self>, path: PathBuf, download: bool) {
        let id = self.loading_base.get().wrapping_add(1);
        self.loading_base.set(id);
        let version = self.choice().0;
        self.status.set_text(if download {
            "正在从 Minecraft 下载原版资源…"
        } else {
            "正在读取原版材质…"
        });
        let me = self.clone();
        ui::background(
            move || {
                if path.is_dir() {
                    BaseLibrary::from_cutecube(&path)
                } else {
                    let files = if download {
                        pack::download_base(version, &path)?
                    } else {
                        pack::read_base(&path)?
                    };
                    Ok(BaseLibrary::from_jar(files))
                }
            },
            move |result| {
                if me.loading_base.get() != id {
                    return;
                }
                match result {
                    Ok(files) => {
                        let count = files.files.keys().filter(|p| pack::is_texture(p)).count();
                        *me.base.borrow_mut() = files;
                        me.rebuild(me.active());
                        me.status.set_text(&format!("已载入 {count} 张原版贴图"));
                    }
                    Err(error) => ui::report(&me.status, Err(error)),
                }
            },
        );
    }

    fn cache_path(&self) -> PathBuf {
        self.draft
            .with_file_name(format!("java-{}.jar", self.choice().0))
    }
    fn try_cached_base(self: &Rc<Self>) {
        let cached = self.cache_path();
        let version = self.choice().0;
        let cube_base = std::env::var_os("CUTECUBE_DESIGN_BASE")
            .map(PathBuf::from)
            .map(|root| root.join(format!("java-{version}")));
        let installed = minecraft_jar(version);
        if let Some(path) = cube_base
            .filter(|path| path.is_dir())
            .or_else(|| cached.is_file().then_some(cached))
            .or_else(|| installed.filter(|path| path.is_file()))
        {
            self.load_base(path, false);
        }
    }

    fn base_dialog(self: &Rc<Self>, download: bool) {
        if download {
            self.load_base(self.cache_path(), !self.cache_path().is_file());
        } else {
            let me = self.clone();
            ui::choose(
                &self.root,
                "打开 Minecraft 客户端 JAR",
                None,
                &["*.jar"],
                move |path| me.load_base(path, false),
            );
        }
    }

    fn animation(self: &Rc<Self>) {
        let Some(active) = self.active() else {
            self.status.set_text("请先选择一张贴图");
            return;
        };
        let file = format!("{active}.mcmeta");
        let data = self
            .project
            .borrow()
            .pack
            .files
            .get(&file)
            .cloned()
            .or_else(|| self.base.borrow().files.get(&file).cloned());
        let value = data
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
            .map(|json| json.to_string())
            .unwrap_or_else(|| r#"{"animation":{"frametime":2,"interpolate":false}}"#.into());
        let me = self.clone();
        ui::prompt(
            &self.root,
            "材质动画设置",
            "编辑 Minecraft .png.mcmeta。留空移除已有设置。",
            &value,
            move |text| {
                let result = (|| -> Result<()> {
                    let bytes = if text.trim().is_empty() {
                        None
                    } else {
                        let metadata: serde_json::Value = serde_json::from_str(&text)?;
                        ensure!(metadata.is_object(), "动画设置需要 JSON 对象");
                        Some(serde_json::to_vec_pretty(&metadata)?)
                    };
                    let bitmap = pixel::encode(&me.canvas.doc.borrow().image)?;
                    ensure!(me.active().as_deref() == Some(&active), "请选择原贴图");
                    me.edit(|p| {
                        p.files
                            .entry(active.clone())
                            .or_insert_with(|| bitmap.into());
                        if let Some(bytes) = bytes {
                            p.files.insert(file.clone(), bytes.into());
                        } else {
                            p.files.remove(&file);
                        }
                    });
                    Ok(())
                })();
                ui::report(&me.status, result.map(|_| "已保存动画设置"));
            },
        );
    }

    fn audio(self: &Rc<Self>) {
        let me = self.clone();
        ui::prompt(
            &self.root,
            "音效与音乐",
            "填写要替换的原版资源路径，或输入自定义 OGG 路径。",
            "assets/minecraft/sounds/",
            move |name| {
                if let Err(error) = pack::validate_asset_name(&name, pack::is_sound) {
                    ui::report(&me.status, Err(error));
                    return;
                }
                let me = me.clone();
                ui::choose(
                    &me.root,
                    "选择要替换的音频",
                    None,
                    &["*.ogg", "*.mp3", "*.wav", "*.m4a", "*.flac"],
                    {
                        let me = me.clone();
                        move |path| {
                            let page = me.clone();
                            let name = name.clone();
                            let revision = me.revision.get();
                            let ffmpeg = std::env::var_os("CUTECUBE_DESIGN_FFMPEG")
                                .map(PathBuf::from)
                                .unwrap_or_else(|| PathBuf::from("ffmpeg"));
                            me.status.set_text("正在处理音频…");
                            ui::background(
                                move || pack::sound_to_ogg(&path, &ffmpeg),
                                move |result| match result {
                                    Ok(data) if page.revision.get() == revision => {
                                        page.edit(|p| {
                                            p.files.insert(name, data.into());
                                        });
                                        page.status.set_text("已添加 OGG Vorbis 音频");
                                    }
                                    Ok(_) => {
                                        page.status.set_text("材质包已有新的编辑，请重新选择音频")
                                    }
                                    Err(error) => ui::report(&page.status, Err(error)),
                                },
                            );
                        }
                    },
                );
            },
        );
    }

    fn merge_dialog(self: &Rc<Self>, source: Pack) {
        let dialog = adw::MessageDialog::builder()
            .heading("合并材质包")
            .body("选择要导入的文件。勾选覆盖后，所选路径的目标包文件将被替换。")
            .transient_for(&ui::window(&self.root))
            .modal(true)
            .build();
        dialog.add_responses(&[("cancel", "取消"), ("merge", "合并")]);
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("merge", adw::ResponseAppearance::Suggested);
        let choices = ui::column(6);
        let overwrite = gtk::CheckButton::with_label("覆盖同路径文件");
        let dependencies = gtk::CheckButton::builder()
            .label("带上相关模型及其依赖")
            .active(true)
            .build();
        choices.append(&overwrite);
        choices.append(&dependencies);
        let rows = ui::column(4);
        let target = self.project.borrow().pack.files.clone();
        let mut checks = Vec::new();
        for path in source
            .files
            .keys()
            .filter(|p| *p != "pack.mcmeta" && !p.ends_with(".png.mcmeta"))
        {
            let conflict = target
                .get(path)
                .is_some_and(|bytes| *bytes != source.files[path]);
            let label = if conflict {
                format!("{path} 〔冲突〕")
            } else {
                path.clone()
            };
            let item = gtk::CheckButton::with_label(&label);
            item.set_tooltip_text(Some(&label));
            rows.append(&item);
            checks.push((path.clone(), item));
        }
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_width(460)
            .min_content_height(190)
            .max_content_height(250)
            .child(&rows)
            .build();
        choices.append(&scroll);
        dialog.set_extra_child(Some(&choices));
        let me = self.clone();
        dialog.connect_response(Some("merge"), move |_, _| {
            let mut selected = checks
                .iter()
                .filter(|(_, check)| check.is_active())
                .map(|(path, _)| path.clone())
                .collect::<BTreeSet<_>>();
            if selected.is_empty() {
                me.status.set_text("未选择要合并的文件");
                return;
            }
            if dependencies.is_active() {
                pack::extend_dependencies(&source.files, &mut selected);
            }
            let mut merged = me.project.borrow().pack.clone();
            merged.merge(&source, &selected, overwrite.is_active());
            match merged.export() {
                Ok(_) => {
                    me.edit(|p| *p = merged);
                    me.rebuild(me.active());
                    me.status
                        .set_text(&format!("已处理 {} 项资源 · 可整次撤销", selected.len()));
                }
                Err(error) => ui::report(&me.status, Err(error)),
            }
        });
        dialog.present();
    }

    fn preview(self: &Rc<Self>) {
        let Some(path) = self.active() else {
            self.status.set_text("请先选择一张贴图");
            return;
        };
        let image = self.canvas.doc.borrow().image.clone();
        let project = self.project.borrow();
        let base = self.base.borrow();
        let preview = crate::texture_preview::TexturePreview::new(
            &path,
            image,
            &project.pack.files,
            &base.files,
        );
        preview.present(&ui::window(&self.root));
    }

    pub fn smoke(&self) -> Result<()> {
        let bytes = pixel::encode(&RgbaImage::new(16, 16))?;
        self.project.borrow_mut().pack.files.insert(
            "assets/test/textures/item/sample.png".into(),
            Arc::from(bytes),
        );
        self.rebuild(Some("assets/test/textures/item/sample.png".into()));
        ensure!(
            self.active().is_some() && self.names.n_items() == 1,
            "材质列表没有载入"
        );
        let packed = self.project.borrow().pack.export()?;
        ensure!(
            Pack::open(&packed)?.files.len() == 2,
            "材质包导出没有保留文件"
        );
        Ok(())
    }
}

fn minecraft_jar(version: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) {
        "APPDATA"
    } else {
        "HOME"
    })?);
    let directory = if cfg!(target_os = "macos") {
        "Library/Application Support/minecraft"
    } else {
        ".minecraft"
    };
    Some(
        home.join(directory)
            .join("versions")
            .join(version)
            .join(format!("{version}.jar")),
    )
}
