//! Native egui application state, keyboard workflow, and Studio Deck interface.

use crate::platform;
use crate::search::{
    DirectoryIndex, FileDetails, FileKind, FoundFile, IndexBuildOutcome, IndexProgress,
    MediaFilter, SearchScope, build_directory_index, format_file_size, highlight_ranges,
    inspect_file_details, normalize_tokens,
};
use crate::settings::{self, PortableSettings};
use eframe::egui;
use rfd::FileDialog;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const RESULT_ROW_HEIGHT: f32 = 34.0;

// Studio Deck palette tokens
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(18, 20, 25);
const BG_SURFACE: egui::Color32 = egui::Color32::from_rgb(24, 27, 34);
const BG_ELEVATED: egui::Color32 = egui::Color32::from_rgb(33, 37, 48);
const BG_INPUT: egui::Color32 = egui::Color32::from_rgb(15, 17, 22);
const BG_ROW_HOVER: egui::Color32 = egui::Color32::from_rgb(34, 39, 50);
const BG_ROW_SELECTED: egui::Color32 = egui::Color32::from_rgb(42, 35, 25);

const BORDER_SUBTLE: egui::Color32 = egui::Color32::from_rgb(43, 48, 62);
const BORDER_STRONG: egui::Color32 = egui::Color32::from_rgb(62, 70, 90);

const INK_PRIMARY: egui::Color32 = egui::Color32::from_rgb(232, 236, 242);
const INK_SECONDARY: egui::Color32 = egui::Color32::from_rgb(176, 185, 200);
const INK_MUTED: egui::Color32 = egui::Color32::from_rgb(128, 138, 156);
const INK_ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(18, 15, 10);

const ACCENT_AMBER: egui::Color32 = egui::Color32::from_rgb(229, 154, 62);
const ACCENT_AMBER_BG: egui::Color32 = egui::Color32::from_rgb(72, 50, 24);

const BADGE_AUDIO_FG: egui::Color32 = egui::Color32::from_rgb(102, 190, 240);
const BADGE_AUDIO_BG: egui::Color32 = egui::Color32::from_rgb(23, 44, 60);
const BADGE_VIDEO_FG: egui::Color32 = egui::Color32::from_rgb(198, 146, 250);
const BADGE_VIDEO_BG: egui::Color32 = egui::Color32::from_rgb(46, 30, 62);
const BADGE_OTHER_FG: egui::Color32 = egui::Color32::from_rgb(142, 152, 170);
const BADGE_OTHER_BG: egui::Color32 = egui::Color32::from_rgb(34, 39, 50);

const STATUS_OK: egui::Color32 = egui::Color32::from_rgb(78, 201, 139);
const STATUS_OK_BG: egui::Color32 = egui::Color32::from_rgb(20, 38, 30);
const STATUS_WARN: egui::Color32 = egui::Color32::from_rgb(229, 181, 79);
const STATUS_WARN_BG: egui::Color32 = egui::Color32::from_rgb(42, 34, 20);
const STATUS_ERR: egui::Color32 = egui::Color32::from_rgb(235, 107, 107);
const STATUS_ERR_BG: egui::Color32 = egui::Color32::from_rgb(44, 24, 26);

#[derive(Clone, Copy)]
enum BannerKind {
    Error,
    Success,
    Warning,
}

struct Banner {
    message: String,
    kind: BannerKind,
}

enum WorkerUpdate {
    Progress(IndexProgress),
    Complete(DirectoryIndex),
    Cancelled,
    Error(String),
}

struct WorkerMessage {
    generation: u64,
    update: WorkerUpdate,
}

pub(crate) struct SearchApp {
    search_directory: String,
    search_term: String,
    normalized_tokens: Vec<String>,
    portable_settings: PortableSettings,
    settings_file: PathBuf,
    temporary_startup_fallback: bool,
    media_filter: MediaFilter,
    index: Option<DirectoryIndex>,
    matching_group_indices: Vec<usize>,
    selected_group_index: Option<usize>,
    selected_details: Vec<FileDetails>,
    status_message: String,
    banner: Option<Banner>,
    files_scanned: usize,
    skipped_entries: usize,
    index_rx: Option<Receiver<WorkerMessage>>,
    cancel_index: Option<Arc<AtomicBool>>,
    worker_generation: u64,
    is_indexing: bool,
    indexing_directory: Option<PathBuf>,
    focus_search: bool,
    scroll_to_selected: bool,
    directory_has_focus: bool,
    search_has_focus: bool,
}

impl SearchApp {
    pub(crate) fn new(creation_context: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(&creation_context.egui_ctx);
        configure_style(&creation_context.egui_ctx);
        let (executable_directory, location_warning) = match executable_directory() {
            Ok(directory) => (directory, None),
            Err(message) => {
                let fallback = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                (fallback, Some(message))
            }
        };
        let initialized = settings::initialize(&executable_directory);
        let mut warnings = initialized.warnings;
        if let Some(message) = location_warning {
            warnings.insert(0, message);
        }

        let mut app = Self {
            search_directory: initialized.search_directory.display().to_string(),
            search_term: String::new(),
            normalized_tokens: Vec::new(),
            portable_settings: initialized.settings,
            settings_file: initialized.settings_file,
            temporary_startup_fallback: initialized.temporary_fallback,
            media_filter: MediaFilter::default(),
            index: None,
            matching_group_indices: Vec::new(),
            selected_group_index: None,
            selected_details: Vec::new(),
            status_message: String::new(),
            banner: None,
            files_scanned: 0,
            skipped_entries: 0,
            index_rx: None,
            cancel_index: None,
            worker_generation: 0,
            is_indexing: false,
            indexing_directory: None,
            focus_search: true,
            scroll_to_selected: false,
            directory_has_focus: false,
            search_has_focus: false,
        };
        app.start_indexing(&creation_context.egui_ctx);
        if !warnings.is_empty() {
            app.banner = Some(Banner {
                message: warnings.join(" "),
                kind: BannerKind::Warning,
            });
        }
        app
    }

