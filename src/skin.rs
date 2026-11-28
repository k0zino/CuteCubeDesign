use crate::pixel::Rect;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{Rgba, RgbaImage};
use serde_json::Value;

pub fn normalize(bytes: &[u8]) -> Result<RgbaImage> {
    let input = crate::pixel::decode(bytes)?;
    let (w, h) = input.dimensions();
    ensure!(
        w >= 64 && w % 64 == 0 && (h == w || h == w / 2),
        "皮肤需要 64×32、64×64 或对应整数倍尺寸"
    );
    let step = w / 64;
    let mut output = RgbaImage::from_fn(64, 64, |x, y| {
        if y * step < h {
            *input.get_pixel(x * step, y * step)
        } else {
            Rgba([0; 4])
        }
    });
    if h == w {
        return Ok(output);
    }
    for (sx, sy, dx, dy, w, h) in [
        (4, 16, 20, 48, 4, 4),
        (8, 16, 24, 48, 4, 4),
        (8, 20, 16, 52, 4, 12),
        (4, 20, 20, 52, 4, 12),
        (0, 20, 24, 52, 4, 12),
        (12, 20, 28, 52, 4, 12),
        (44, 16, 36, 48, 4, 4),
        (48, 16, 40, 48, 4, 4),
        (48, 20, 32, 52, 4, 12),
        (44, 20, 36, 52, 4, 12),
        (40, 20, 40, 52, 4, 12),
        (52, 20, 44, 52, 4, 12),
    ] {
        for y in 0..h {
            for x in 0..w {
                output.put_pixel(
                    dx + x,
                    dy + y,
                    *input.get_pixel((sx + w - 1 - x) * step, (sy + y) * step),
                );
            }
        }
    }
    let clear_hat =
        (0..32 * step).all(|y| (32 * step..64 * step).all(|x| input.get_pixel(x, y).0[3] >= 128));
    for (x, y, p) in output.enumerate_pixels_mut() {
        if ((y >= 16 && y < 32) || (y >= 48 && (16..48).contains(&x))) || (y < 16 && x < 32) {
            p.0[3] = 255;
        } else if clear_hat && y < 32 && x >= 32 {
            p.0[3] = 0;
        }
    }
    Ok(output)
}

pub fn player(name: &str) -> Result<(RgbaImage, bool)> {
    ensure!(
        (3..=16).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "请输入 3–16 位 Minecraft Java 玩家名"
    );
    let json =
        |url: &str| -> Result<Value> { Ok(serde_json::from_slice(&crate::get(url, 128 * 1024)?)?) };
    let identity = json(&format!(
        "https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}"
    ))
    .or_else(|_| {
        json(&format!(
            "https://api.mojang.com/users/profiles/minecraft/{name}"
        ))
    })?;
    let id = identity["id"].as_str().context("找不到这个玩家")?;
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "玩家 ID 无效"
    );
    let profile = json(&format!(
        "https://sessionserver.mojang.com/session/minecraft/profile/{id}"
    ))?;
    let property = profile["properties"]
        .as_array()
        .and_then(|list| list.iter().find(|p| p["name"] == "textures"))
        .and_then(|p| p["value"].as_str())
        .context("该玩家没有公开皮肤")?;
    let payload: Value = serde_json::from_slice(&STANDARD.decode(property)?)?;
    ensure!(
        profile["id"] == id && payload["profileId"] == id,
        "返回的皮肤身份不匹配"
    );
    let texture = &payload["textures"]["SKIN"];
    let url = texture["url"].as_str().context("该玩家没有公开皮肤")?;
    let hash = url
        .strip_prefix("https://textures.minecraft.net/texture/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/texture/"))
        .context("皮肤地址不正确")?;
    ensure!(
        (32..=64).contains(&hash.len()) && hash.bytes().all(|c| c.is_ascii_hexdigit()),
        "皮肤地址不正确"
    );
    let bytes = crate::get(
        &format!("https://textures.minecraft.net/texture/{hash}"),
        2 * 1024 * 1024,
    )?;
    Ok((normalize(&bytes)?, texture["metadata"]["model"] == "slim"))
}

#[derive(Clone, Copy)]
struct Part {
    min: [f32; 3],
    max: [f32; 3],
    origin: (u32, u32),
    outer: (u32, u32),
    dims: (u32, u32, u32),
    padding: f32,
}

