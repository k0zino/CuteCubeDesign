use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::Arc;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const MAX_ZIP: u64 = 64 * 1024 * 1024;
pub const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_COUNT: usize = 10_000;
pub const VERSIONS: [(&str, (u8, u8)); 3] =
    [("1.21.11", (75, 0)), ("26.2", (88, 0)), ("26.3", (97, 1))];
pub type Files = BTreeMap<String, Arc<[u8]>>;

#[derive(Clone)]
pub struct Pack {
    pub files: Files,
    pub metadata: Value,
}

pub fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path
            .chars()
            .any(|ch| ch == ':' || ch == '\\' || ch.is_control())
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".." | "__proto__"))
}

pub fn is_texture(path: &str) -> bool {
    path.strip_prefix("assets/")
        .and_then(|p| p.split_once('/'))
        .is_some_and(|(_, p)| p.starts_with("textures/") && p.ends_with(".png"))
}

pub fn is_sound(path: &str) -> bool {
    path.strip_prefix("assets/")
        .and_then(|p| p.split_once('/'))
        .is_some_and(|(_, p)| p.starts_with("sounds/") && p.ends_with(".ogg"))
}

fn zip_count(bytes: &[u8]) -> Result<usize> {
    let end = bytes.len().checked_sub(22).context("ZIP 文件过短")?;
    let footer = (bytes.len().saturating_sub(65_557)..=end)
        .rev()
        .find_map(|at| {
            let bytes = &bytes[at..];
            (bytes.starts_with(b"PK\x05\x06")
                && u16::from_le_bytes([bytes[20], bytes[21]]) as usize == bytes.len() - 22)
                .then_some(bytes)
        })
        .context("找不到 ZIP 目录")?;
    let count = u16::from_le_bytes([footer[10], footer[11]]) as usize;
    ensure!(
        footer[4..8] == [0; 4] && footer[8..10] == footer[10..12],
        "不支持分卷 ZIP"
    );
    ensure!((1..=MAX_COUNT).contains(&count), "ZIP 文件数量超出限制");
    Ok(count)
}

fn parse_metadata(bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() <= 1024 * 1024, "pack.mcmeta 过大");
    let metadata: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?;
    ensure!(metadata["pack"].is_object(), "pack.mcmeta 缺少 pack 配置");
    Ok(metadata)
}

impl Pack {
    pub fn new(format: (u8, u8)) -> Self {
        let version = if format.1 == 0 {
            json!(format.0)
        } else {
            json!(format)
        };
        Self {
            files: BTreeMap::new(),
            metadata: json!({"pack":{"description":"由 CuteCube Assets 制作的材质包","min_format":version,"max_format":version}}),
        }
    }