    fn current_directory(&self) -> PathBuf {
        PathBuf::from(self.search_directory.trim())
    }

    fn current_scope(&self) -> SearchScope {
        if self.portable_settings.match_paths() {
            SearchScope::FilenameAndPath
        } else {
            SearchScope::FilenameOnly
        }
    }

    fn index_matches_current_directory(&self) -> bool {
        self.index
            .as_ref()
            .is_some_and(|index| index.root() == self.current_directory())
    }

    fn invalidate_for_directory_change(&mut self) {
        self.cancel_worker();
        self.temporary_startup_fallback = false;
        self.index = None;
        self.matching_group_indices.clear();
        self.select_group(None);
        self.files_scanned = 0;
        self.skipped_entries = 0;
        self.status_message = if self.search_directory.trim().is_empty() {
            String::new()
        } else {
            "Directory changed. Press Enter or click Refresh to index.".to_owned()
        };
    }

    fn start_indexing(&mut self, context: &egui::Context) {
        let directory = self.current_directory();
        if directory.as_os_str().is_empty() {
            self.banner = Some(Banner {
                message: "Choose a search directory first.".to_owned(),
                kind: BannerKind::Warning,
            });
            return;
        }

        self.cancel_worker();
        let generation = self.worker_generation;
        let cancellation = Arc::new(AtomicBool::new(false));
        let worker_cancellation = Arc::clone(&cancellation);
        let (sender, receiver) = mpsc::channel();
        let repaint_context = context.clone();
        let worker_directory = directory.clone();

        self.index_rx = Some(receiver);
        self.cancel_index = Some(cancellation);
        self.is_indexing = true;
        self.indexing_directory = Some(directory);
        self.files_scanned = 0;
        self.skipped_entries = 0;
        self.banner = None;
        self.status_message = "Indexing folder...".to_owned();

        let spawn_result = std::thread::Builder::new()
            .name("filename-indexer".to_owned())
            .spawn(move || {
                let progress_sender = sender.clone();
                let progress_cancellation = Arc::clone(&worker_cancellation);
                let progress_context = repaint_context.clone();
                let result = build_directory_index(
                    &worker_directory,
                    &worker_cancellation,
                    move |progress| {
                        let message = WorkerMessage {
                            generation,
                            update: WorkerUpdate::Progress(progress),
                        };
                        if progress_sender.send(message).is_err() {
                            progress_cancellation.store(true, Ordering::Relaxed);
                        }
                        progress_context.request_repaint();
                    },
                );

                let update = match result {
                    Ok(IndexBuildOutcome::Complete(index)) => WorkerUpdate::Complete(index),
                    Ok(IndexBuildOutcome::Cancelled) => WorkerUpdate::Cancelled,
                    Err(error) => WorkerUpdate::Error(error.to_string()),
                };
                let _ = sender.send(WorkerMessage { generation, update });
                repaint_context.request_repaint();
            });

        if let Err(error) = spawn_result {
            self.index_rx = None;
            self.cancel_index = None;
            self.is_indexing = false;
            self.indexing_directory = None;
            self.status_message.clear();
            self.banner = Some(Banner {
                message: format!("Could not start the index worker: {error}"),
                kind: BannerKind::Error,
            });
        }
    }

    fn cancel_worker(&mut self) {
        if let Some(cancellation) = self.cancel_index.take() {
            cancellation.store(true, Ordering::Relaxed);
        }
        self.index_rx = None;
        self.indexing_directory = None;
        self.is_indexing = false;
        self.worker_generation = self.worker_generation.wrapping_add(1);
    }

    fn cancel_indexing_from_ui(&mut self) {
        self.cancel_worker();
        self.status_message = "Indexing cancelled.".to_owned();
    }

    fn poll_index_worker(&mut self) {
        let Some(receiver) = self.index_rx.take() else {
            return;
        };

        let mut keep_receiver = true;
        loop {
            match receiver.try_recv() {
                Ok(message) if message.generation != self.worker_generation => {}
                Ok(message) => match message.update {
                    WorkerUpdate::Progress(progress) => {
                        self.files_scanned = progress.files_scanned;
                        self.skipped_entries = progress.skipped_entries;
                        self.status_message = progress_status(progress);
                    }
                    WorkerUpdate::Complete(index) => {
                        self.accept_completed_index(index);
                        keep_receiver = false;
                    }
                    WorkerUpdate::Cancelled => {
                        self.is_indexing = false;
                        self.indexing_directory = None;
                        self.cancel_index = None;
                        self.status_message = "Indexing cancelled.".to_owned();
                        keep_receiver = false;
                    }
                    WorkerUpdate::Error(message) => {
                        self.is_indexing = false;
                        self.indexing_directory = None;
                        self.cancel_index = None;
                        self.status_message.clear();
                        self.banner = Some(Banner {
                            message,
                            kind: BannerKind::Error,
                        });
                        keep_receiver = false;
                    }
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.is_indexing {
                        self.is_indexing = false;
                        self.indexing_directory = None;
                        self.cancel_index = None;
                        self.status_message.clear();
                        self.banner = Some(Banner {
                            message: "The index worker stopped unexpectedly.".to_owned(),
                            kind: BannerKind::Error,
                        });
                    }
                    keep_receiver = false;
                    break;
                }
            }
        }

        if keep_receiver {
            self.index_rx = Some(receiver);
        }
    }

