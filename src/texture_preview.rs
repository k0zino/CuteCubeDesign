use crate::ui;
use adw::prelude::*;
use cutecube_design::{
    pack::{self, Files},
    pixel,
};
use gtk::{cairo, glib};
use image::RgbaImage;
use serde_json::Value;
use std::{cell::Cell, collections::BTreeMap, rc::Rc, time::Instant};

type Point = [f64; 3];

struct Face {
    quad: [Point; 4],
    texture: RgbaImage,
}

pub struct TexturePreview {
    image: RgbaImage,
    frames: Vec<(u32, u32)>,
    frame_size: (u32, u32),
    faces: Vec<Face>,
}

impl TexturePreview {
    pub fn new(path: &str, image: RgbaImage, files: &Files, base: &Files) -> Self {
        let get = |key: &str| files.get(key).or_else(|| base.get(key));
        let animation = get(&format!("{path}.mcmeta"))
            .and_then(|data| serde_json::from_slice::<Value>(data).ok())
            .and_then(|data| data.get("animation").cloned());
        let (frames, frame_size) =
            animation
                .as_ref()
                .map_or((vec![(0, 1)], image.dimensions()), |a| {
                    let (iw, ih) = image.dimensions();
                    let side = iw.min(ih);
                    let dim = |key: &str, other: &str, whole: u32| {
                        a[key]
                            .as_u64()
                            .filter(|v| *v > 0 && *v <= u64::from(whole))
                            .map(|v| v as u32)
                            .unwrap_or(if a[other].is_number() { whole } else { side })
                    };
                    let w = dim("width", "height", iw);
                    let h = dim("height", "width", ih);
                    let count = (iw / w) * (ih / h);
                    let time = a["frametime"].as_u64().unwrap_or(1).clamp(1, 72_000) as u32;
                    let frames = a["frames"].as_array().map_or_else(
                        || (0..count.min(8192)).map(|i| (i, time)).collect::<Vec<_>>(),
                        |list| {
                            list.iter()
                                .take(8192)
                                .filter_map(|entry| {
                                    let index =
                                        entry.as_u64().or_else(|| entry["index"].as_u64())?;
                                    let time = entry["time"]
                                        .as_u64()
                                        .unwrap_or(u64::from(time))
                                        .clamp(1, 72_000)
                                        as u32;
                                    (index < u64::from(count)).then_some((index as u32, time))
                                })
                                .collect()
                        },
                    );
                    (
                        if frames.is_empty() {
                            vec![(0, time)]
                        } else {
                            frames
                        },
                        (w, h),
                    )
                });
        let faces = Self::model(path, &image, files, base);
        Self {
            image,
            frames,
            frame_size,
            faces,
        }
    }

