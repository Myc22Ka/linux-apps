//! Settings and icon positions, stored as JSON in ~/.config/pixel-desktop.
use gtk::glib;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{collections::HashMap, fs, io, path::{Path, PathBuf}};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub wallpaper: bool,
    /// Empty means the bundled scene.
    pub video: String,
    pub pause_on_battery: bool,
    pub pause_when_covered: bool,
    /// Screen pixels per art pixel.
    pub scale: i32,
    /// XFCE's own icon style, restored on quit.
    pub xfce_icon_style: i32,
}

impl Default for Config {
    fn default() -> Self {
        Config { wallpaper: true, video: String::new(), pause_on_battery: true, pause_when_covered: true, scale: 4,
            xfce_icon_style: 2 }
    }
}

pub type Positions = HashMap<String, (i32, i32)>;

pub fn dir() -> PathBuf { glib::user_config_dir().join("pixel-desktop") }
fn read<T: DeserializeOwned>(p: &Path) -> Option<T> { serde_json::from_str(&fs::read_to_string(p).ok()?).ok() }
fn write<T: Serialize>(p: &Path, v: &T) -> io::Result<()> {
    fs::create_dir_all(p.parent().unwrap())?;
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(v)?)?;
    fs::rename(tmp, p)
}

pub fn load() -> Config {
    let mut c: Config = read(&dir().join("config.json")).unwrap_or_default();
    c.scale = c.scale.clamp(2, 6);
    c
}
pub fn save(c: &Config) { if let Err(e) = write(&dir().join("config.json"), c) { eprintln!("config: {e}") } }
pub fn load_positions() -> Positions {
    read(&dir().join("positions.json"))
        .or_else(|| read(&glib::user_config_dir().join("pixel-desktop.json"))) // Python prototype
        .unwrap_or_default()
}
pub fn save_positions(p: &Positions) { if let Err(e) = write(&dir().join("positions.json"), p) { eprintln!("positions: {e}") } }

pub fn read_state<T: DeserializeOwned + Default>(file: &str) -> T { read(&dir().join(file)).unwrap_or_default() }
pub fn save_state<T: Serialize>(file: &str, v: &T) { if let Err(e) = write(&dir().join(file), v) { eprintln!("{file}: {e}") } }

/// Bundled asset: next to the binary's prefix, in the source tree, or in the system directory.
pub fn asset(name: &str) -> PathBuf {
    let exe = std::env::current_exe().ok();
    let up = |n: usize, dir: &str| exe.as_ref().and_then(|e| e.ancestors().nth(n)).map(|p| p.join(dir));
    [up(2, "share/pixel-desktop"), up(3, "assets")].into_iter().flatten() // installed, or target/<profile>/
        .map(|d| d.join(name)).find(|p| p.exists())
        .unwrap_or_else(|| Path::new("/usr/share/pixel-desktop").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_fields_use_defaults() {
        let c: Config = serde_json::from_str(r#"{"scale":3,"unknown":1}"#).unwrap();
        assert_eq!(c, Config { scale: 3, ..Config::default() });
    }
}