    fn accept_completed_index(&mut self, index: DirectoryIndex) {
        let mut warnings = Vec::new();
        self.files_scanned = index.files_scanned();
        self.skipped_entries = index.warnings().skipped_entries();
        self.status_message = completion_status(&index);
        if self.skipped_entries > 0 {
            let detail = index
                .warnings()
                .samples()
                .first()
                .map_or_else(String::new, |sample| format!(" First error: {sample}"));
            warnings.push(format!(
                "Index completed with {} skipped entries.{detail}",
                format_count(self.skipped_entries)
            ));
        }
        if self.portable_settings.remember_folder() && !self.temporary_startup_fallback {
            self.portable_settings.set_folder(index.root());
            if let Err(error) = settings::save(&self.settings_file, &self.portable_settings) {
                warnings.push(format!("Selected folder is session-only because {error}"));
            }
        }
        if !warnings.is_empty() {
            self.banner = Some(Banner {
                message: warnings.join(" "),
                kind: BannerKind::Warning,
            });
        }
        self.index = Some(index);
        self.is_indexing = false;
        self.indexing_directory = None;
        self.cancel_index = None;
        self.select_group(None);
        self.apply_search();
    }

    fn select_group(&mut self, group_index: Option<usize>) {
        if self.selected_group_index == group_index
            && (group_index.is_none() || !self.selected_details.is_empty())
        {
            return;
        }
        self.selected_group_index = group_index;
        self.selected_details.clear();

        if let (Some(index), Some(selected_index)) = (&self.index, group_index)
            && let Some(group) = index.groups().get(selected_index)
        {
            self.selected_details = group
                .paths()
                .iter()
                .map(|path| inspect_file_details(path))
                .collect();
        }
    }

    fn apply_search(&mut self) {
        let previous_selection = self.selected_group_index;
        self.matching_group_indices.clear();
        self.normalized_tokens = normalize_tokens(&self.search_term);

        if self.index_matches_current_directory()
            && let Some(index) = &self.index
        {
            self.matching_group_indices = index.matching_group_indices(
                &self.search_term,
                self.media_filter,
                self.current_scope(),
            );
        }

        let next_selection = if let Some(prev) = previous_selection
            && self.matching_group_indices.contains(&prev)
        {
            Some(prev)
        } else if !self.normalized_tokens.is_empty() {
            self.matching_group_indices.first().copied()
        } else {
            None
        };

        self.select_group(next_selection);
    }