fn parts(slim: bool) -> [Part; 6] {
    let arm = if slim { 3 } else { 4 };
    let a = arm as f32;
    [
        Part {
            min: [-4., -16., -4.],
            max: [4., -8., 4.],
            origin: (0, 0),
            outer: (32, 0),
            dims: (8, 8, 8),
            padding: 0.5,
        },
        Part {
            min: [-4., -8., -2.],
            max: [4., 4., 2.],
            origin: (16, 16),
            outer: (16, 32),
            dims: (8, 12, 4),
            padding: 0.25,
        },
        Part {
            min: [-4. - a, -8., -2.],
            max: [-4., 4., 2.],
            origin: (40, 16),
            outer: (40, 32),
            dims: (arm, 12, 4),
            padding: 0.25,
        },
        Part {
            min: [4., -8., -2.],
            max: [4. + a, 4., 2.],
            origin: (32, 48),
            outer: (48, 48),
            dims: (arm, 12, 4),
            padding: 0.25,
        },
        Part {
            min: [-4., 4., -2.],
            max: [0., 16., 2.],
            origin: (0, 16),
            outer: (0, 32),
            dims: (4, 12, 4),
            padding: 0.25,
        },
        Part {
            min: [0., 4., -2.],
            max: [4., 16., 2.],
            origin: (16, 48),
            outer: (0, 48),
            dims: (4, 12, 4),
            padding: 0.25,
        },
    ]
}

impl Part {
    fn face(self, side: usize, outer: bool) -> Rect {
        let (x, y) = if outer { self.outer } else { self.origin };
        let (w, h, d) = self.dims;
        match side {
            0 => Rect {
                x: x + d,
                y: y + d,
                w,
                h,
            },
            1 => Rect {
                x: x + d + w,
                y: y + d,
                w: d,
                h,
            },
            2 => Rect {
                x: x + d,
                y,
                w,
                h: d,
            },
            3 => Rect {
                x,
                y: y + d,
                w: d,
                h,
            },
            4 => Rect {
                x: x + 2 * d + w,
                y: y + d,
                w,
                h,
            },
            _ => Rect {
                x: x + d + w,
                y,
                w,
                h: d,
            },
        }
    }
}

pub fn faces(slim: bool, outer: bool) -> Vec<Rect> {
    parts(slim)
        .iter()
        .flat_map(|part| (0..6).map(move |face| part.face(face, outer)))
        .collect()
}

pub fn starter(slim: bool) -> RgbaImage {
    let mut image = RgbaImage::new(64, 64);
    for (i, part) in parts(slim).iter().enumerate() {
        for side in 0..6 {
            let rect = part.face(side, false);
            for y in 0..rect.h {
                for x in 0..rect.w {
                    let color = match (i, side, x, y) {
                        (0, 0, 1 | 2 | 5 | 6, 3) => [45, 59, 84],
                        (0, 0, 3..=4, 6) => [132, 79, 61],
                        (0, 2, _, _) | (0, _, _, 0 | 1) => [103, 65, 48],
                        (0, _, _, _) => [226, 173, 142],
                        (1..=3, _, _, 0..=4) | (1, _, _, _) => [43, 164, 167],
                        (2..=3, _, _, _) => [226, 173, 142],
                        (_, _, _, 10..) => [56, 58, 76],
                        _ => [60, 78, 132],
                    };
                    image.put_pixel(
                        rect.x + x,
                        rect.y + y,
                        Rgba([color[0], color[1], color[2], 255]),
                    );
                }
            }
        }
    }
    image
}

#[derive(Clone, Copy)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub slim: bool,
    pub show_outer: bool,
    pub edit_outer: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: -0.47,
            pitch: -0.2,
            zoom: 1.,
            slim: false,
            show_outer: true,
            edit_outer: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Hit {
    depth: f32,
    uv: (u32, u32),
    side: usize,
}

impl View {
    fn orient(self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (p, c) = self.pitch.sin_cos();
        let (s, t) = self.yaw.sin_cos();
        let yy = y * c - z * p;
        let zz = y * p + z * c;
        [x * t + zz * s, yy, -x * s + zz * t]
    }