    pub fn open(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() as u64 <= MAX_ZIP, "材质包 ZIP 最多 64 MB");
        let declared = zip_count(bytes)?;
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        ensure!(archive.len() == declared, "材质包包含重复路径");
        ensure!(
            !archive.is_empty()
                && archive.len() <= MAX_COUNT
                && archive.len() == archive.file_names().count(),
            "ZIP 文件数量错误或路径重复"
        );
        let mut files = BTreeMap::new();
        let mut total = 0;
        for index in 0..archive.len() {
            let entry = archive.by_index(index)?;
            let name = entry.name().trim_end_matches('/').to_owned();
            ensure!(
                safe_path(&name) && !entry.is_symlink(),
                "不安全的 ZIP 路径 {name}"
            );
            ensure!(
                matches!(
                    entry.compression(),
                    CompressionMethod::Stored | CompressionMethod::Deflated
                ),
                "不支持的 ZIP 压缩方式"
            );
            if entry.is_dir() {
                continue;
            }
            let length = entry.size();
            total += length.min(MAX_FILE + 1);
            ensure!(length <= MAX_FILE && total <= MAX_TOTAL, "材质包解压后过大");
            let data = crate::limited(entry, length)?;
            ensure!(
                data.len() as u64 == length
                    && files.insert(name, Arc::<[u8]>::from(data)).is_none(),
                "ZIP 文件损坏或路径重复"
            );
        }
        if !files.contains_key("pack.mcmeta") {
            let mut roots = files
                .keys()
                .filter_map(|key| key.strip_suffix("/pack.mcmeta"));
            let root = format!("{}/", roots.next().context("找不到 pack.mcmeta")?);
            ensure!(roots.next().is_none(), "ZIP 内含多个材质包");
            files = files
                .into_iter()
                .filter_map(|(name, bytes)| Some((name.strip_prefix(&root)?.to_owned(), bytes)))
                .collect();
        }
        let metadata = parse_metadata(&files["pack.mcmeta"])?;
        Ok(Self { files, metadata })
    }

    pub fn export(&self) -> Result<Vec<u8>> {
        let mut files = self.files.clone();
        let original = files
            .get("pack.mcmeta")
            .and_then(|bytes| parse_metadata(bytes).ok());
        if original.as_ref() != Some(&self.metadata) {
            let mut data = serde_json::to_vec_pretty(&self.metadata)?;
            data.push(b'\n');
            files.insert("pack.mcmeta".into(), data.into());
        }
        ensure!(
            files.len() <= MAX_COUNT
                && files.values().map(|file| file.len() as u64).sum::<u64>() <= MAX_TOTAL,
            "材质包文件总量过大"
        );
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(6));
        for (name, bytes) in files {
            ensure!(
                safe_path(&name) && bytes.len() as u64 <= MAX_FILE,
                "文件路径或大小无效 {name}"
            );
            archive.start_file(name, options)?;
            archive.write_all(&bytes)?;
        }
        let bytes = archive.finish()?.into_inner();
        ensure!(bytes.len() as u64 <= MAX_ZIP, "导出的 ZIP 超过 64 MB");
        Ok(bytes)
    }

    pub fn merge(&mut self, other: &Self, selected: &BTreeSet<String>, overwrite: bool) {
        for path in selected {
            if path == "pack.mcmeta"
                || (!overwrite
                    && self.files.get(path).is_some_and(|current| {
                        other
                            .files
                            .get(path)
                            .is_some_and(|incoming| incoming != current)
                    }))
            {
                continue;
            }
            for name in [path.clone(), format!("{path}.mcmeta")] {
                if let Some(bytes) = other.files.get(&name) {
                    if overwrite || !self.files.contains_key(&name) {
                        self.files.insert(name, bytes.clone());
                    }
                } else if overwrite
                    && name != *path
                    && is_texture(path)
                    && other.files.contains_key(path)
                {
                    self.files.remove(&name);
                }
            }
        }
    }
}

pub fn validate_asset_name(path: &str, check: fn(&str) -> bool) -> Result<()> {
    ensure!(
        safe_path(path)
            && check(path)
            && path
                .bytes()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || b"/._-".contains(&ch)),
        "请输入合法的小写 Minecraft 资源路径"
    );
    Ok(())
}

pub fn read_base(path: &Path) -> Result<Files> {
    let mut jar = ZipArchive::new(std::fs::File::open(path)?)?;
    ensure!(jar.len() <= 100_000, "客户端 JAR 文件过多");
    let mut files = Files::new();
    let mut total = 0;
    for index in 0..jar.len() {
        let file = jar.by_index(index)?;
        let name = file.name().to_owned();
        let resource = name.starts_with("assets/minecraft/")
            && (is_texture(&name)
                || name.ends_with(".png.mcmeta")
                || name.starts_with("assets/minecraft/models/")
                || name.starts_with("assets/minecraft/blockstates/"));
        if !resource || !safe_path(&name) || file.is_dir() || file.is_symlink() {
            continue;
        }
        let length = file.size();
        total += length.min(MAX_FILE + 1);
        ensure!(
            length <= MAX_FILE && total <= MAX_TOTAL,
            "客户端 JAR 资源过大"
        );
        let data = crate::limited(file, length)?;
        ensure!(data.len() as u64 == length, "客户端 JAR 资源不完整");
        files.insert(name, data.into());
    }
    ensure!(
        files.keys().any(|name| is_texture(name)),
        "JAR 中没有 Minecraft 原版贴图"
    );
    Ok(files)
}

pub fn download_base(version: &str, destination: &Path) -> Result<Files> {
    ensure!(
        VERSIONS.iter().any(|(id, _)| *id == version),
        "不支持的 Minecraft 版本"
    );
    let manifest: Value = serde_json::from_slice(&crate::get(
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        2 * 1024 * 1024,
    )?)?;
    let entry = manifest["versions"]
        .as_array()
        .and_then(|entries| entries.iter().find(|e| e["id"] == version))
        .context("找不到 Minecraft 版本")?;
    let info = verified_download(entry, "piston-meta.mojang.com", 2 * 1024 * 1024)?;
    let info: Value = serde_json::from_slice(&info)?;
    let client = verified_download(
        &info["downloads"]["client"],
        "piston-data.mojang.com",
        128 * 1024 * 1024,
    )?;
    let mut temp = tempfile::NamedTempFile::new_in(destination.parent().context("缺少缓存目录")?)?;
    temp.write_all(&client)?;
    let files = read_base(temp.path())?;
    temp.persist(destination)?;
    Ok(files)
}