    fn step_selection(&mut self, delta: isize) {
        if self.matching_group_indices.is_empty() {
            return;
        }
        let len = self.matching_group_indices.len();
        let next_row = match self.selected_group_index.and_then(|sel| {
            self.matching_group_indices
                .iter()
                .position(|&idx| idx == sel)
        }) {
            Some(current) => {
                if delta >= 0 {
                    (current + delta as usize).min(len - 1)
                } else {
                    current.saturating_sub(delta.unsigned_abs())
                }
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };

        let group_index = self.matching_group_indices[next_row];
        self.select_group(Some(group_index));
        self.scroll_to_selected = true;
    }

    fn persist_portable_settings(&mut self) {
        if let Err(error) = settings::save(&self.settings_file, &self.portable_settings) {
            self.banner = Some(Banner {
                message: format!("Preference is session-only: {error}"),
                kind: BannerKind::Warning,
            });
        }
    }

    fn search_changed(&mut self, context: &egui::Context) {
        if self.index_matches_current_directory() {
            self.apply_search();
        } else if !self.is_indexing && !self.search_term.trim().is_empty() {
            self.start_indexing(context);
        } else {
            self.apply_search();
        }
    }

    fn open_path(&mut self, path: &Path) {
        self.banner = Some(match platform::open_file(path) {
            Ok(()) => Banner {
                message: format!("Opened {}", path.display()),
                kind: BannerKind::Success,
            },
            Err(message) => Banner {
                message,
                kind: BannerKind::Error,
            },
        });
    }

    fn reveal_path(&mut self, path: &Path) {
        self.banner = Some(match platform::reveal_in_explorer(path) {
            Ok(()) => Banner {
                message: format!("Revealed {}", path.display()),
                kind: BannerKind::Success,
            },
            Err(message) => Banner {
                message,
                kind: BannerKind::Error,
            },
        });
    }

    fn copy_path(&mut self, context: &egui::Context, path: &Path) {
        let text = path.display().to_string();
        context.copy_text(text.clone());
        self.banner = Some(Banner {
            message: format!("Copied path: {text}"),
            kind: BannerKind::Success,
        });
    }

    fn handle_shortcuts(&mut self, context: &egui::Context) {
        let mut focus_search = false;
        let mut refresh_index = false;
        let mut step_delta: isize = 0;
        let mut open_selected = false;
        let mut escape_pressed = false;
        let allow_list_nav = self.search_has_focus || !context.egui_wants_keyboard_input();

        context.input_mut(|input| {
            if input.consume_key(egui::Modifiers::COMMAND, egui::Key::F) {
                focus_search = true;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::F5)
                || input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)
            {
                refresh_index = true;
            }
            if !self.directory_has_focus && allow_list_nav {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    step_delta += 1;
                }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    step_delta -= 1;
                }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    open_selected = true;
                }
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                escape_pressed = true;
            }
        });

        if focus_search {
            self.focus_search = true;
        }
        if refresh_index && !self.is_indexing {
            self.start_indexing(context);
        }
        if step_delta != 0 {
            self.step_selection(step_delta);
        }
        if open_selected && let Some(path) = self.selected_first_path() {
            self.open_path(&path);
        }
        if escape_pressed {
            if !self.search_term.is_empty() {
                self.search_term.clear();
                self.apply_search();
                self.focus_search = true;
            } else {
                self.banner = None;
            }
        }
    }

    fn selected_first_path(&self) -> Option<PathBuf> {
        let index = self.index.as_ref()?;
        let group_index = self.selected_group_index?;
        index.groups().get(group_index)?.paths().first().cloned()
    }

    fn render_command_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("command_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);

                // Row 1: Folder location strip
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("FOLDER")
                            .size(11.0)
                            .strong()
                            .color(INK_MUTED)
                            .monospace(),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut remember = self.portable_settings.remember_folder();
                        if ui
                            .checkbox(&mut remember, "Remember")
                            .on_hover_text(
                                "Save this folder in CustomFileSearchTool.settings.txt beside the executable.",
                            )
                            .changed()
                        {
                            self.temporary_startup_fallback = false;
                            self.portable_settings.set_remember_folder(remember);
                            let current_directory = self.current_directory();
                            if remember && current_directory.is_dir() {
                                self.portable_settings.set_folder(&current_directory);
                            }
                            self.persist_portable_settings();
                        }

                        if self.is_indexing {
                            if ui.button("Cancel").clicked() {
                                self.cancel_indexing_from_ui();
                            }
                            ui.add(egui::Spinner::new().size(14.0).color(ACCENT_AMBER));
                        } else if ui
                            .button("Refresh")
                            .on_hover_text("Re-scan folder (F5)")
                            .clicked()
                        {
                            self.start_indexing(ui.ctx());
                        }

                        if ui.button("Browse").clicked()
                            && let Some(path) = FileDialog::new()
                                .set_directory(&self.search_directory)
                                .pick_folder()
                        {
                            self.search_directory = path.display().to_string();
                            self.invalidate_for_directory_change();
                            self.start_indexing(ui.ctx());
                        }

                        let width = ui.available_width().max(120.0);
                        let dir_response = ui.add_sized(
                            [width, 26.0],
                            egui::TextEdit::singleline(&mut self.search_directory)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Folder path to index..."),
                        );
                        self.directory_has_focus = dir_response.has_focus();
                        if dir_response.changed() {
                            self.invalidate_for_directory_change();
                        }
                        if dir_response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            self.start_indexing(ui.ctx());
                        }
                    });
                });

                // Row 2: Primary search input + Clear
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let clear_enabled = !self.search_term.is_empty();
                        if ui
                            .add_enabled(clear_enabled, egui::Button::new("Clear"))
                            .on_hover_text("Clear search (Esc)")
                            .clicked()
                        {
                            self.search_term.clear();
                            self.apply_search();
                            self.focus_search = true;
                        }

                        let hint = if self.portable_settings.match_paths() {
                            "Search filenames and folder paths (space separates terms)..."
                        } else {
                            "Search filenames (space separates terms)..."
                        };
                        let width = ui.available_width().max(180.0);
                        let search_response = ui.add_sized(
                            [width, 32.0],
                            egui::TextEdit::singleline(&mut self.search_term)
                                .font(egui::FontId::proportional(15.0))
                                .margin(egui::Margin::symmetric(10, 6))
                                .hint_text(hint),
                        );
                        if self.focus_search {
                            search_response.request_focus();
                            self.focus_search = false;
                        }
                        self.search_has_focus = search_response.has_focus();
                        if search_response.changed() {
                            self.search_changed(ui.ctx());
                        }
                    });
                });

                // Row 3: Media filters and path-matching scope
                ui.horizontal(|ui| {
                    let all_active = !self.media_filter.audio && !self.media_filter.video;
                    if filter_chip(ui, "All files", all_active, ACCENT_AMBER).clicked()
                        && !all_active
                    {
                        self.media_filter = MediaFilter::default();
                        self.apply_search();
                    }

                    if filter_chip(ui, "Audio", self.media_filter.audio, BADGE_AUDIO_FG).clicked() {
                        self.media_filter.audio = !self.media_filter.audio;
                        self.apply_search();
                    }

                    if filter_chip(ui, "Video", self.media_filter.video, BADGE_VIDEO_FG).clicked() {
                        self.media_filter.video = !self.media_filter.video;
                        self.apply_search();
                    }

                    ui.separator();

                    let mut match_paths = self.portable_settings.match_paths();
                    if ui
                        .checkbox(&mut match_paths, "Match folder paths")
                        .on_hover_text(
                            "Include parent directory names when matching search terms.",
                        )
                        .changed()
                    {
                        self.portable_settings.set_match_paths(match_paths);
                        self.persist_portable_settings();
                        self.apply_search();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(index) = &self.index {
                            let summary = format!(
                                "{} / {} files",
                                format_count(self.matching_group_indices.len()),
                                format_count(index.groups().len()),
                            );
                            ui.label(
                                egui::RichText::new(summary)
                                    .size(12.0)
                                    .monospace()
                                    .color(INK_MUTED),
                            );
                        }
                    });
                });
            });
    }

    fn render_banner(&mut self, ui: &mut egui::Ui) {
        let Some(banner) = &self.banner else {
            return;
        };
        let (accent, fill) = banner_colors(banner.kind);
        let mut close = false;
        egui::Panel::top("banner_bar")
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.0, accent))
                    .inner_margin(egui::Margin::symmetric(16, 7)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&banner.message)
                            .color(accent)
                            .size(12.5),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui.small_button("Dismiss").clicked();
                    });
                });
            });
        if close {
            self.banner = None;
        }
    }

    fn render_status_bar(&self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16, 7)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let status_color = if self.is_indexing {
                        ACCENT_AMBER
                    } else {
                        INK_SECONDARY
                    };
                    ui.label(
                        egui::RichText::new(&self.status_message)
                            .size(11.5)
                            .color(status_color),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(
                                "Ctrl+F Search  ·  Up/Down Select  ·  Enter Open  ·  F5 Refresh",
                            )
                            .size(11.0)
                            .monospace()
                            .color(INK_MUTED),
                        );
                    });
                });
            });
    }

    fn render_inspector_panel(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut reveal = None;
        let mut copy = None;

        egui::Panel::right("inspector_panel")
            .resizable(true)
            .default_size(430.0)
            .min_size(280.0)
            .max_size(680.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16, 14)),
            )
            .show(ui, |ui| {
                let selected = self
                    .index
                    .as_ref()
                    .zip(self.selected_group_index)
                    .and_then(|(index, selected_index)| index.groups().get(selected_index));

                let Some(selected) = selected else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            egui::RichText::new("Select a file to inspect its locations.")
                                .size(13.0)
                                .color(INK_MUTED),
                        );
                    });
                    return;
                };

                let count = selected.paths().len();
                let locations_word = if count == 1 { "location" } else { "locations" };
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ·  {} {locations_word}",
                        selected.kind().label(),
                        format_count(count)
                    ))
                    .size(11.5)
                    .monospace()
                    .color(kind_fg_color(selected.kind())),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(selected.name())
                            .size(16.0)
                            .strong()
                            .color(INK_PRIMARY),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);

                egui::ScrollArea::vertical()
                    .id_salt("locations_area")
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        for (idx, path) in selected.paths().iter().enumerate() {
                            let details = self.selected_details.get(idx);
                            egui::Frame::new()
                                .fill(BG_ELEVATED)
                                .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                                .corner_radius(6)
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if let Some(parent) = path.parent() {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(parent.display().to_string())
                                                    .size(12.0)
                                                    .monospace()
                                                    .color(INK_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    }

                                    if let Some(meta_text) = details.and_then(format_details_line) {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(meta_text)
                                                .size(11.5)
                                                .monospace()
                                                .color(INK_MUTED),
                                        );
                                    }

                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        let open_btn = egui::Button::new(
                                            egui::RichText::new("Open")
                                                .color(INK_ON_ACCENT)
                                                .strong()
                                                .size(12.5),
                                        )
                                        .fill(ACCENT_AMBER)
                                        .corner_radius(5);

                                        let reveal_btn = egui::Button::new(
                                            egui::RichText::new("Show in Explorer")
                                                .color(INK_PRIMARY)
                                                .size(12.5),
                                        )
                                        .fill(BG_SURFACE)
                                        .stroke(egui::Stroke::new(1.0, BORDER_STRONG))
                                        .corner_radius(5);

                                        let copy_btn = egui::Button::new(
                                            egui::RichText::new("Copy Path")
                                                .color(INK_SECONDARY)
                                                .size(12.5),
                                        )
                                        .fill(egui::Color32::TRANSPARENT)
                                        .stroke(egui::Stroke::new(1.0, BORDER_SUBTLE))
                                        .corner_radius(5);

                                        if ui.add(open_btn).clicked() {
                                            open = Some(path.clone());
                                        }
                                        if ui.add(reveal_btn).clicked() {
                                            reveal = Some(path.clone());
                                        }
                                        if ui.add(copy_btn).clicked() {
                                            copy = Some(path.clone());
                                        }
                                    });
                                });
                            ui.add_space(8.0);
                        }
                    });
            });

        if let Some(path) = open {
            self.open_path(&path);
        }
        if let Some(path) = reveal {
            self.reveal_path(&path);
        }
        if let Some(path) = copy {
            self.copy_path(ui.ctx(), &path);
        }
    }

    fn render_results_panel(&mut self, ui: &mut egui::Ui) {
        let mut newly_selected = None;
        let mut open = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                let Some(index) = &self.index else {
                    ui.centered_and_justified(|ui| {
                        if self.is_indexing {
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(20.0).color(ACCENT_AMBER));
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new(&self.status_message)
                                        .size(13.0)
                                        .color(INK_SECONDARY),
                                );
                            });
                        } else {
                            ui.label(
                                egui::RichText::new("No active index for this directory.")
                                    .size(13.0)
                                    .color(INK_MUTED),
                            );
                        }
                    });
                    return;
                };

                if self.matching_group_indices.is_empty() {
                    let empty_text = if index.groups().is_empty() {
                        "This folder contains no files."
                    } else if self.search_term.trim().is_empty() {
                        "No files match the active media filter."
                    } else {
                        "No matching files."
                    };
                    ui.centered_and_justified(|ui| {
                        ui.label(egui::RichText::new(empty_text).size(13.5).color(INK_MUTED));
                    });
                    return;
                }

                let selected_row_pos = self.selected_group_index.and_then(|sel| {
                    self.matching_group_indices
                        .iter()
                        .position(|&idx| idx == sel)
                });

                ui.spacing_mut().item_spacing.y = 3.0;
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt("results_scroll")
                    .auto_shrink([false; 2]);

                if self.scroll_to_selected
                    && let Some(row_pos) = selected_row_pos
                {
                    let spacing_y = ui.spacing().item_spacing.y;
                    let anchor_row = row_pos.saturating_sub(2);
                    let target_y = anchor_row as f32 * (RESULT_ROW_HEIGHT + spacing_y);
                    scroll_area = scroll_area.vertical_scroll_offset(target_y.max(0.0));
                    self.scroll_to_selected = false;
                }

                scroll_area.show_rows(
                    ui,
                    RESULT_ROW_HEIGHT,
                    self.matching_group_indices.len(),
                    |ui, visible_rows| {
                        for result_row in visible_rows {
                            let group_index = self.matching_group_indices[result_row];
                            let group = &index.groups()[group_index];
                            let is_selected = self.selected_group_index == Some(group_index);
                            let response =
                                render_result_row(ui, group, &self.normalized_tokens, is_selected);
                            if response.clicked() {
                                newly_selected = Some(group_index);
                            }
                            if response.double_clicked()
                                && let Some(path) = group.paths().first()
                            {
                                newly_selected = Some(group_index);
                                open = Some(path.clone());
                            }
                        }
                    },
                );
            });

        if let Some(group_index) = newly_selected {
            self.select_group(Some(group_index));
        }
        if let Some(path) = open {
            self.open_path(&path);
        }
    }
}

