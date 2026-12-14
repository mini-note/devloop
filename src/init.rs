//! `devloop init`: creates `.devloop/` for a project and proposes
//! verification commands from the build files that are actually present.
//! Existing config, memory, improvements and runs are always preserved.

use crate::config::{Activation, CommandSpec, ConfigFile};
use crate::install::{sync_activation, Scope};
use crate::state::{lock_dir, write_atomic, Mode, Project};
use anyhow::{bail, Result};
use std::fs;
use std::path::Path;

const MEMORY_TEMPLATE: &str = "# Project Memory\n\n\
<!-- Reusable project knowledge. Mark each item confirmed or assumed and cite a file, task id or check. No secrets. -->\n\n\
## Architecture\n\n## Domain Rules\n\n## Development Conventions\n\n## Decisions\n\n## Pitfalls\n\n## Testing\n\n## Operations\n";

const IMPROVEMENTS_TEMPLATE: &str = "# Improvements\n\n\
<!-- One entry per improvement:\n\
## <title> (<task id>)\n\
- Problem:\n- Cause:\n- Improvement:\n- Expected effect:\n- Status: applied | deferred | proposed\n-->\n";

const GITIGNORE: &str = "# Local task runs and logs stay out of git; config, memory and improvements are shared.\nruns/\nlock\n";

#[derive(Debug, Default)]
pub struct Detection {
    pub stacks: Vec<&'static str>,
    pub commands: Vec<CommandSpec>,
}

fn cmd(name: &str, program: &str, args: &[&str]) -> CommandSpec {
    CommandSpec {
        name: name.to_string(),
        program: program.to_string(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: None,
        timeout_secs: None,
    }
}

/// Detects the stack from well-known build files at the project root. Only
/// commands the build files themselves declare or imply are proposed; for an
/// unknown stack the user registers commands with `devloop config add-check`.
pub fn detect(root: &Path) -> Detection {
    let has = |name: &str| root.join(name).exists();
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap_or_default();
    let mut d = Detection::default();

    if has("Cargo.toml") {
        d.stacks.push("rust");
        d.commands.push(cmd("test", "cargo", &["test"]));
    }
    if has("package.json") {
        d.stacks.push("javascript/typescript");
        let manager = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lockb") || has("bun.lock") {
            "bun"
        } else {
            "npm"
        };
        let package: serde_json::Value =
            serde_json::from_str(&read("package.json")).unwrap_or_default();
        for script in ["test", "lint", "typecheck", "build"] {
            let body = package["scripts"][script].as_str().unwrap_or_default();
            // `npm init` writes a placeholder test script that always fails.
            if !body.is_empty() && !body.contains("no test specified") {
                d.commands.push(cmd(script, manager, &["run", script]));
            }
        }
    }
    if has("go.mod") {
        d.stacks.push("go");
        d.commands.push(cmd("vet", "go", &["vet", "./..."]));
        d.commands.push(cmd("test", "go", &["test", "./..."]));
    }
    if has("pubspec.yaml") {
        let flutter = read("pubspec.yaml").contains("sdk: flutter");
        d.stacks.push(if flutter { "flutter" } else { "dart" });
        let tool = if flutter { "flutter" } else { "dart" };
        d.commands.push(cmd("analyze", tool, &["analyze"]));
        if has("test") {
            d.commands.push(cmd("test", tool, &["test"]));
        }
    }
    if has("build.gradle") || has("build.gradle.kts") {
        d.stacks.push("java/kotlin (gradle)");
        let gradle = if has("gradlew") {
            "./gradlew"
        } else {
            "gradle"
        };
        d.commands.push(cmd("test", gradle, &["test"]));
    } else if has("pom.xml") {
        d.stacks.push("java/kotlin (maven)");
        let maven = if has("mvnw") { "./mvnw" } else { "mvn" };
        d.commands.push(cmd("test", maven, &["-q", "test"]));
    }
    if has("pyproject.toml") || has("setup.py") || has("requirements.txt") {
        d.stacks.push("python");
        let uses_pytest =
            has("pytest.ini") || has("conftest.py") || read("pyproject.toml").contains("pytest");
        if uses_pytest {
            d.commands.push(if has("uv.lock") {
                cmd("test", "uv", &["run", "pytest"])
            } else if has("poetry.lock") {
                cmd("test", "poetry", &["run", "pytest"])
            } else {
                cmd("test", "python3", &["-m", "pytest"])
            });
        }
    }
    // Recognized, but with no command that can be assumed safely.
    if has("project.godot") {
        d.stacks.push("game (godot)");
    }
    if has("ProjectSettings/ProjectVersion.txt") {
        d.stacks.push("game (unity)");
    }
    let has_ext = |ext: &str| {
        fs::read_dir(root).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == ext))
        })
    };
    if has_ext("uproject") {
        d.stacks.push("game (unreal)");
    }
    if has_ext("tf") {
        d.stacks.push("infrastructure (terraform)");
    }
    if has("Chart.yaml") || has("kustomization.yaml") {
        d.stacks.push("infrastructure (kubernetes)");
    }
    if has("Dockerfile") || has("docker-compose.yml") || has("compose.yaml") {
        d.stacks.push("infrastructure (docker)");
    }
    d
}

