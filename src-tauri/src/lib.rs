//! AIgraph — think out loud, get a map back.
//!
//! Pipeline, and the invariant each stage holds:
//!
//! ```text
//! chat/      the user's conversation, provably unsteered  (chat purity)
//! session/   boundary detection and archiving             (nothing is lost)
//! extract/   transcript -> proposed ideas -> verified      (no unverified quote)
//! reconcile/ new idea, or a change to an existing one?     (under-merge, never over-merge)
//! embed/     local vectors for shortlisting and layout     (never leaves the machine)
//! store/     SQLite, plus markdown you own                 (no lock-in)
//! ```

pub mod book;
pub mod chat;
pub mod commands;
pub mod compose;
pub mod downloads;
pub mod embed;
pub mod export;
pub mod extract;
pub mod hierarchy;
pub mod intake;
pub mod journal;
pub mod llm;
pub mod mcp;
pub mod notes;
pub mod reconcile;
pub mod secrets;
pub mod session;
pub mod settings;
pub mod spell;
pub mod store;
pub mod stt;
pub mod tts;
pub mod writer;

/// Move a previous installation's data across, once.
///
/// The app was called Idea Graph, which put its database under a different
/// identifier and under a different filename. Renaming without this would leave
/// every existing user staring at an empty map with their thinking still on
/// disk under a name they have no reason to know.
///
/// Only ever a move into an empty directory: if there is anything here already
/// then this install is the one in use, and the old copy is left alone rather
/// than merged over the top of it.
fn carry_over_old_data(data_dir: &std::path::Path) {
    if data_dir.join("aigraph.db").exists() {
        return;
    }
    let Some(old) = data_dir.parent().map(|p| p.join("dev.ideagraph.app")) else {
        return;
    };
    if !old.join("idea-graph.db").exists() {
        return;
    }

    if let Err(e) = std::fs::create_dir_all(data_dir) {
        tracing::warn!(error = %e, "could not prepare the data directory");
        return;
    }
    // Copied rather than moved. If this goes wrong halfway the old install is
    // still whole, and someone can go back to it.
    for (from, to) in [
        (old.join("idea-graph.db"), data_dir.join("aigraph.db")),
        (old.join("settings.json"), data_dir.join("settings.json")),
    ] {
        if from.exists() {
            if let Err(e) = std::fs::copy(&from, &to) {
                tracing::warn!(error = %e, file = %from.display(), "could not carry over");
            }
        }
    }
    for dir in ["transcripts", "models", "llm", "embeddings"] {
        let (from, to) = (old.join(dir), data_dir.join(dir));
        if from.is_dir() && !to.exists() {
            // Several gigabytes of weights live in here, so it is a rename
            // where that works and nothing at all where it does not — a model
            // is downloadable again, a transcript is not.
            if let Err(e) = std::fs::rename(&from, &to) {
                tracing::warn!(error = %e, dir, "could not carry over");
            }
        }
    }
    tracing::info!(from = %old.display(), "carried over data from the previous name");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "aigraph_lib=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            mcp::mcp_info,
            commands::use_no_model,
            commands::select_provider,
            commands::send_message,
            commands::transcript,
            commands::active_provider,
            commands::end_session,
            commands::record_chat_mode,
            commands::session_idle,
            commands::list_sessions,
            commands::session_turns,
            commands::extract_session,
            commands::ideas,
            commands::diagnostics,
            commands::extract_now,
            commands::extraction_progress,
            commands::stop_digest,
            commands::extraction_trouble,
            commands::wire_log,
            commands::pending_sessions,
            commands::archived_sessions,
            commands::archived_ideas,
            commands::source_view,
            commands::speech_model_status,
            commands::download_speech_model,
            commands::list_downloads,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::start_dictation,
            commands::stop_dictation,
            commands::dictation_active,
            commands::close_app,
            commands::revert_revision,
            commands::graph,
            commands::conversation_view,
            commands::idea_view,
            commands::reextract_session,
            commands::continue_session,
            commands::install_llama_server,
            commands::setup_cuda,
            commands::runtime_status,
            commands::reset_runtime,
            commands::voice_status,
            commands::voice_list,
            commands::install_voice,
            commands::speak,
            commands::stop_speech,
            commands::warm_voice,
            commands::delete_session,
            commands::list_trash,
            commands::restore_trash_item,
            commands::purge_trash_item,
            commands::empty_trash,
            commands::embedded_status,
            commands::set_engine_flavour,
            commands::download_embedded_model,
            commands::start_embedded,
            commands::stop_embedded,
            commands::search_models,
            commands::model_files,
            commands::download_model_file,
            commands::folders,
            commands::export_book,
            commands::book_project,
            commands::book_save,
            commands::book_outline,
            commands::book_write_chapter,
            commands::book_check,
            commands::book_export,
            commands::compose_load,
            commands::compose_selectable,
            commands::idea_threads,
            commands::compose_select,
            commands::compose_clear,
            commands::compose_send,
            commands::ask_load,
            commands::ask_clear,
            commands::ask_send,
            commands::openrouter_credits,
            commands::stop_generation,
            commands::save_text,
            commands::save_document,
            commands::compose_save_output,
            commands::make_outputs,
            commands::make_output,
            commands::update_make_output,
            commands::delete_make_output,
            commands::set_make_output_archived,
            commands::compose_revise_output,
            commands::clear_output_thread,
            commands::reset_presets,
            commands::write_preset_prompt,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::merge_folders,
            commands::folder_merges,
            commands::unmerge_folders,
            commands::current_folder,
            commands::set_current_folder,
            commands::foreign_recall_folders,
            commands::move_session,
            commands::rename_session,
            commands::helper_send,
            commands::helper_warm,
            commands::helper_suggest,
            commands::trial_model,
            commands::rename_idea,
            commands::rename_tag,
            commands::set_session_archived,
            commands::set_session_category,
            commands::category_kinds,
            commands::set_category_meta,
            commands::rename_category,
            commands::delete_category,
            commands::reset_default_categories,
            commands::suggest_category_meta,
            commands::mark_session_opened,
            commands::delete_turn,
            commands::rewind_conversation,
            commands::set_forks,
            commands::detect_local,
            commands::live_forks,
            commands::answer_turn,
            commands::delete_idea,
            commands::resolve_relation,
            commands::list_review,
            commands::decide_review,
            commands::list_merges,
            commands::undo_merge,
            commands::engine_sweep,
            commands::edit_idea,
            commands::get_settings,
            commands::save_settings,
            commands::active_models,
            commands::choose_model,
            commands::transcripts_dir,
            commands::set_transcripts_dir,
            commands::reextract_all,
            commands::key_status,
            commands::set_anthropic_key,
            commands::clear_anthropic_key,
            commands::set_openrouter_key,
            commands::clear_openrouter_key,
            commands::test_model,
            commands::openrouter_catalog,
            commands::openrouter_endpoints,
            commands::openrouter_measure,
            commands::export_composed,
            commands::preview_import,
            commands::list_claude_imports,
            commands::import_claude_conversation,
            commands::import_conversation,
            commands::learn_document,
            commands::list_obsidian_notes,
            commands::import_obsidian_note,
            commands::scan_import,
            commands::import_paths,
            commands::export_everything,
            commands::unresolve_relation,
            commands::explain_contradiction,
            commands::deepen_contradiction,
            commands::amend_idea,
            commands::definitions,
            commands::save_draft,
            commands::load_draft,
            commands::recovered_session,
            commands::startup_crash,
            commands::remove_definition,
            commands::set_definition_archived,
            commands::archived_definitions,
            commands::edit_definition,
            commands::list_notes,
            commands::get_note,
            commands::create_note,
            commands::save_note,
            commands::archive_note,
            commands::rename_note,
            commands::note_auto_title,
            commands::move_note,
            commands::delete_note,
            commands::pin_note,
            commands::tag_note,
            commands::map_notes,
            commands::map_note,
            commands::note_ai,
            commands::note_suggest_prompts,
            commands::note_probe,
            commands::note_styles,
            commands::note_edits,
            commands::note_edit_other,
            commands::note_simplify,
            commands::note_instruct,
            commands::note_instruct_para,
            commands::note_polish,
            commands::add_note_version,
            commands::list_note_versions,
            commands::add_note_comment,
            commands::list_note_comments,
            commands::delete_note_comment,
            commands::rate_note,
            commands::rate_notes,
            commands::coin_terms,
            commands::accept_term,
            commands::set_chat_notes,
            commands::chat_notes,
            commands::note_conversations,
            commands::file_conversation,
            commands::show_conversation_page,
            commands::create_main_idea,
            commands::link_ideas,
            commands::unlink_ideas,
            commands::suggest_main_ideas,
            commands::rate_ideas,
            commands::rate_idea,
            spell::spell_suggest,
        ])
        .setup(|app| {
            use tauri::Manager;

            let data_dir = app.path().app_data_dir()?;
            carry_over_old_data(&data_dir);
            secrets::init(&data_dir);
            let state = commands::AppState::new(
                &data_dir.join("aigraph.db"),
                data_dir.join("transcripts"),
            )?;

            // Did the last run get to close properly? If not, remember that
            // and where every conversation is kept, so the window can say so
            // — in the app, where it belongs, rather than as an OS dialog.
            let crashed = journal::mark_running(&data_dir);

            // Anything said before the app last stopped without filing it — a
            // crash, a kill, a power cut, a rebuild — is filed now, before
            // anything else can touch it.
            tauri::async_runtime::block_on(commands::recover_live(&state));

            if crashed {
                let folder = journal::conversations_dir(&data_dir);
                let _ = std::fs::create_dir_all(&folder);
                state.note_crash(folder.display().to_string());
            }

            app.manage(state);

            // Downloads run on blocking threads that know nothing of the
            // window; this is how the list they keep reaches it.
            let downloads_to = app.handle().clone();
            downloads::set_notifier(move |items| {
                use tauri::Emitter;
                let _ = downloads_to.emit(downloads::EVENT, items);
            });

            // Built here rather than by the config (`"create": false`) for one
            // switch the config has no field for: without it the webview will
            // not let the editor's own Paste read the clipboard. After
            // `manage`, so nothing the page calls can arrive before the state.
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .ok_or("no main window in the config")?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                .enable_clipboard_access()
                .build()?;

            // So the first right-click on a misspelling answers at once.
            spell::warm();

            // A session that ends because the user wandered off still has to be
            // archived. Without this, walking away from a good ramble loses it.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    ticker.tick().await;
                    let state = handle.state::<commands::AppState>();
                    if !commands::is_session_idle(&state).await {
                        continue;
                    }
                    match commands::end_session_inner(&state, session::EndReason::Idle, false).await
                    {
                        Ok(Some(archived)) => {
                            tracing::info!(session = archived.session_id, "archived idle session");
                            let _ = tauri::Emitter::emit(&handle, "session:archived", archived);
                            commands::notes_after_filing(&handle);
                        }
                        Ok(None) => {}
                        Err(e) => tracing::error!(error = %e, "failed to archive idle session"),
                    }
                    // Reading it back is the person's call, made from the
                    // waiting-to-be-read page — an idle archive only files it.
                }
            });

            // An agent connected over MCP can ask to be the model; the request
            // is a file, so it lands whether or not the app was open.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(2));
                loop {
                    ticker.tick().await;
                    let state = handle.state::<commands::AppState>();
                    commands::adopt_requested_model(&handle, &state).await;
                }
            });

            // Anything left unextracted from a previous run is requeued so it
            // is not lost, but reading does not begin on its own: the note's
            // session waits under "waiting to be read" until asked for. Sessions
            // interrupted mid-extraction are still marked `extracting` and
            // would be skipped by the queue forever, so requeue those first.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<commands::AppState>();
                match state.requeue_interrupted().await {
                    Ok(n) if n > 0 => tracing::info!(count = n, "requeued interrupted extractions"),
                    Ok(_) => {}
                    Err(e) => tracing::error!(error = %e, "could not requeue extractions"),
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building AIgraph")
        .run(|app, event| {
            // Only a real, finished exit clears the marker; a crash never
            // gets here, which is how the next launch knows.
            if let tauri::RunEvent::Exit = event {
                use tauri::Manager;
                if let Ok(dir) = app.path().app_data_dir() {
                    journal::mark_stopped(&dir);
                }
                // Notes nothing was written in go with the window, an open one
                // included. This is the last event, after a refused exit would
                // have stopped it, so no note is taken from under a window that
                // stays. The store is waited for two seconds at most: closing
                // must not hang on this, and the next start does it again.
                if let Some(state) = app.try_state::<commands::AppState>() {
                    let removed = tauri::async_runtime::block_on(
                        state.purge_empty_notes_on_exit(std::time::Duration::from_secs(2)),
                    );
                    if removed > 0 {
                        tracing::info!(count = removed, "removed empty notes on exit");
                    }
                }
                return;
            }
            // Closing the app must not discard an unfinished session either.
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                use tauri::Manager;
                let state = app.state::<commands::AppState>();
                let stop_result = tauri::async_runtime::block_on(async {
                    let closing = session::EndReason::AppClosing;
                    match commands::end_session_inner(&state, closing, false).await {
                        Ok(Some(a)) => tracing::info!(session = a.session_id, "archived on exit"),
                        Ok(None) => {}
                        Err(e) => tracing::error!(error = %e, "failed to archive on exit"),
                    }
                    // `Embedded`'s own `Drop` stops the server too, but relying
                    // on that here means relying on Tauri actually dropping
                    // managed state on the way out — which is how a model kept
                    // running after the window closed, holding its RAM and
                    // VRAM until something else needed them and failed to get
                    // them. Stopping it explicitly does not depend on that,
                    // and the app does not close until this returns — closing
                    // instantly and hoping the server catches up is the same
                    // bug with extra steps.
                    commands::stop_embedded_now(&state).await
                });
                if let Err(e) = stop_result {
                    tracing::error!(error = %e, "failed to stop the embedded model on exit");
                    // The window stays open rather than vanishing on top of a
                    // model that is still holding its memory — a closed
                    // window with no error is indistinguishable from "it
                    // worked", and that is the one outcome this has to avoid.
                    api.prevent_exit();
                    use tauri_plugin_dialog::DialogExt;
                    app.dialog()
                        .message(format!(
                            "AIgraph could not stop the local model:\n\n{e}\n\n\
                             The window has stayed open so this isn't hidden. \
                             You can try closing again, or end the process \
                             yourself before quitting."
                        ))
                        .kind(tauri_plugin_dialog::MessageDialogKind::Error)
                        .title("Could not stop the model")
                        .blocking_show();
                }
            }
        });
}
