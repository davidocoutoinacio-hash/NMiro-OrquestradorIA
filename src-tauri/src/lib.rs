mod codeserver;
mod commands;
pub mod daemon;
mod domain;
mod evidence;
mod git;
mod github;
mod ide;
pub mod orchestrator;
mod proxy;
mod pty;
mod sandbox;
mod secrets;
mod security;
mod store;
mod supervisor;
mod vcs;
mod verification;
mod watcher;
mod workspace;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let store =
                tauri::async_runtime::block_on(store::Store::open(&data_dir.join("orq.db")))?;
            tauri::async_runtime::block_on(store.append_event(
                None,
                "system.initialized",
                serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }),
            ))?;
            app.manage(store);
            app.manage(orchestrator::OrchestrationService::default());
            app.manage(watcher::WatcherService::default());
            app.manage(proxy::ProxyService::default());
            app.manage(codeserver::CodeServerService::default());
            app.manage(codeserver::CodeServerEmbedRegistry::default());
            app.manage(vcs::VcsService::new(data_dir.join("shadow")));
            app.manage(daemon::service::DaemonService::connect_or_start(data_dir)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_system_status,
            commands::record_ui_ready,
            commands::spawn_pty,
            commands::write_pty,
            commands::record_manual_prompt,
            commands::start_execution_run,
            commands::pause_execution_run,
            commands::take_control_execution_run,
            commands::resume_execution_run,
            commands::abort_execution_run,
            commands::resize_pty,
            commands::kill_pty,
            commands::list_pty_sessions,
            commands::attach_pty,
            commands::exit_and_shutdown,
            commands::load_canvas_layout,
            commands::save_canvas_layout,
            commands::list_flows,
            commands::get_active_flow_id,
            commands::create_flow,
            commands::rename_flow,
            commands::set_active_flow_id,
            commands::export_canvas_layout,
            commands::select_workspace_directory,
            commands::import_canvas_layout,
            commands::terminate_node_sessions,
            commands::set_node_secret,
            commands::delete_node_secret,
            commands::get_step_evidence,
            commands::call_step_supervisor,
            commands::list_run_steps,
            commands::list_node_steps,
            commands::get_step_diff,
            commands::list_history_entries,
            commands::get_file_patch,
            commands::get_step_transcript,
            commands::revert_workspace_to_sha,
            commands::jail_supported,
            commands::git_init,
            commands::git_status,
            commands::git_diff,
            commands::git_log,
            commands::git_show,
            commands::git_branches,
            commands::git_current_branch,
            commands::git_create_branch,
            commands::git_checkout_branch,
            commands::git_stage,
            commands::git_commit,
            commands::git_add_remote,
            commands::git_push,
            commands::set_github_token,
            commands::delete_github_token,
            commands::github_token_configured,
            commands::github_create_repo,
            commands::github_create_pull_request,
            commands::github_list_repos,
            commands::ide_list_directory,
            commands::ide_read_file,
            commands::ide_write_file,
            commands::ide_read_file_base64,
            commands::ide_create_file,
            commands::ide_create_directory,
            commands::ide_rename,
            commands::ide_delete,
            commands::ide_copy,
            commands::codeserver_installed,
            commands::codeserver_start,
            commands::codeserver_embed_open,
            commands::codeserver_embed_bounds,
            commands::codeserver_embed_set_visible,
            commands::codeserver_embed_close,
            commands::codeserver_stop,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Orquestrador IA");
}
