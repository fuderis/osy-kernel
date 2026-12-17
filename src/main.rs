// Copyright (C) 2026 Bulat Sh. (fuderis) <synapdrake@ya.ru>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <https://www.gnu.org/licenses/>.

//! The `osy` binary: the CLI command table and the kernel server routes (`serve`).
//! Loads `config.toml` and `guard.toml` on start.

use osy::{commands, config::*, handlers, manager::Manager, prelude::*};
use pearce::Server;

use rigging::{CommandContext, Commands, pkg_meta, widgets::Print};

#[tokio::main]
async fn main() -> Result<()> {
    use commands as cmds;

    // init config & the script guard rules (`guard.toml` next to `config.toml`)
    Config::init(path!("$config$/config.toml")).await?;
    GuardRules::init(path!("$config$/guard.toml")).await?;

    // handle arguments
    if let Err(e) =
        Commands::new()
            .meta(pkg_meta!())
            .hide_cmd("serve", "Serve the kernel server (internal).", serve)
            .cmd(
                "run",
                "Runs the kernel server in the background.",
                |_| async move { cmds::handle_server_start().await },
            )
            //    SERVER
            .group("server", "Kernel server management commands.")
            .cmd(
                "server status",
                "Check the status of kernel server.",
                |_| async move { cmds::handle_server_status().await },
            )
            .cmd(
                "server start",
                "Start the kernel server in the background.",
                |_| async move { cmds::handle_server_start().await },
            )
            .cmd(
                "server stop -f|--force=false",
                "Stop the server by killing the port process.",
                |ctx| async move { cmds::handle_server_stop(ctx.get("force")?).await },
            )
            .cmd(
                "server restart -f|--force=false",
                "Restart the ecosystem (stop -> start).",
                |ctx| async move { cmds::handle_server_restart(ctx.get("force")?).await },
            )
            //    AGENTS
            .cmd(
                "agent list",
                "Shows launched agents list.",
                |_| async move { cmds::handle_agent_list().await },
            )
            .cmd(
                "agent new {name} {descr..}",
                "Creates a new agent from template.",
                |ctx| async move {
                    cmds::handle_agent_new(ctx.get("name")?, ctx.get_opt("descr")?).await
                },
            )
            //    HEALTH
            .cmd(
                "status",
                "Check the status of all ecosystem components.",
                |_| async move { cmds::handle_health_status().await },
            )
            .cmd(
                "refresh",
                "Refresh the server settings & agents list.",
                |_| async move { cmds::handle_health_refresh().await },
            )
            .cmd(
                "config",
                "Open settings.toml in the default system editor.",
                |_| async move { cmds::handle_health_config().await },
            )
            //    CHAT
            .cmd(
                "chat -u|--uid=1 --sid= -s|--skill=",
                "Enter interactive chat mode.",
                |ctx| async move {
                    cmds::handle_chat(ctx.get("uid")?, ctx.get_opt("sid")?, ctx.get_opt("skill")?)
                        .await
                },
            )
            .cmd(
                "chat new -u|--uid=1 -s|--skill=",
                "Create a new session.",
                |ctx| async move {
                    cmds::handle_new_chat(ctx.get("uid")?, ctx.get_opt("sid")?).await
                },
            )
            .cmd(
                "chat remove -u|--uid=1 --sid=",
                "Remove an user session.",
                |ctx| async move {
                    cmds::handle_chat_remove(ctx.get("uid")?, ctx.get_opt("sid")?).await
                },
            )
            //    FACTS
            .cmd(
                "facts eval {file} -u|--uid=1 -d|--debug=false",
                "Measures fact search quality on a JSONL file of {\"query\", \"expect\"} cases.",
                |ctx| async move {
                    cmds::handle_facts_eval(ctx.get("file")?, ctx.get("uid")?, ctx.get("debug")?)
                        .await
                },
            )
            //    TRACING
            .cmd(
                "trace -u|--uid= -a|--agent= -n|--only-new=true",
                "Trace live ecosystem log files dynamically.",
                |ctx| async move {
                    cmds::handle_trace(ctx.get_opt::<u64>("uid")?, ctx.get_opt("agent")?, ctx.get("only-new")?).await
                },
            )
            //    SKILLS
            .cmd(
                "{alias} {payload..}",
                "Executes agent tool (`skill.tool`) or tool `alias` directly.",
                |ctx| async move {
                    let alias = ctx.get::<String>("alias")?;
                    let payload: Vec<String> = ctx
                        .get_list("payload")
                        .map(|l| l.to_vec())
                        .unwrap_or_default();

                    if let Some((skill, tool)) = alias.split_once('.') {
                        if skill.is_empty() || tool.is_empty() {
                            return Err(format!(
                                "Invalid tool reference '{}': expected '<skill>.<tool>'",
                                alias
                            )
                            .into());
                        }
                        cmds::handle_tool_call(skill, tool, &payload).await
                    } else {
                        cmds::handle_tool_alias(alias, payload).await
                    }
                },
            )
            .run()
            .await
    {
        Print::error(e.to_string()).render().await?;
    }

    Ok(())
}