    fn model(path: &str, edited: &RgbaImage, files: &Files, base: &Files) -> Vec<Face> {
        let Some((ns, asset)) = path
            .strip_prefix("assets/")
            .and_then(|p| p.split_once("/textures/"))
        else {
            return Vec::new();
        };
        let Some(texture_id) = asset.strip_suffix(".png") else {
            return Vec::new();
        };
        let mut name = format!("{ns}:{texture_id}");
        let read = |path: &str| {
            files
                .get(path)
                .or_else(|| base.get(path))
                .and_then(|bytes| {
                    (bytes.len() <= 2 * 1024 * 1024)
                        .then(|| serde_json::from_slice::<Value>(bytes).ok())
                        .flatten()
                })
        };
        let mut block_rotation = [0.; 3];
        if let Some(block) = texture_id.strip_prefix("block/") {
            let alias = read(&format!("{path}.preview")).and_then(|entry| {
                let items = entry.as_array()?;
                let matching = items
                    .iter()
                    .find(|item| item["id"] == format!("{ns}:{block}"))
                    .or_else(|| items.iter().find(|item| item["kind"] == "block"))?;
                matching["id"].as_str().map(ToOwned::to_owned)
            });
            let qualified = alias.unwrap_or_else(|| format!("{ns}:{block}"));
            let state = pack::reference(&qualified, "blockstates").and_then(|file| read(&file));
            if let Some(state) = state {
                let selected = state["variants"]
                    .as_object()
                    .and_then(|v| v.get("").or_else(|| v.values().next()))
                    .or_else(|| {
                        state["multipart"]
                            .as_array()
                            .and_then(|items| items.first())
                            .map(|item| &item["apply"])
                    });
                if let Some(value) = selected {
                    let val = if value.is_array() { &value[0] } else { value };
                    if let Some(model) = val["model"].as_str() {
                        name = model.into();
                    }
                    block_rotation = [
                        val["x"].as_f64().unwrap_or(0.),
                        val["y"].as_f64().unwrap_or(0.),
                        0.,
                    ];
                }
            }
        }
        let mut elements = None;
        let mut textures = BTreeMap::<String, Value>::new();
        for _ in 0..32 {
            let Some(model) = pack::reference(&name, "models").and_then(|path| read(&path)) else {
                break;
            };
            if elements.is_none() {
                elements = model["elements"].as_array().cloned();
            }
            if let Some(map) = model["textures"].as_object() {
                for (key, value) in map {
                    textures.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
            let Some(parent) = model["parent"].as_str() else {
                break;
            };
            if parent == name {
                break;
            }
            name = parent.into();
        }
        let mut images = BTreeMap::<String, RgbaImage>::new();
        let mut faces = Vec::new();
        for element in elements.unwrap_or_default().iter().take(128) {
            let Some(from) = point(&element["from"]) else {
                continue;
            };
            let Some(to) = point(&element["to"]) else {
                continue;
            };
            let [l, t, b] = from;
            let [r, d, f] = to;
            for (side, quad, default_uv) in [
                (
                    "south",
                    [[l, d, f], [r, d, f], [r, t, f], [l, t, f]],
                    [l, 16. - d, r, 16. - t],
                ),
                (
                    "east",
                    [[r, d, f], [r, d, b], [r, t, b], [r, t, f]],
                    [16. - f, 16. - d, 16. - b, 16. - t],
                ),
                (
                    "north",
                    [[r, d, b], [l, d, b], [l, t, b], [r, t, b]],
                    [16. - r, 16. - d, 16. - l, 16. - t],
                ),
                (
                    "west",
                    [[l, d, b], [l, d, f], [l, t, f], [l, t, b]],
                    [b, 16. - d, f, 16. - t],
                ),
                (
                    "up",
                    [[l, d, b], [r, d, b], [r, d, f], [l, d, f]],
                    [l, b, r, f],
                ),
                (
                    "down",
                    [[l, t, f], [r, t, f], [r, t, b], [l, t, b]],
                    [l, 16. - f, r, 16. - b],
                ),
            ] {
                let info = &element["faces"][side];
                let Some(mut label) = info["texture"].as_str() else {
                    continue;
                };
                for _ in 0..32 {
                    let Some(key) = label.strip_prefix('#') else {
                        break;
                    };
                    let Some(tex) = textures
                        .get(key)
                        .and_then(|v| v.as_str().or_else(|| v["sprite"].as_str()))
                    else {
                        break;
                    };
                    label = tex;
                }
                let Some(source) = pack::reference(label, "textures") else {
                    continue;
                };
                let image = if source == path {
                    edited
                } else {
                    if images.len() >= 48 && !images.contains_key(&source) {
                        continue;
                    }
                    if !images.contains_key(&source) {
                        let Some(image) = files
                            .get(&source)
                            .or_else(|| base.get(&source))
                            .and_then(|bytes| pixel::decode(bytes).ok())
                        else {
                            continue;
                        };
                        let image = if image.width() > 256 || image.height() > 256 {
                            let scale = 256. / f64::from(image.width().max(image.height()));
                            image::imageops::resize(
                                &image,
                                (f64::from(image.width()) * scale).round().max(1.) as u32,
                                (f64::from(image.height()) * scale).round().max(1.) as u32,
                                image::imageops::FilterType::Nearest,
                            )
                        } else {
                            image
                        };
                        images.insert(source.clone(), image);
                    }
                    &images[&source]
                };
                let uv: [f64; 4] = std::array::from_fn(|i| {
                    info["uv"][i]
                        .as_f64()
                        .unwrap_or(default_uv[i])
                        .clamp(0., 16.)
                });
                let [u0, v0, u1, v1] = uv;
                let iw = image.width().min(128);
                let ih = image
                    .height()
                    .min(if image.height() > image.width() * 2 {
                        image.width()
                    } else {
                        image.height()
                    })
                    .min(128);
                let w = ((u0 - u1).abs() / 16. * f64::from(iw)).ceil().max(1.) as u32;
                let h = ((v0 - v1).abs() / 16. * f64::from(ih)).ceil().max(1.) as u32;
                let mut texture = RgbaImage::from_fn(w, h, |x, y| {
                    let u = u0 + (u1 - u0) * (f64::from(x) + 0.5) / f64::from(w);
                    let v = v0 + (v1 - v0) * (f64::from(y) + 0.5) / f64::from(h);
                    let sh = if image.height() > image.width() * 2 {
                        image.width()
                    } else {
                        image.height()
                    };
                    *image.get_pixel(
                        (u / 16. * f64::from(image.width())) as u32 % image.width(),
                        (v / 16. * f64::from(sh)) as u32 % sh,
                    )
                });
                texture = match info["rotation"].as_u64().unwrap_or(0) {
                    90 => image::imageops::rotate90(&texture),
                    180 => image::imageops::rotate180(&texture),
                    270 => image::imageops::rotate270(&texture),
                    _ => texture,
                };
                let rotation = &element["rotation"];
                let quad = quad.map(|mut p| {
                    if let (Some(origin), Some(axis)) =
                        (point(&rotation["origin"]), rotation["axis"].as_str())
                    {
                        let axis = match axis {
                            "x" => 0,
                            "y" => 1,
                            _ => 2,
                        };
                        p = rotate(p, origin, axis, rotation["angle"].as_f64().unwrap_or(0.));
                    }
                    for (axis, angle) in block_rotation.iter().enumerate() {
                        p = rotate(p, [8.; 3], axis, *angle);
                    }
                    p
                });
                faces.push(Face { quad, texture });
            }
        }
        faces
    }

    pub fn present(self, parent: &gtk::Window) {
        let root = ui::column(8);
        ui::margins(&root, 12);
        let header = ui::row(6);
        let options = if self.faces.is_empty() {
            vec!["贴图"]
        } else {
            vec!["模型", "贴图"]
        };
        let mode = gtk::DropDown::from_strings(&options);
        header.append(&mode);
        root.append(&header);
        let area = gtk::DrawingArea::builder()
            .content_width(460)
            .content_height(420)
            .hexpand(true)
            .vexpand(true)
            .build();
        area.add_css_class("canvas");
        root.append(&area);
        let window = adw::Window::builder()
            .title("材质预览")
            .default_width(500)
            .default_height(480)
            .transient_for(parent)
            .modal(true)
            .content(&root)
            .build();
        let angle = Rc::new(Cell::new([-25., -30.]));
        let anchor = Rc::new(Cell::new(angle.get()));
        let drag = gtk::GestureDrag::new();
        let a = angle.clone();
        let start = anchor.clone();
        drag.connect_drag_begin(move |_, _, _| start.set(a.get()));
        let a = angle.clone();
        let drawing = area.clone();
        drag.connect_drag_update(move |_, x, y| {
            let [pitch, yaw] = anchor.get();
            a.set([(pitch + y).clamp(-85., 85.), yaw + x]);
            drawing.queue_draw();
        });
        area.add_controller(drag);
        let drawing = area.clone();
        mode.connect_selected_notify(move |_| drawing.queue_draw());
        let animated = self.frames.len() > 1;
        let start = Instant::now();
        area.set_draw_func(move |_, ctx, w, h| {
            if mode.selected() == 0 && !self.faces.is_empty() {
                self.draw_model(ctx, w, h, angle.get());
            } else {
                let (fw, fh) = self.frame_size;
                let total: u64 = self.frames.iter().map(|&(_, ticks)| u64::from(ticks)).sum();
                let mut play = start.elapsed().as_millis() as u64 / 50 % total;
                let frame = self
                    .frames
                    .iter()
                    .find(|&&(_, ticks)| {
                        if play < u64::from(ticks) {
                            true
                        } else {
                            play -= u64::from(ticks);
                            false
                        }
                    })
                    .map(|&(frame, _)| frame)
                    .unwrap_or(0);
                let columns = self.image.width() / fw;
                let image = image::imageops::crop_imm(
                    &self.image,
                    (frame % columns) * fw,
                    (frame / columns) * fh,
                    fw,
                    fh,
                )
                .to_image();
                let scale = ((f64::from(w) - 28.) / f64::from(fw))
                    .min((f64::from(h) - 28.) / f64::from(fh))
                    .max(0.01);
                let x = (f64::from(w) - f64::from(fw) * scale) / 2.;
                let y = (f64::from(h) - f64::from(fh) * scale) / 2.;
                ui::checker(ctx, x, y, f64::from(fw) * scale, f64::from(fh) * scale, 12.);
                ui::paint_image(ctx, &image, x, y, scale);
            }
        });
        if animated {
            let weak = area.downgrade();
            glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
                if let Some(area) = weak.upgrade().filter(|a| a.is_mapped()) {
                    area.queue_draw();
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
        window.present();
    }

    fn draw_model(&self, ctx: &cairo::Context, w: i32, h: i32, [pitch, yaw]: [f64; 2]) {
        let scale = f64::from(w.min(h)) / 29.;
        let mut faces = self
            .faces
            .iter()
            .map(|face| {
                let points = face.quad.map(|p| {
                    let [x, y, z] = rotate(rotate(p, [8.; 3], 1, yaw), [8.; 3], 0, pitch);
                    [
                        f64::from(w) / 2. + (x - 8.) * scale,
                        f64::from(h) / 2. - (y - 8.) * scale,
                        z,
                    ]
                });
                let depth = points.iter().map(|p| p[2]).sum::<f64>();
                (face, points, depth)
            })
            .collect::<Vec<_>>();
        faces.sort_unstable_by(|a, b| a.2.total_cmp(&b.2));
        for (face, [a, b, _, d], _) in faces {
            let fw = f64::from(face.texture.width());
            let fh = f64::from(face.texture.height());
            let matrix = cairo::Matrix::new(
                (b[0] - a[0]) / fw,
                (b[1] - a[1]) / fw,
                (d[0] - a[0]) / fh,
                (d[1] - a[1]) / fh,
                a[0],
                a[1],
            );
            if ((b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0])).abs() < 0.001 {
                continue;
            }
            let _ = ctx.save();
            ctx.transform(matrix);
            ctx.rectangle(0., 0., fw, fh);
            ctx.clip();
            ui::paint_image(ctx, &face.texture, 0., 0., 1.);
            let _ = ctx.restore();
        }
    }
}

fn point(value: &Value) -> Option<Point> {
    let v = value.as_array()?;
    let [x, y, z] = [
        v.first()?.as_f64()?,
        v.get(1)?.as_f64()?,
        v.get(2)?.as_f64()?,
    ];
    Some([x, y, z].map(|v| v.clamp(-64., 64.)))
}

fn rotate(mut point: Point, center: Point, axis: usize, angle: f64) -> Point {
    let (s, c) = angle.to_radians().sin_cos();
    let a = (axis + 1) % 3;
    let b = (axis + 2) % 3;
    let x = point[a] - center[a];
    let y = point[b] - center[b];
    point[a] = center[a] + x * c - y * s;
    point[b] = center[b] + x * s + y * c;
    point
}