impl eframe::App for SearchApp {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_index_worker();
        self.handle_shortcuts(context);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_command_bar(ui);
        self.render_banner(ui);
        self.render_status_bar(ui);
        self.render_inspector_panel(ui);
        self.render_results_panel(ui);
    }
}

impl Drop for SearchApp {
    fn drop(&mut self) {
        self.cancel_worker();
    }
}

fn configure_fonts(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    #[cfg(windows)]
    {
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
            fonts.font_data.insert(
                "segoe_ui".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                family.insert(0, "segoe_ui".to_owned());
            }
        }

        let mono_candidates = [
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ];
        for path in mono_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts.font_data.insert(
                    "system_mono".to_owned(),
                    Arc::new(egui::FontData::from_owned(bytes)),
                );
                if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                    family.insert(0, "system_mono".to_owned());
                }
                break;
            }
        }
    }

    context.set_fonts(fonts);
}

fn configure_style(context: &egui::Context) {
    context.set_theme(egui::ThemePreference::Dark);
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_CANVAS;
    visuals.panel_fill = BG_CANVAS;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.override_text_color = Some(INK_PRIMARY);

    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, INK_SECONDARY);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, INK_PRIMARY);

    visuals.widgets.hovered.bg_fill = BG_ROW_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_ROW_HOVER;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, INK_PRIMARY);

    visuals.widgets.active.bg_fill = BG_ROW_SELECTED;
    visuals.widgets.active.weak_bg_fill = BG_ROW_SELECTED;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_AMBER);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, INK_PRIMARY);

    visuals.selection.bg_fill = ACCENT_AMBER_BG;
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT_AMBER);
    visuals.hyperlink_color = ACCENT_AMBER;

    visuals.window_corner_radius = 6.into();
    visuals.widgets.noninteractive.corner_radius = 5.into();
    visuals.widgets.inactive.corner_radius = 5.into();
    visuals.widgets.hovered.corner_radius = 5.into();
    visuals.widgets.active.corner_radius = 5.into();

    let mut style = (*context.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    context.set_style_of(egui::Theme::Dark, style);
}

