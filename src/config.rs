//! The config file: where to connect and listen, and the remembered modes
//! and priority order.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::mixer::Mode;

/// The settings in `config.toml`. Every key is optional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The real server's websocket address.
    pub upstream: String,
    /// Where programs connect. Localhost unless the user opens it up.
    pub listen: SocketAddr,
    /// Program names, highest priority first.
    pub priority: Vec<String>,
    /// Each toy's mode, by toy name.
    pub modes: BTreeMap<String, Mode>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            upstream: "ws://127.0.0.1:12345".into(),
            listen: SocketAddr::from(([127, 0, 0, 1], 12346)),
            priority: vec![],
            modes: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn mode_for(&self, toy: &str) -> Option<Mode> {
        self.modes.get(toy).copied()
    }

    pub fn remember_mode(&mut self, toy: &str, mode: Mode) {
        self.modes.insert(toy.to_owned(), mode);
    }
}

/// Where the config file lives: `$XDG_CONFIG_HOME/buttplug-mixer/config.toml`
/// when that is set, non-empty and absolute, else under `$HOME/.config`.
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_config_home).or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(base.join("buttplug-mixer").join("config.toml"))
}

#[derive(Debug)]
pub enum ConfigError {
    Read(PathBuf, io::Error),
    Parse(PathBuf, Box<toml::de::Error>),
    Write(PathBuf, io::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Read(path, e) => write!(f, "cannot read {}: {e}", path.display()),
            ConfigError::Parse(path, e) => write!(f, "cannot parse {}: {e}", path.display()),
            ConfigError::Write(path, e) => write!(f, "cannot write {}: {e}", path.display()),
        }
    }
}

/// Reads the config. A missing file gives the defaults.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(ConfigError::Read(path.to_owned(), e)),
    };
    toml::from_str(&text).map_err(|e| ConfigError::Parse(path.to_owned(), Box::new(e)))
}

/// Writes the config, creating its directory, through a temporary file so a
/// failed write leaves the old file whole.
pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError> {
    let fail = |e| ConfigError::Write(path.to_owned(), e);
    let text = toml::to_string(config).expect("the config always serialises");
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir).map_err(fail)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, text).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn xdg_config_home_wins() {
        assert_eq!(
            config_path(os("/xdg"), os("/home/me")),
            Some(PathBuf::from("/xdg/buttplug-mixer/config.toml"))
        );
    }

    #[test]
    fn empty_or_relative_xdg_falls_back_to_home() {
        let expected = Some(PathBuf::from("/home/me/.config/buttplug-mixer/config.toml"));
        assert_eq!(config_path(os(""), os("/home/me")), expected);
        assert_eq!(config_path(os("rel/dir"), os("/home/me")), expected);
        assert_eq!(config_path(None, os("/home/me")), expected);
    }

    #[test]
    fn no_home_gives_none() {
        assert_eq!(config_path(None, None), None);
        assert_eq!(config_path(os(""), os("")), None);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = load(&dir.path().join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.listen, "127.0.0.1:12346".parse().unwrap());
        assert_eq!(config.upstream, "ws://127.0.0.1:12345");
        assert!(config.priority.is_empty());
        assert!(config.modes.is_empty());
    }

    #[test]
    fn round_trip_keeps_modes_and_priority() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config {
            listen: "0.0.0.0:4000".parse().unwrap(),
            priority: vec!["game".into(), "bridge".into()],
            ..Config::default()
        };
        config.remember_mode("Edge", Mode::Add);
        config.remember_mode("Nora", Mode::Latest);
        save(&path, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Edge = \"add\""), "{text}");
        assert_eq!(load(&path).unwrap(), config);
        assert_eq!(config.mode_for("Edge"), Some(Mode::Add));
        assert_eq!(config.mode_for("Other"), None);
    }

    #[test]
    fn save_creates_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/config.toml");
        save(&path, &Config::default()).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn bad_toml_is_an_error_and_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "listen = [").unwrap();
        let err = load(&path).unwrap_err();
        assert!(matches!(err, ConfigError::Parse(..)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "listen = [");
    }

    #[test]
    fn unknown_mode_name_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[modes]\nEdge = \"loudest\"\n").unwrap();
        assert!(matches!(load(&path), Err(ConfigError::Parse(..))));
    }

    #[test]
    fn unreadable_path_is_a_read_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(load(dir.path()), Err(ConfigError::Read(..))));
    }

    #[test]
    fn unwritable_path_is_a_write_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let err = save(&file.join("config.toml"), &Config::default()).unwrap_err();
        assert!(matches!(err, ConfigError::Write(..)));
        let err = save(dir.path(), &Config::default()).unwrap_err();
        assert!(matches!(err, ConfigError::Write(..)));
    }

    #[test]
    fn errors_name_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "listen = [").unwrap();
        let shown = load(&path).unwrap_err().to_string();
        assert!(shown.starts_with(&format!("cannot parse {}: ", path.display())));
        let shown = load(dir.path()).unwrap_err().to_string();
        assert!(shown.starts_with(&format!("cannot read {}: ", dir.path().display())));
        let shown = save(dir.path(), &Config::default())
            .unwrap_err()
            .to_string();
        assert!(shown.starts_with(&format!("cannot write {}: ", dir.path().display())));
    }

    #[test]
    fn partial_file_fills_in_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "priority = [\"game\"]\n").unwrap();
        let config = load(&path).unwrap();
        assert_eq!(config.priority, ["game"]);
        assert_eq!(config.listen, Config::default().listen);
    }
}
