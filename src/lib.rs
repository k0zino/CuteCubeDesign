pub mod pack;
pub mod pixel;
pub mod skin;

use anyhow::{Result, bail};
use std::io::{Read, Write};
use std::path::Path;

pub fn limited(reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        bail!("文件超过大小限制");
    }
    Ok(bytes)
}

pub fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    limited(std::fs::File::open(path)?, limit)
}

pub fn save_file(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(std::time::Duration::from_secs(30))
        .build();
    Ok(limited(agent.get(url).call()?.into_reader(), limit)?)
}