fn filter_chip(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: egui::Color32,
) -> egui::Response {
    let (fill, stroke, text_color) = if active {
        (
            accent.gamma_multiply(0.18),
            egui::Stroke::new(1.0, accent),
            accent,
        )
    } else {
        (
            BG_ELEVATED,
            egui::Stroke::new(1.0, BORDER_SUBTLE),
            INK_SECONDARY,
        )
    };
    let button = egui::Button::new(egui::RichText::new(label).size(12.5).color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(5);
    ui.add(button)
}

fn render_result_row(
    ui: &mut egui::Ui,
    found_file: &FoundFile,
    normalized_tokens: &[String],
    is_selected: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, RESULT_ROW_HEIGHT), egui::Sense::click());

    let mut elided = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bg = if is_selected {
            BG_ROW_SELECTED
        } else if response.hovered() {
            BG_ROW_HOVER
        } else {
            BG_SURFACE
        };
        let border = if is_selected {
            egui::Stroke::new(1.0, ACCENT_AMBER.gamma_multiply(0.65))
        } else if response.hovered() {
            egui::Stroke::new(1.0, BORDER_STRONG)
        } else {
            egui::Stroke::new(1.0, BORDER_SUBTLE.gamma_multiply(0.6))
        };

        painter.rect(rect, 5.0, bg, border, egui::StrokeKind::Inside);

        // 3px amber cue strip on selected row
        if is_selected {
            let strip = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 1.0, rect.top() + 5.0),
                egui::pos2(rect.left() + 4.0, rect.bottom() - 5.0),
            );
            painter.rect_filled(strip, 1.5, ACCENT_AMBER);
        }

        // Category badge pill
        let (tag_fg, tag_bg) = kind_badge_colors(found_file.kind());
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 30.0, rect.center().y),
            egui::vec2(38.0, 18.0),
        );
        painter.rect_filled(badge_rect, 3.0, tag_bg);
        painter.text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            found_file.kind().tag(),
            egui::FontId::monospace(10.0),
            tag_fg,
        );

        // Optional duplicate count badge on right edge (only when > 1 copy)
        let copy_count = found_file.paths().len();
        let right_reserve = if copy_count > 1 {
            let count_text = format!("x{copy_count}");
            let count_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 24.0, rect.center().y),
                egui::vec2(32.0, 18.0),
            );
            painter.rect_filled(count_rect, 3.0, BG_ELEVATED);
            painter.text(
                count_rect.center(),
                egui::Align2::CENTER_CENTER,
                count_text,
                egui::FontId::monospace(10.5),
                INK_MUTED,
            );
            48.0
        } else {
            12.0
        };

        // Filename with accent-aware match highlighting
        let text_left = rect.left() + 58.0;
        let text_width = (rect.right() - right_reserve - text_left).max(20.0);
        let job = build_filename_layout_job(
            found_file.name(),
            normalized_tokens,
            text_width,
            is_selected,
        );
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        elided = galley.elided;
        let text_pos = egui::pos2(text_left, rect.center().y - galley.size().y * 0.5);
        painter.galley(text_pos, galley, INK_PRIMARY);
    }

    if elided {
        response.on_hover_text_at_pointer(found_file.name())
    } else {
        response
    }
}