fn verified_download(info: &Value, domain: &str, limit: u64) -> Result<Vec<u8>> {
    let url = info["url"].as_str().context("清单缺少下载地址")?;
    let hash = info["sha1"].as_str().context("清单缺少 SHA-1")?;
    ensure!(
        url.starts_with(&format!("https://{domain}/")),
        "Minecraft 下载地址无效"
    );
    let data = crate::get(url, limit)?;
    ensure!(
        format!("{:x}", Sha1::digest(&data)) == hash
            && info["size"]
                .as_u64()
                .is_none_or(|size| size == data.len() as u64),
        "Minecraft 下载文件校验失败"
    );
    Ok(data)
}

pub fn sound_to_ogg(path: &Path, ffmpeg: &Path) -> Result<Vec<u8>> {
    let input = crate::read_file(path, MAX_FILE)?;
    if input.starts_with(b"OggS") && input.get(28..35) == Some(b"\x01vorbis") {
        return Ok(input);
    }
    if !ffmpeg.is_absolute() && ffmpeg != Path::new("ffmpeg") {
        bail!("FFmpeg 路径无效");
    }
    let temp = tempfile::tempdir()?;
    let output = temp.path().join("sound.ogg");
    let result = std::process::Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-c:a",
            "libvorbis",
            "-q:a",
            "5",
            "-fs",
            "33554432",
        ])
        .arg(&output)
        .output()
        .context("需要 FFmpeg 来转换音频")?;
    ensure!(result.status.success(), "音频转换失败");
    crate::read_file(&output, MAX_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_roundtrip_preserves_unknown_entries_and_format() -> Result<()> {
        let mut pack = Pack::new((97, 1));
        pack.files.insert(
            "assets/例/textures/item/foo.png".into(),
            Arc::from([7, 8, 9]),
        );
        pack.files
            .insert("assets/test/sounds/foo.ogg".into(), Arc::from([1, 2, 3]));
        let reopened = Pack::open(&pack.export()?)?;
        assert_eq!(reopened.metadata["pack"]["min_format"], json!([97, 1]));
        for (key, bytes) in pack.files {
            assert_eq!(reopened.files[&key], bytes);
        }
        assert!(!safe_path("../pack.mcmeta"));
        assert!(!safe_path("prefix//pack.mcmeta"));
        Ok(())
    }

    #[test]
    fn selected_static_texture_drops_stale_animation_only_on_overwrite() {
        let mut target = Pack::new((88, 0));
        let mut source = target.clone();
        let name = "assets/minecraft/textures/item/test.png";
        let meta = format!("{name}.mcmeta");
        target.files.insert(name.into(), Arc::from([1]));
        target.files.insert(meta.clone(), Arc::from([2]));
        source.files.insert(name.into(), Arc::from([3]));
        target.merge(&source, &BTreeSet::from([name.into()]), false);
        assert_eq!(&*target.files[name], &[1]);
        assert!(target.files.contains_key(&meta));
        target.merge(&source, &BTreeSet::from([name.into()]), true);
        assert_eq!(&*target.files[name], &[3]);
        assert!(!target.files.contains_key(&meta));
    }
}

pub fn reference(value: &str, kind: &str) -> Option<String> {
    if value.starts_with('#') {
        return None;
    }
    let (namespace, name) = value.split_once(':').unwrap_or(("minecraft", value));
    let ext = if kind == "textures" { "png" } else { "json" };
    let path = format!("assets/{namespace}/{kind}/{name}.{ext}");
    (safe_path(&path)
        && namespace
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || b"_.-".contains(&ch)))
    .then_some(path)
}

