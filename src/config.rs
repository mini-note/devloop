//! Global (`~/.devloop/config.json`) and project (`.devloop/config.json`)
//! configuration. A key set in the project file overrides the global file,
//! which overrides the built-in defaults in `templates/config.json`.

use crate::state::{home_dir, read_json, write_json, Mode, Project};
use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const DEFAULTS: &str = include_str!("../templates/config.json");
pub const MAX_RETRIES_LIMIT: u32 = 10;
pub const SCALAR_KEYS: [&str; 6] = [
    "enabled",
    "activation",
    "default_mode",
    "max_retries",
    "memory_enabled",
    "auto_apply_minor_improvements",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Activation {
    /// Apply DevLoop automatically to development and operations work.
    Auto,
    /// Apply only when a DevLoop skill is invoked explicitly.
    Manual,
    /// Disabled for this project.
    Off,
}

impl Activation {
    pub fn as_str(self) -> &'static str {
        match self {
            Activation::Auto => "auto",
            Activation::Manual => "manual",
            Activation::Off => "off",
        }
    }
}

/// A verification command stored as a program plus arguments; it is never
/// passed through a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory relative to the project root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
}

impl CommandSpec {
    pub fn display(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// On-disk shape: every key optional so a file only pins what it sets.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation: Option<Activation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_commands: Option<Vec<CommandSpec>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_apply_minor_improvements: Option<bool>,
}

impl ConfigFile {
    pub fn load(path: &Path) -> Result<ConfigFile> {
        if !path.is_file() {
            return Ok(ConfigFile::default());
        }
        let file: ConfigFile = read_json(path)?;
        file.validate()
            .with_context(|| format!("invalid config {}", path.display()))?;
        Ok(file)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        write_json(path, self)
    }

    fn validate(&self) -> Result<()> {
        if let Some(n) = self.max_retries {
            if n > MAX_RETRIES_LIMIT {
                bail!("max_retries must be between 0 and {MAX_RETRIES_LIMIT}");
            }
        }
        let mut names = std::collections::BTreeSet::new();
        for cmd in self.verification_commands.iter().flatten() {
            if cmd.name.trim().is_empty() || cmd.program.trim().is_empty() {
                bail!("verification commands need a non-empty name and program");
            }
            if !names.insert(cmd.name.as_str()) {
                bail!("duplicate verification command name `{}`", cmd.name);
            }
        }
        Ok(())
    }

    /// Sets a scalar key from its string form, validating through the schema.
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        if !SCALAR_KEYS.contains(&key) {
            bail!(
                "unknown or non-scalar key `{key}` (settable keys: {}; use `devloop config add-check` for verification commands)",
                SCALAR_KEYS.join(", ")
            );
        }
        let parsed = serde_json::from_str::<serde_json::Value>(value)
            .ok()
            .filter(|v| v.is_boolean() || v.is_number())
            .unwrap_or_else(|| serde_json::Value::String(value.to_string()));
        let mut json = serde_json::to_value(&*self)?;
        json.as_object_mut()
            .expect("config serializes to an object")
            .insert(key.to_string(), parsed);
        let updated: ConfigFile = serde_json::from_value(json)
            .with_context(|| format!("invalid value `{value}` for `{key}`"))?;
        updated.validate()?;
        *self = updated;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Default,
    Global,
    Project,
}

/// Effective configuration after merging project over global over defaults.
#[derive(Debug, Clone, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub activation: Activation,
    pub default_mode: Mode,
    pub max_retries: u32,
    pub verification_commands: Vec<CommandSpec>,
    pub memory_enabled: bool,
    pub auto_apply_minor_improvements: bool,
    #[serde(skip)]
    pub sources: Vec<(&'static str, Source)>,
}

pub fn global_dir() -> Result<PathBuf> {
    Ok(home_dir()?.join(".devloop"))
}

pub fn global_config_path() -> Result<PathBuf> {
    Ok(global_dir()?.join("config.json"))
}

impl Config {
    pub fn load(project: Option<&Project>) -> Result<Config> {
        let global = ConfigFile::load(&global_config_path()?)?;
        let local = match project {
            Some(p) => ConfigFile::load(&p.config_path())?,
            None => ConfigFile::default(),
        };
        Ok(Config::merge(global, local))
    }

    pub fn merge(global: ConfigFile, project: ConfigFile) -> Config {
        let defaults: ConfigFile =
            serde_json::from_str(DEFAULTS).expect("templates/config.json is a valid config");
        let mut sources = Vec::new();
        macro_rules! pick {
            ($field:ident) => {{
                let (value, source) = match (project.$field, global.$field) {
                    (Some(v), _) => (v, Source::Project),
                    (None, Some(v)) => (v, Source::Global),
                    (None, None) => (
                        defaults
                            .$field
                            .expect("templates/config.json sets every key"),
                        Source::Default,
                    ),
                };
                sources.push((stringify!($field), source));
                value
            }};
        }
        Config {
            enabled: pick!(enabled),
            activation: pick!(activation),
            default_mode: pick!(default_mode),
            max_retries: pick!(max_retries),
            verification_commands: pick!(verification_commands),
            memory_enabled: pick!(memory_enabled),
            auto_apply_minor_improvements: pick!(auto_apply_minor_improvements),
            sources,
        }
    }

    pub fn get(&self, key: &str) -> Result<serde_json::Value> {
        serde_json::to_value(self)?
            .get(key)
            .cloned()
            .with_context(|| format!("unknown config key `{key}`"))
    }

    #[cfg(test)]
    pub fn source_of(&self, key: &str) -> Source {
        self.sources
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, s)| *s)
            .unwrap_or(Source::Default)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_template_sets_every_key_and_starts_manual() {
        let cfg = Config::merge(ConfigFile::default(), ConfigFile::default());
        assert!(cfg.enabled);
        assert_eq!(cfg.activation, Activation::Manual);
        assert_eq!(cfg.default_mode, Mode::Standard);
        assert_eq!(cfg.max_retries, 3);
        assert!(cfg.verification_commands.is_empty());
        assert!(cfg.sources.iter().all(|(_, s)| *s == Source::Default));
    }

    #[test]
    fn project_overrides_global_per_key() {
        let global = ConfigFile {
            max_retries: Some(5),
            default_mode: Some(Mode::Fast),
            ..Default::default()
        };
        let project = ConfigFile {
            default_mode: Some(Mode::Strict),
            ..Default::default()
        };
        let cfg = Config::merge(global, project);
        assert_eq!(cfg.default_mode, Mode::Strict);
        assert_eq!(cfg.source_of("default_mode"), Source::Project);
        assert_eq!(cfg.max_retries, 5);
        assert_eq!(cfg.source_of("max_retries"), Source::Global);
    }

    #[test]
    fn set_rejects_unknown_keys_and_bad_values() {
        let mut file = ConfigFile::default();
        assert!(file.set("nope", "1").is_err());
        assert!(file.set("activation", "sometimes").is_err());
        assert!(file.set("max_retries", "99").is_err());
        file.set("activation", "auto").unwrap();
        file.set("max_retries", "2").unwrap();
        file.set("enabled", "false").unwrap();
        assert_eq!(file.activation, Some(Activation::Auto));
        assert_eq!(file.max_retries, Some(2));
        assert_eq!(file.enabled, Some(false));
    }
}