fn build_filename_layout_job(
    name: &str,
    normalized_tokens: &[String],
    max_width: f32,
    is_selected: bool,
) -> egui::text::LayoutJob {
    let font_id = egui::FontId::proportional(13.5);
    let base_color = if is_selected {
        INK_PRIMARY
    } else {
        INK_PRIMARY.gamma_multiply(0.92)
    };
    let normal_format = egui::TextFormat {
        font_id: font_id.clone(),
        color: base_color,
        ..Default::default()
    };
    let match_format = egui::TextFormat {
        font_id,
        color: ACCENT_AMBER,
        background: ACCENT_AMBER_BG,
        ..Default::default()
    };

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;

    let ranges = highlight_ranges(name, normalized_tokens);
    let mut cursor = 0;
    for range in ranges {
        if range.start > cursor {
            job.append(&name[cursor..range.start], 0.0, normal_format.clone());
        }
        job.append(&name[range.start..range.end], 0.0, match_format.clone());
        cursor = range.end;
    }
    if cursor < name.len() {
        job.append(&name[cursor..], 0.0, normal_format);
    }
    job
}

fn kind_badge_colors(kind: FileKind) -> (egui::Color32, egui::Color32) {
    match kind {
        FileKind::Audio => (BADGE_AUDIO_FG, BADGE_AUDIO_BG),
        FileKind::Video => (BADGE_VIDEO_FG, BADGE_VIDEO_BG),
        FileKind::Other => (BADGE_OTHER_FG, BADGE_OTHER_BG),
    }
}

fn kind_fg_color(kind: FileKind) -> egui::Color32 {
    kind_badge_colors(kind).0
}

fn format_details_line(details: &FileDetails) -> Option<String> {
    match (details.size_bytes, &details.modified_date) {
        (Some(size), Some(date)) => Some(format!("{}  ·  Modified {date}", format_file_size(size))),
        (Some(size), None) => Some(format_file_size(size)),
        (None, Some(date)) => Some(format!("Modified {date}")),
        (None, None) => None,
    }
}

fn progress_status(progress: IndexProgress) -> String {
    if progress.skipped_entries == 0 {
        format!(
            "Indexing: {} files scanned...",
            format_count(progress.files_scanned)
        )
    } else {
        format!(
            "Indexing: {} files scanned, {} skipped...",
            format_count(progress.files_scanned),
            format_count(progress.skipped_entries)
        )
    }
}

fn completion_status(index: &DirectoryIndex) -> String {
    let elapsed_secs = index.elapsed().as_secs_f64();
    let timing = if elapsed_secs < 0.01 {
        format!("{} ms", index.elapsed().as_millis())
    } else {
        format!("{elapsed_secs:.2} s")
    };
    format!(
        "{} files ({} unique) indexed in {timing}",
        format_count(index.files_scanned()),
        format_count(index.groups().len()),
    )
}