    fn hits(self, x: f32, y: f32, all: &[Part]) -> impl Iterator<Item = (Hit, bool)> + '_ {
        let origin = self.orient([x, y, 60.]);
        let ray = self.orient([0., 0., -1.]);
        all.iter().flat_map(move |part| {
            [false, true].into_iter().filter_map(move |outer| {
                if outer && !self.show_outer {
                    return None;
                }
                hit(*part, outer, origin, ray).map(|hit| (hit, outer))
            })
        })
    }

    pub fn pick(self, x: f32, y: f32) -> Option<(u32, u32)> {
        let all = parts(self.slim);
        self.hits(x, y, &all)
            .filter(|(_, outer)| *outer == self.edit_outer)
            .min_by(|(a, _), (b, _)| a.depth.total_cmp(&b.depth))
            .map(|(hit, _)| hit.uv)
    }

    pub fn render(self, image: &RgbaImage, size: u32, selection: Option<Rect>) -> RgbaImage {
        let all = parts(self.slim);
        let scale = 37. / size as f32 / self.zoom;
        RgbaImage::from_fn(size, size, |x, y| {
            let x = (x as f32 + 0.5 - size as f32 / 2.) * scale;
            let y = (y as f32 + 0.5 - size as f32 / 2.) * scale;
            let mut hits = self
                .hits(x, y, &all)
                .filter_map(|(hit, outer)| {
                    let pixel = *image.get_pixel(hit.uv.0, hit.uv.1);
                    if pixel.0[3] == 0 && (!outer || !self.edit_outer) {
                        return None;
                    }
                    Some((hit, pixel))
                })
                .collect::<smallvec::SmallVec<[_; 12]>>();
            hits.sort_unstable_by(|(a, _), (b, _)| b.depth.total_cmp(&a.depth));
            let mut rgb = [0.; 3];
            let mut alpha = 0.;
            for (hit, pixel) in hits {
                let selected = selection.is_some_and(|rect| rect.contains(hit.uv));
                let light = [1., 0.77, 1.12, 0.84, 0.83, 0.68][hit.side];
                let opacity = if pixel.0[3] == 0 {
                    0.2
                } else {
                    f32::from(pixel.0[3]) / 255.
                };
                for (channel, out) in rgb.iter_mut().enumerate() {
                    let value = if selected {
                        (f32::from(pixel.0[channel]) + [45., 178., 255.][channel]) / 2.
                    } else {
                        f32::from(pixel.0[channel])
                    };
                    *out = *out * (1. - opacity) + (value * light).min(255.) * opacity;
                }
                alpha = alpha * (1. - opacity) + opacity;
            }
            if alpha == 0. {
                return Rgba([0; 4]);
            }
            Rgba([
                (rgb[0] / alpha) as u8,
                (rgb[1] / alpha) as u8,
                (rgb[2] / alpha) as u8,
                (alpha * 255.) as u8,
            ])
        })
    }
}

fn hit(part: Part, outer: bool, origin: [f32; 3], ray: [f32; 3]) -> Option<Hit> {
    let pad = if outer { part.padding } else { 0. };
    let min = part.min.map(|v| v - pad);
    let max = part.max.map(|v| v + pad);
    let mut depth: f32 = 0.;
    let mut exit = f32::INFINITY;
    let mut side = 0;
    for axis in 0..3 {
        if ray[axis].abs() < 1e-6 {
            if !(min[axis]..=max[axis]).contains(&origin[axis]) {
                return None;
            }
            continue;
        }
        let a = (min[axis] - origin[axis]) / ray[axis];
        let b = (max[axis] - origin[axis]) / ray[axis];
        let enter = a.min(b);
        exit = exit.min(a.max(b));
        if enter > depth {
            depth = enter;
            side = if a < b {
                [3, 2, 4][axis]
            } else {
                [1, 5, 0][axis]
            };
        }
        if depth > exit {
            return None;
        }
    }
    let [x, y, z] =
        std::array::from_fn(|i| (origin[i] + ray[i] * depth - min[i]) / (max[i] - min[i]));
    let (u, v) = match side {
        0 => (x, y),
        1 => (1. - z, y),
        2 => (x, z),
        3 => (z, y),
        4 => (1. - x, y),
        _ => (x, 1. - z),
    };
    let rect = part.face(side, outer);
    Some(Hit {
        depth,
        side,
        uv: (
            rect.x + ((u * rect.w as f32) as u32).min(rect.w - 1),
            rect.y + ((v * rect.h as f32) as u32).min(rect.h - 1),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_pixels_match_minecraft_mirror() -> Result<()> {
        let legacy = RgbaImage::from_fn(64, 32, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let modern = normalize(&crate::pixel::encode(&legacy)?)?;
        assert_eq!(modern.get_pixel(23, 52).0, [4, 20, 0, 255]);
        assert_eq!(modern.get_pixel(40, 8).0[3], 0);
        assert_eq!(modern.get_pixel(44, 20).0[3], 255);
        Ok(())
    }

    #[test]
    fn uv_picking_respects_slim_arm_and_edit_layer() {
        let mut view = View {
            yaw: 0.,
            pitch: 0.,
            ..View::default()
        };
        assert_eq!(view.pick(-6.9, -7.9), Some((45, 20)));
        view.slim = true;
        assert_eq!(view.pick(-6.9, -7.9), Some((44, 20)));
        assert_eq!(view.pick(-7.7, -7.9), None);
        view.edit_outer = true;
        assert_eq!(view.pick(-6.9, -7.9), Some((44, 36)));
        assert!(
            view.render(&starter(true), 64, None)
                .pixels()
                .any(|p| p.0[3] == 255)
        );
    }
}