fn create_if_missing(path: &Path, contents: &str) -> Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    write_atomic(path, contents.as_bytes())?;
    Ok(true)
}

pub fn init(project: &Project, mode: Option<Mode>, activation: Option<Activation>) -> Result<()> {
    if project.is_home() {
        bail!(
            "refusing to use the home directory as a project: ~/.devloop holds the global config. \
             Run `devloop init` inside a project directory"
        );
    }
    // Serialize with other config writers.
    let _lock = lock_dir(&project.dir())?;
    let fresh = !project.is_initialized();
    let detection = detect(&project.root);
    println!("Project root: {}", project.root.display());
    println!(
        "Git: {}",
        if project.is_git() {
            "worktree detected"
        } else {
            "not a git repository (fingerprints use a plain directory walk)"
        }
    );
    println!(
        "Stack: {}",
        if detection.stacks.is_empty() {
            "not recognized".to_string()
        } else {
            detection.stacks.join(", ")
        }
    );
    let instructions: Vec<&str> = [
        "CLAUDE.md",
        "AGENTS.md",
        "GEMINI.md",
        ".claude/rules",
        ".agents/rules",
    ]
    .into_iter()
    .filter(|name| project.root.join(name).exists())
    .collect();
    println!(
        "Project instructions: {}",
        if instructions.is_empty() {
            "none found".to_string()
        } else {
            instructions.join(", ")
        }
    );

    let mut file = ConfigFile::load(&project.config_path())?;
    let mut changed = fresh;
    if fresh && !detection.commands.is_empty() {
        // Only project-specific keys are written, so global settings still
        // apply to the rest; an empty list would mask globally defined checks.
        file.verification_commands = Some(detection.commands.clone());
    }
    if mode.is_some() && file.default_mode != mode {
        file.default_mode = mode;
        changed = true;
    }
    if activation.is_some() && file.activation != activation {
        file.activation = activation;
        changed = true;
    }
    if let Some(activation) = file.activation {
        // Dry run: an instruction file that cannot be edited must fail the
        // init before the setting is saved.
        sync_activation(Scope::Project, project, activation, false)?;
    }
    if changed {
        file.save(&project.config_path())?;
    }
    println!(
        "\n{} .devloop/config.json",
        match (fresh, changed) {
            (true, _) => "[CREATE]",
            (false, true) => "[UPDATE]",
            (false, false) => "[KEEP]  ",
        }
    );
    for (path, template, name) in [
        (project.memory_path(), MEMORY_TEMPLATE, "memory.md"),
        (
            project.improvements_path(),
            IMPROVEMENTS_TEMPLATE,
            "improvements.md",
        ),
        (project.dir().join(".gitignore"), GITIGNORE, ".gitignore"),
    ] {
        let created = create_if_missing(&path, template)?;
        println!(
            "{} .devloop/{name}",
            if created { "[CREATE]" } else { "[KEEP]  " }
        );
    }

    let configured = file.verification_commands.unwrap_or_default();
    if configured.is_empty() {
        println!(
            "\nNo verification commands are configured. Register the project's real commands:\n  \
             devloop config add-check <name> -- <program> <args>"
        );
    } else {
        println!(
            "\nVerification commands{}:",
            if fresh {
                " (detected from build files — review before relying on them)"
            } else {
                ""
            }
        );
        for c in &configured {
            println!("  {:<10} {}", c.name, c.display());
        }
    }
    if let Some(activation) = file.activation {
        for line in sync_activation(Scope::Project, project, activation, true)? {
            println!("{line}");
        }
    }
    println!(
        "\nGit: .devloop/.gitignore keeps runs/ and the lock local; commit config.json, memory.md and improvements.md to share them."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_only_what_build_files_declare() {
        let dir = tempfile::tempdir().unwrap();
        assert!(detect(dir.path()).commands.is_empty());

        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"test":"vitest run","build":"tsc","start":"node ."}}"#,
        )
        .unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();
        let d = detect(dir.path());
        assert_eq!(d.stacks, ["javascript/typescript"]);
        let shown: Vec<String> = d.commands.iter().map(CommandSpec::display).collect();
        assert_eq!(shown, ["pnpm run test", "pnpm run build"]);
    }

    #[test]
    fn placeholder_npm_test_script_is_not_proposed() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#,
        )
        .unwrap();
        assert!(detect(dir.path()).commands.is_empty());
    }
}
