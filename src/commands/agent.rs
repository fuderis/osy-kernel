//! `osy agent list` and `osy agent new`: shows the running agents; scaffolds a new agent
//! from the template embedded in the binary (`crates/agent`).

use crate::prelude::*;

use heck::ToPascalCase;
use include_dir::{Dir, include_dir};
use osy_share::StatusData;
use rigging::{Stylize, widgets::Print};
use tokio::{fs, process::Command};

// Agent template files.
static AGENT_TEMPLATE: Dir = include_dir!("$CARGO_MANIFEST_DIR/crates/agent");

/// API: Handles agent list command.
pub async fn handle_agent_list() -> Result<()> {
    let port = str!(Config::get().server.port);
    let client = Client::tcp();

    Print::h1("Receiving agents list:")
        .margin_bottom(1)
        .render()
        .await?;

    let response = client
        .get(&format!("http://127.0.0.1:{port}/status"))
        .send()
        .await
        .map_err(|e| format!("Failed to reach server: {e}"))?;

    if !response.status().is_success() {
        let err_msg = response
            .text()
            .await
            .unwrap_or_else(|_| str!("Failed to read error body"));
        return Err(format!("Server returned error: {err_msg}").into());
    }

    let data: StatusData = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse response: {e}"))?;

    if data.agents_list.is_empty() {
        Print::info("No agents loaded.").render().await?;
        return Ok(());
    }

    for agent in data.agents_list {
        let mut block = Print::h2(
            format!("{} agent", agent.name.to_pascal_case())
                .bold()
                .to_string(),
        )
        .field("Name", agent.name.trim())
        .field("Description", agent.description.trim())
        .field("Version", &agent.version)
        .field("Socket Path", agent.sock_path.display().to_string());

        if !agent.skills.is_empty() {
            block = block.field("Skills", "");
            for skill in agent.skills.values() {
                block = block.tree_item(format!(
                    "{} — {}",
                    skill.name.as_str().bold(),
                    skill.description
                ));
            }
        } else {
            block = block.field("Skills", "None");
        }

        block.margin_bottom(1).render().await?;
    }

    Ok(())
}

/// API: Handles new agent creation from embedded template.
pub async fn handle_agent_new(name: String, descr: Option<String>) -> Result<()> {
    Print::h1("Creating new agent:").render().await?;

    let clean_name = name.trim_start_matches("osy-");
    let cargo_name = format!("osy-{clean_name}");

    let target_dir = if is_osy_root().await {
        path!("./agents/{clean_name}")
    } else {
        path!(clean_name)
    };

    let process = async {
        // extracting embedded template files into target directory
        Print::info(format!(
            "Extracting template into {}...",
            target_dir.display()
        ))
        .margin_left(1)
        .render()
        .await?;

        std::fs::create_dir_all(&target_dir)
            .map_err(|e| format!("Failed to create destination directory: {e}"))?;

        AGENT_TEMPLATE
            .extract(&target_dir)
            .map_err(|e| format!("Failed to extract agent template: {e}"))?;

        // processing README.md placeholders if it exists
        let readme_path = target_dir.join("README.md");
        if readme_path.exists() {
            if let Ok(readme_content) = fs::read_to_string(&readme_path).await {
                let capitalized_name = {
                    let mut c = clean_name.chars();
                    match c.next() {
                        None => String::new(),
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    }
                };
                let lower_name = clean_name.to_lowercase();

                let updated_readme = readme_content
                    .replace("AGENT_NAME", &capitalized_name)
                    .replace("agent_name", &lower_name);

                let _ = fs::write(&readme_path, updated_readme).await;
            }
        }

        // init new .git index
        Print::info("Initializing new git repository...")
            .margin_left(1)
            .render()
            .await?;

        let output = Command::new("git")
            .arg("init")
            .current_dir(&target_dir)
            .output()
            .await
            .map_err(|e| format!("Failed to execute git init: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git init failed: {}", stderr.trim()).into());
        }

        // editing cargo configuration with prefixed package name
        Print::info("Updating Cargo configuration...")
            .margin_left(1)
            .render()
            .await?;

        let cargo_path = target_dir.join("Cargo.toml");
        let content = fs::read_to_string(&cargo_path)
            .await
            .map_err(|e| format!("Failed to read Cargo.toml: {e}"))?;

        let mut lines: Vec<String> = content.lines().map(String::from).collect();
        let mut in_package_section = false;
        let mut descr_updated = false;

        for line in lines.iter_mut() {
            let trimmed = line.trim();

            if trimmed.starts_with('[') {
                in_package_section = trimmed == "[package]";
                continue;
            }

            if in_package_section {
                if trimmed.starts_with("name ") || trimmed.starts_with("name=") {
                    *line = format!("name = \"{cargo_name}\"");
                } else if let Some(ref description) = descr {
                    if trimmed.starts_with("description ") || trimmed.starts_with("description=") {
                        *line = format!("description = \"{description}\"");
                        descr_updated = true;
                    }
                }
            }
        }

        if let Some(ref description) = descr {
            if !descr_updated {
                if let Some(pkg_idx) = lines.iter().position(|l| l.trim() == "[package]") {
                    lines.insert(pkg_idx + 1, format!("description = \"{description}\""));
                }
            }
        }

        let new_content = lines.join("\n") + "\n";
        fs::write(&cargo_path, new_content)
            .await
            .map_err(|e| format!("Failed to update Cargo.toml: {e}"))?;

        Print::success("Ready!").margin_left(1).render().await?;

        Ok::<_, DynError>(())
    };

    match process.await {
        Ok(()) => {
            Print::success(format!(
                "Created agent {} (package: {cargo_name}).",
                target_dir.display()
            ))
            .margin_top(1)
            .render()
            .await?;
            Ok(())
        }
        Err(e) => Err(Error::Titled("Failed to create agent".into(), e.into()).into()),
    }
}

/// Checks whether the current working directory is the `osy` root workspace/crate
/// (`Cargo.toml` has `name = "osy"` under `[package]`).
async fn is_osy_root() -> bool {
    let Ok(content) = fs::read_to_string("Cargo.toml").await else {
        return false;
    };

    let mut in_package = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            // if you’ve moved on from the [package] section,
            // there’s no point in looking any further
            if in_package {
                break;
            }
            in_package = trimmed == "[package]";
            continue;
        }

        if in_package && (trimmed.starts_with("name ") || trimmed.starts_with("name=")) {
            if let Some((_, raw_val)) = trimmed.split_once('=') {
                let pkg_name = raw_val.trim().trim_matches('"').trim_matches('\'');
                return pkg_name == "osy";
            }
        }
    }

    false
}
