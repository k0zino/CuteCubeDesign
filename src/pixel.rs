use anyhow::{Result, bail};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use std::collections::VecDeque;
use std::io::Cursor;

pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?.to_rgba8())
}

pub fn encode(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Eraser,
    Fill,
    Pick,
    Select,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn between(a: (u32, u32), b: (u32, u32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: a.0.abs_diff(b.0) + 1,
            h: a.1.abs_diff(b.1) + 1,
        }
    }

    pub fn contains(self, (x, y): (u32, u32)) -> bool {
        x >= self.x && x - self.x < self.w && y >= self.y && y - self.y < self.h
    }
}

pub struct Document {
    pub image: RgbaImage,
    pub selection: Option<Rect>,
    stroke: Option<RgbaImage>,
    undo: VecDeque<RgbaImage>,
    redo: VecDeque<RgbaImage>,
}

fn remember(history: &mut VecDeque<RgbaImage>, image: RgbaImage) {
    history.push_back(image);
    while history.len() > 64
        || history
            .iter()
            .map(|image| image.as_raw().len())
            .sum::<usize>()
            > 32 * 1024 * 1024
    {
        history.pop_front();
    }
}

impl Document {
    pub fn new(image: RgbaImage) -> Self {
        Self {
            image,
            selection: None,
            stroke: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }

    pub fn begin(&mut self) {
        if self.stroke.is_none() {
            self.stroke = Some(self.image.clone());
        }
    }

    pub fn end(&mut self) -> bool {
        if let Some(before) = self.stroke.take().filter(|before| before != &self.image) {
            remember(&mut self.undo, before);
            self.redo.clear();
            return true;
        }
        false
    }

    pub fn replace(&mut self, image: RgbaImage) {
        self.begin();
        self.image = image;
        self.selection = None;
        self.end();
    }

    pub fn undo(&mut self) -> bool {
        self.end();
        if let Some(image) = self.undo.pop_back() {
            remember(&mut self.redo, std::mem::replace(&mut self.image, image));
            self.selection = None;
            return true;
        }
        false
    }

    pub fn redo(&mut self) -> bool {
        self.end();
        if let Some(image) = self.redo.pop_back() {
            remember(&mut self.undo, std::mem::replace(&mut self.image, image));
            self.selection = None;
            return true;
        }
        false
    }

    fn allowed(&self, (x, y): (u32, u32), mask: &impl Fn((u32, u32)) -> bool) -> bool {
        x < self.image.width()
            && y < self.image.height()
            && self.selection.is_none_or(|rect| rect.contains((x, y)))
            && mask((x, y))
    }

    pub fn paint(
        &mut self,
        from: (u32, u32),
        to: (u32, u32),
        tool: Tool,
        color: Rgba<u8>,
        mask: impl Fn((u32, u32)) -> bool,
    ) {
        if !self.allowed(to, &mask) {
            return;
        }
        match tool {
            Tool::Brush | Tool::Eraser => {
                let color = if tool == Tool::Eraser {
                    Rgba([0; 4])
                } else {
                    color
                };
                let (mut x, mut y) = (from.0 as i64, from.1 as i64);
                let (end_x, end_y) = (to.0 as i64, to.1 as i64);
                let dx = (end_x - x).abs();
                let dy = -(end_y - y).abs();
                let mut error = dx + dy;
                loop {
                    let p = (x as u32, y as u32);
                    if self.allowed(p, &mask) {
                        self.image.put_pixel(p.0, p.1, color);
                    }
                    if (x, y) == (end_x, end_y) {
                        break;
                    }
                    let twice = error * 2;
                    if twice >= dy {
                        error += dy;
                        x += if x < end_x { 1 } else { -1 };
                    }
                    if twice <= dx {
                        error += dx;
                        y += if y < end_y { 1 } else { -1 };
                    }
                }
            }
            Tool::Fill => {
                let old = *self.image.get_pixel(to.0, to.1);
                if old == color {
                    return;
                }
                let mut stack = vec![to];
                self.image.put_pixel(to.0, to.1, color);
                while let Some((x, y)) = stack.pop() {
                    for p in [
                        (x.wrapping_sub(1), y),
                        (x + 1, y),
                        (x, y.wrapping_sub(1)),
                        (x, y + 1),
                    ] {
                        if self.allowed(p, &mask) && *self.image.get_pixel(p.0, p.1) == old {
                            self.image.put_pixel(p.0, p.1, color);
                            stack.push(p);
                        }
                    }
                }
            }
            Tool::Pick | Tool::Select => {}
        }
    }

    pub fn edit_selection(
        &mut self,
        rgb: Option<[u8; 3]>,
        alpha: Option<u8>,
        mask: impl Fn((u32, u32)) -> bool,
    ) -> Result<bool> {
        let Some(rect) = self.selection else {
            bail!("请先框选像素");
        };
        self.begin();
        for (x, y, pixel) in self.image.enumerate_pixels_mut() {
            if rect.contains((x, y)) && mask((x, y)) {
                if let Some(rgb) = rgb {
                    pixel.0[..3].copy_from_slice(&rgb);
                }
                if let Some(alpha) = alpha {
                    pixel.0[3] = alpha;
                }
            }
        }
        Ok(self.end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_rgba_roundtrip_and_bounded_stroke() -> Result<()> {
        let mut doc = Document::new(RgbaImage::new(4, 4));
        let color = Rgba([15, 0, 255, 63]);
        doc.selection = Some(Rect::between((1, 1), (2, 2)));
        doc.begin();
        doc.paint((1, 1), (1, 1), Tool::Fill, color, |(x, _)| x == 1);
        assert!(doc.end());
        assert_eq!(doc.image.pixels().filter(|p| **p == color).count(), 2);
        assert_eq!(decode(&encode(&doc.image)?)?, doc.image);
        assert!(doc.undo());
        assert!(doc.image.pixels().all(|p| p.0 == [0; 4]));
        assert!(doc.redo());
        Ok(())
    }
}
