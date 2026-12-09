use crate::config::ImageConfig;
use chrono::Local;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub enum PasteContent {
    Text(String),
    ImageMarkdown { markdown: String, rel_path: String },
}

pub struct SystemClipboard {
    inner: Option<arboard::Clipboard>,
}

impl SystemClipboard {
    pub fn new() -> Self {
        let inner = arboard::Clipboard::new().ok();
        Self { inner }
    }

    pub fn set_text(&mut self, text: &str) {
        if let Some(cb) = &mut self.inner
            && cb.set_text(text.to_string()).is_ok()
        {
            return;
        }
        // Fallback for Wayland environments where wlr-data-control isn't exposed (e.g. older GNOME)
        #[cfg(target_os = "linux")]
        {
            if let Ok(mut child) = Command::new("wl-copy")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
            }
        }
    }

    pub fn get_text(&mut self) -> Option<String> {
        if let Some(cb) = &mut self.inner
            && let Ok(text) = cb.get_text()
            && !text.is_empty()
        {
            return Some(text);
        }
        #[cfg(target_os = "linux")]
        {
            if let Ok(out) = Command::new("wl-paste").arg("--no-newline").output()
                && out.status.success()
                && !out.stdout.is_empty()
            {
                return Some(String::from_utf8_lossy(&out.stdout).into_owned());
            }
        }
        None
    }

    pub fn paste(
        &mut self,
        notes_file: &Path,
        img_cfg: &ImageConfig,
    ) -> Result<PasteContent, String> {
        // 1. Prefer native arboard text first.
        if let Some(cb) = &mut self.inner {
            if let Ok(text) = cb.get_text()
                && !text.is_empty()
            {
                return Ok(PasteContent::Text(text));
            }
            // 2. Try native arboard RGBA image -> encode PNG.
            if let Ok(img) = cb.get_image()
                && img.width > 0
                && img.height > 0
            {
                let (rel_path, full_path) = next_image_path(notes_file, img_cfg)?;
                write_rgba_png(&full_path, img.width as u32, img.height as u32, &img.bytes)
                    .map_err(|e| format!("Failed to save pasted image: {e}"))?;
                let markdown = format!("![]({rel_path})");
                return Ok(PasteContent::ImageMarkdown { markdown, rel_path });
            }
        }

        // 3. Optional Wayland wl-paste fallback if arboard had no data-control access.
        #[cfg(target_os = "linux")]
        {
            if let Some(content) = try_wl_paste(notes_file, img_cfg)? {
                return Ok(content);
            }
        }

        Err("Clipboard is empty or unavailable".to_string())
    }
}

#[cfg(target_os = "linux")]
fn try_wl_paste(
    notes_file: &Path,
    img_cfg: &ImageConfig,
) -> Result<Option<PasteContent>, String> {
    let types_out = match Command::new("wl-paste").arg("--list-types").output() {
        Ok(out) if out.status.success() => out,
        _ => return Ok(None),
    };
    let types = String::from_utf8_lossy(&types_out.stdout);
    let has_text = types
        .lines()
        .any(|t| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING");
    let has_png = types.lines().any(|t| t.trim() == "image/png");

    if has_text
        && let Ok(out) = Command::new("wl-paste").arg("--no-newline").output()
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if !text.is_empty() {
            return Ok(Some(PasteContent::Text(text)));
        }
    }

    if has_png
        && let Ok(out) = Command::new("wl-paste")
            .args(["--type", "image/png"])
            .output()
        && out.status.success()
        && !out.stdout.is_empty()
    {
        let (rel_path, full_path) = next_image_path(notes_file, img_cfg)?;
        fs::write(&full_path, &out.stdout)
            .map_err(|e| format!("Failed to save PNG image: {e}"))?;
        let markdown = format!("![]({rel_path})");
        return Ok(Some(PasteContent::ImageMarkdown { markdown, rel_path }));
    }

    Ok(None)
}

pub fn next_image_path(
    notes_file: &Path,
    img_cfg: &ImageConfig,
) -> Result<(String, PathBuf), String> {
    let notes_dir = notes_file.parent().unwrap_or_else(|| Path::new("."));
    let assets_rel = img_cfg.assets_dir.trim().trim_matches('/');
    let target_dir = if assets_rel.is_empty() {
        notes_dir.to_path_buf()
    } else {
        notes_dir.join(assets_rel)
    };
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed to create assets dir {}: {e}", target_dir.display()))?;

    let base_name = Local::now().format(&img_cfg.filename_format).to_string();
    let (stem, ext) = match base_name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (base_name, ".png".to_string()),
    };

    let mut suffix = 0usize;
    loop {
        let fname = if suffix == 0 {
            format!("{stem}{ext}")
        } else {
            format!("{stem}-{suffix}{ext}")
        };
        let full = target_dir.join(&fname);
        if !full.exists() {
            let rel = if assets_rel.is_empty() {
                fname
            } else {
                format!("{assets_rel}/{fname}")
            };
            return Ok((rel, full));
        }
        suffix += 1;
    }
}

pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn encodes_valid_png_and_generates_collision_free_asset_paths() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agdelt_img_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let notes = dir.join("00-scratch.md");

        let cfg = ImageConfig {
            assets_dir: "assets".to_string(),
            filename_format: "fixed.png".to_string(),
            ..ImageConfig::default()
        };

        let (rel1, full1) = next_image_path(&notes, &cfg).unwrap();
        assert_eq!(rel1, "assets/fixed.png");
        // Write a 2x2 RGBA PNG
        let rgba = [255u8; 2 * 2 * 4];
        write_rgba_png(&full1, 2, 2, &rgba).unwrap();
        let bytes = fs::read(&full1).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");

        let (rel2, _full2) = next_image_path(&notes, &cfg).unwrap();
        assert_eq!(rel2, "assets/fixed-1.png");

        let _ = fs::remove_dir_all(&dir);
    }
}