fn banner_colors(kind: BannerKind) -> (egui::Color32, egui::Color32) {
    match kind {
        BannerKind::Error => (STATUS_ERR, STATUS_ERR_BG),
        BannerKind::Success => (STATUS_OK, STATUS_OK_BG),
        BannerKind::Warning => (STATUS_WARN, STATUS_WARN_BG),
    }
}

fn format_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn executable_directory() -> Result<PathBuf, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not locate this executable: {error}"))?;
    executable.parent().map(Path::to_path_buf).ok_or_else(|| {
        format!(
            "Could not determine the folder containing {}",
            executable.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{SearchApp, format_count};
    use crate::search::{IndexBuildOutcome, MediaFilter, build_directory_index};
    use crate::settings::{PortableSettings, load, save};
    use std::error::Error;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    fn test_app(root: &Path, settings_file: &Path, settings: PortableSettings) -> SearchApp {
        SearchApp {
            search_directory: root.display().to_string(),
            search_term: String::new(),
            normalized_tokens: Vec::new(),
            portable_settings: settings,
            settings_file: settings_file.to_path_buf(),
            temporary_startup_fallback: false,
            media_filter: MediaFilter::default(),
            index: None,
            matching_group_indices: Vec::new(),
            selected_group_index: None,
            selected_details: Vec::new(),
            status_message: String::new(),
            banner: None,
            files_scanned: 0,
            skipped_entries: 0,
            index_rx: None,
            cancel_index: None,
            worker_generation: 0,
            is_indexing: true,
            indexing_directory: Some(root.to_path_buf()),
            focus_search: false,
            scroll_to_selected: false,
            directory_has_focus: false,
            search_has_focus: false,
        }
    }

    #[test]
    fn completing_startup_index_applies_a_query_entered_while_scanning()
    -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        fs::write(temporary.path().join("Red Axes - Track.mp3"), [])?;
        fs::write(temporary.path().join("Other Song.mp3"), [])?;
        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };
        let mut app = test_app(
            temporary.path(),
            &temporary.path().join("settings.txt"),
            PortableSettings::new(false, None),
        );
        app.search_term = "red track".to_owned();

        app.accept_completed_index(index);

        assert_eq!(app.matching_group_indices.len(), 1);
        assert_eq!(
            app.selected_group_index,
            Some(app.matching_group_indices[0])
        );
        Ok(())
    }

    #[test]
    fn completing_temporary_fallback_scan_does_not_replace_unavailable_remembered_folder()
    -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        let unavailable = temporary.path().join("missing-library");
        let settings_file = temporary.path().join("settings.txt");
        let saved_settings = PortableSettings::new(true, Some(unavailable.clone()));
        save(&settings_file, &saved_settings)?;
        fs::write(temporary.path().join("local-file.txt"), [])?;
        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };
        let mut app = test_app(temporary.path(), &settings_file, saved_settings.clone());
        app.temporary_startup_fallback = true;

        app.accept_completed_index(index);

        assert_eq!(load(&settings_file)?, Some(saved_settings));
        assert_eq!(app.portable_settings.folder(), Some(unavailable.as_path()));
        Ok(())
    }

    #[test]
    fn apply_search_preserves_selection_when_selected_file_still_matches()
    -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        fs::write(temporary.path().join("Alpha Song.mp3"), [])?;
        fs::write(temporary.path().join("Beta Song.mp3"), [])?;
        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };
        let mut app = test_app(
            temporary.path(),
            &temporary.path().join("settings.txt"),
            PortableSettings::new(false, None),
        );
        app.accept_completed_index(index);

        // Select the second item ("Beta Song.mp3"), then filter by "song" (both still match).
        let second = app.matching_group_indices[1];
        app.select_group(Some(second));
        app.search_term = "song".to_owned();
        app.apply_search();

        assert_eq!(app.selected_group_index, Some(second));
        Ok(())
    }

    #[test]
    fn keyboard_step_selection_navigates_and_clamps_bounds() -> Result<(), Box<dyn Error>> {
        let temporary = tempfile::tempdir()?;
        fs::write(temporary.path().join("a.mp3"), [])?;
        fs::write(temporary.path().join("b.mp3"), [])?;
        let outcome = build_directory_index(temporary.path(), &AtomicBool::new(false), |_| {})?;
        let IndexBuildOutcome::Complete(index) = outcome else {
            return Err("index was unexpectedly cancelled".into());
        };
        let mut app = test_app(
            temporary.path(),
            &temporary.path().join("settings.txt"),
            PortableSettings::new(false, None),
        );
        app.accept_completed_index(index);

        app.step_selection(1);
        assert_eq!(
            app.selected_group_index,
            Some(app.matching_group_indices[0])
        );
        app.step_selection(1);
        assert_eq!(
            app.selected_group_index,
            Some(app.matching_group_indices[1])
        );
        app.step_selection(1);
        assert_eq!(
            app.selected_group_index,
            Some(app.matching_group_indices[1])
        );
        app.step_selection(-1);
        assert_eq!(
            app.selected_group_index,
            Some(app.matching_group_indices[0])
        );
        Ok(())
    }

    #[test]
    fn format_count_adds_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_000), "1,000");
        assert_eq!(format_count(48_210), "48,210");
        assert_eq!(format_count(1_234_567), "1,234,567");
    }
}