pub fn extend_dependencies(files: &Files, selected: &mut BTreeSet<String>) {
    use std::collections::VecDeque;
    let mut dependencies = BTreeMap::<String, BTreeSet<String>>::new();
    let mut reverse = BTreeMap::<String, Vec<String>>::new();
    for (path, bytes) in files {
        let Some((_, tail)) = path
            .strip_prefix("assets/")
            .and_then(|path| path.split_once('/'))
        else {
            continue;
        };
        let Some((kind, _)) = tail.split_once('/') else {
            continue;
        };
        if !matches!(kind, "models" | "blockstates" | "items" | "particles")
            || !tail.ends_with(".json")
            || bytes.len() > 2 * 1024 * 1024
        {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
            continue;
        };
        let mut refs = BTreeSet::new();
        let mut collect = |value: &Value, kind| {
            if let Some(path) = value.as_str().and_then(|value| reference(value, kind)) {
                refs.insert(path);
            }
        };
        collect(&value["parent"], "models");
        if let Some(textures) = value["textures"].as_object() {
            for tex in textures.values() {
                collect(
                    if tex.is_object() { &tex["sprite"] } else { tex },
                    "textures",
                );
            }
        }
        let mut nodes = vec![&value];
        while let Some(node) = nodes.pop() {
            if let Some(fields) = node.as_object() {
                collect(&node["model"], "models");
                if node["type"]
                    .as_str()
                    .is_some_and(|ty| ty.ends_with(":special"))
                {
                    collect(&node["base"], "models");
                }
                nodes.extend(fields.values().filter(|v| v.is_object() || v.is_array()));
            } else if let Some(items) = node.as_array() {
                nodes.extend(items);
            }
        }
        if kind == "particles" {
            for texture in value["textures"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let (ns, name) = texture.split_once(':').unwrap_or(("minecraft", texture));
                if let Some(path) = reference(&format!("{ns}:particle/{name}"), "textures") {
                    refs.insert(path);
                }
            }
        }
        for tag in &refs {
            reverse.entry(tag.clone()).or_default().push(path.clone());
        }
        dependencies.insert(path.clone(), refs);
    }
    let mut consumers: VecDeque<_> = selected.iter().cloned().collect();
    while let Some(path) = consumers.pop_front() {
        for reference in reverse.get(&path).into_iter().flatten() {
            if selected.insert(reference.clone()) {
                consumers.push_back(reference.clone());
            }
        }
    }
    let mut children: VecDeque<_> = selected.iter().cloned().collect();
    while let Some(path) = children.pop_front() {
        for dep in dependencies.get(&path).into_iter().flatten() {
            if files.contains_key(dep) && selected.insert(dep.clone()) {
                children.push_back(dep.clone());
            }
        }
    }
}

pub struct BaseLibrary {
    pub files: Files,
    pub names: BTreeMap<String, String>,
}

impl BaseLibrary {
    pub fn from_jar(files: Files) -> Self {
        Self {
            files,
            names: BTreeMap::new(),
        }
    }

    pub fn from_cutecube(directory: &Path) -> Result<Self> {
        let index: Value = serde_json::from_slice(&crate::read_file(
            &directory.join("index.json"),
            4 * 1024 * 1024,
        )?)?;
        let textures = index["textures"].as_array().context("原版贴图清单不完整")?;
        ensure!(textures.len() <= MAX_COUNT, "原版贴图清单过大");
        let mut base = Self::from_jar(Files::new());
        let mut total = 0;
        for texture in textures {
            let Some(path) = texture["path"]
                .as_str()
                .filter(|p| is_texture(p) && safe_path(p))
            else {
                continue;
            };
            let data = crate::read_file(&directory.join(path), MAX_FILE)?;
            total += data.len() as u64;
            ensure!(total <= MAX_TOTAL, "原版贴图过大");
            base.files.insert(path.into(), data.into());
            if let Some(name) = texture["name"].as_str() {
                base.names.insert(path.to_owned(), name.to_owned());
            }
            if let Some(metadata) = texture["metadata"]
                .as_str()
                .filter(|m| *m == format!("{path}.mcmeta"))
            {
                let data = crate::read_file(&directory.join(metadata), 1024 * 1024)?;
                total += data.len() as u64;
                ensure!(total <= MAX_TOTAL, "原版贴图过大");
                base.files.insert(metadata.into(), data.into());
            }
        }
        let preview: Value = serde_json::from_slice(&crate::read_file(
            &directory.join("previews.json"),
            16 * 1024 * 1024,
        )?)?;
        for kind in ["models", "blockstates"] {
            if let Some(entries) = preview[kind].as_object() {
                for (id, entry) in entries {
                    if let Some(path) = reference(id, kind) {
                        base.files.insert(path, serde_json::to_vec(entry)?.into());
                    }
                }
            }
        }
        if let Some(index) = preview["index"].as_object() {
            for (path, value) in index {
                if is_texture(path) && safe_path(path) {
                    base.files
                        .insert(format!("{path}.preview"), serde_json::to_vec(value)?.into());
                }
            }
        }
        Ok(base)
    }
}