/// API: Handles server launching (inline).
async fn serve(_: CommandContext) -> Result<()> {
    use handlers as hands;

    // init logger & agents management
    Logger::init(path!("$state$/logs"), 1000).await?;
    Manager::init().await?;

    // start server
    Server::new()
        //      HEALTH
        .get("/ping", hands::handle_ping)
        .get("/status", hands::handle_status)
        .get("/refresh", hands::handle_refresh)
        .get("/options", hands::handle_options)
        //      USERS
        .post("/users/{uid}/sessions", hands::handle_user_sessions_list)
        .post("/users/{uid}/facts/list", hands::handle_user_facts_list)
        .post("/users/{uid}/facts/set", hands::handle_user_facts_set)
        .post("/users/{uid}/facts/remove", hands::handle_user_facts_remove)
        .post("/users/{uid}/facts/clear", hands::handle_user_facts_clear)
        .post("/users/{uid}/facts/search", hands::handle_user_facts_search)
        .post("/users/{uid}/facts/probe", hands::handle_user_facts_probe)
        .post(
            "/users/{uid}/facts/reindex",
            hands::handle_user_facts_reindex,
        )
        .post("/users/{uid}/prompt/get", hands::handle_user_prompt_get)
        .post("/users/{uid}/prompt/set", hands::handle_user_prompt_set)
        //      SESSIONS
        .post("/sessions/{sid}/metadata", hands::handle_session_metadata)
        .post("/sessions/{sid}/init", hands::handle_session_init)
        .post("/sessions/{sid}/finish", hands::handle_session_finish)
        .post("/sessions/{sid}/rename", hands::handle_session_rename)
        .post("/sessions/{sid}/clear", hands::handle_session_clear)
        .post("/sessions/{sid}/compact", hands::handle_session_compact)
        .post("/sessions/{sid}/remove", hands::handle_session_remove)
        .post("/sessions/{sid}/clone", hands::handle_session_clone)
        .post("/sessions/{sid}/rules/get", hands::handle_session_rules_get)
        .post("/sessions/{sid}/rules/set", hands::handle_session_rules_set)
        .post(
            "/sessions/{sid}/notes/list",
            hands::handle_session_notes_list,
        )
        .post(
            "/sessions/{sid}/notes/remove",
            hands::handle_session_notes_remove,
        )
        .post("/sessions/{sid}/notes/pin", hands::handle_session_notes_pin)
        .post(
            "/sessions/{sid}/notes/unpin",
            hands::handle_session_notes_unpin,
        )
        .post(
            "/sessions/{sid}/notes/clear",
            hands::handle_session_notes_clear,
        )
        //      QUERIES
        .post("/sessions/{sid}/query", hands::handle_user_query)
        .post(
            "/sessions/{sid}/skills/{skill}/query",
            hands::handle_skill_query,
        )
        .post(
            "/sessions/{sid}/skills/{skill}/call/{tool}",
            hands::handle_tool_call,
        )
        .callback(true)
        .run(Config::get().server.port)
        .await?;

    Ok(())
}
